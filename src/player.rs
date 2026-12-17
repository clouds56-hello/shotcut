mod frames;

use crate::media::PreparedMedia;
use block2::RcBlock;
use gpui::{App, NativeView, Window, rgb};
use objc2::{
  MainThreadMarker, MainThreadOnly,
  rc::Retained,
  runtime::{Bool, ProtocolObject},
};
use objc2_av_foundation::{
  AVAssetTrack, AVMediaTypeAudio, AVPlayer, AVPlayerActionAtItemEnd, AVPlayerItem,
  AVPlayerItemDidPlayToEndTimeNotification, AVPlayerItemStatus, AVPlayerStatus,
};
use objc2_av_kit::{AVPlayerView, AVPlayerViewControlsStyle};
use objc2_core_media::{CMClock, CMTime, kCMTimeInvalid};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol};
use std::{
  ops::Range,
  ptr::NonNull,
  sync::mpsc::{self, Receiver, TryRecvError},
  time::Instant,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
  pub start_ms: u64,
  pub end_ms: u64,
  pub source_ms: u64,
  pub playing: bool,
  pub seeking: bool,
  pub audition: Option<Audition>,
  pub rate: f32,
  pub ready: bool,
  pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audition {
  Once,
  Loop,
  Around(PlayAround),
}

/// The viewer clock stays in source time for clips, including in framing view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayAround {
  pub anchor_ms: u64,
  pub start_ms: u64,
  pub end_ms: u64,
}

/// Playback bounds in the player's own clock, which may differ from the viewer.
pub(crate) struct Preview {
  pub range: Range<u64>,
  pub mode: Audition,
}

pub struct Player {
  view: NativeView,
  surface: Retained<AVPlayerView>,
  clip: Option<Playback>,
  muted: bool,
  offscreen: bool,
}

/// A paused neighbor whose initial seek runs without disturbing the viewer.
pub struct WarmClip(Playback);

impl WarmClip {
  pub fn asset(&self) -> &PreparedMedia {
    &self.0.asset
  }

  pub fn ready(&self) -> bool {
    self.0.seek.is_none() && !self.0.seek_failed
  }

  /// A displaced player can serve the return jump only at its entry frame.
  /// Never carry an audition, pending seek or playback boundary across it.
  pub fn parked_at_start(&self) -> bool {
    let p = &self.0;
    self.ready()
      && p.preview.is_none()
      && p.boundary.is_none()
      && p.scan.is_none()
      && p.rate() == 0.
      && p.source_ms() == p.start_ms
      && p.error().is_none()
  }

  /// Limit the initial playback pass without seeking the prepared frame again.
  pub fn preview_intro(&mut self, duration_ms: u64) {
    let clip = &mut self.0;
    let end = clip.start_ms.saturating_add(duration_ms).min(clip.end_ms);
    if end > clip.start_ms {
      clip.set_preview(clip.start_ms..end, Audition::Once);
    }
  }

  pub fn prepare(&mut self) -> Result<bool, String> {
    self.0.update_seek(None);
    if let Some(error) = self.0.error() {
      return Err(error);
    }
    Ok(self.0.seek.is_none())
  }
}

impl Player {
  pub fn new(window: &mut Window, cx: &mut App, offscreen: bool) -> Result<Self, String> {
    let main_thread = MainThreadMarker::new()
      .ok_or_else(|| "The video view must be created on the main thread.".to_string())?;
    // SAFETY: The player view is created and configured on the AppKit main thread.
    let (surface, view) = unsafe {
      let surface =
        AVPlayerView::initWithFrame(AVPlayerView::alloc(main_thread), Default::default());
      surface.setControlsStyle(AVPlayerViewControlsStyle::None);
      surface.setUpdatesNowPlayingInfoCenter(false);
      // GPUI retains the NSView and manages its frame and visibility from here.
      let view = NativeView::new(NonNull::from(&*surface).cast(), window, cx)
        .map_err(|error| format!("Could not embed the video view: {error}"))?;
      (surface, view)
    };
    view.set_background(rgb(0x000000), cx);
    Ok(Self {
      surface,
      view,
      clip: None,
      muted: offscreen,
      offscreen,
    })
  }

  // The waveform reader and offscreen still decoder reuse the inspected
  // asset. Neither needs to open the current recording a second time.
  pub fn loaded_asset(&self) -> Option<PreparedMedia> {
    self
      .clip
      .as_ref()
      .map(|playback| playback.asset.as_ref().clone())
  }

  pub fn using_proxy(&self) -> bool {
    self.clip.as_ref().is_some_and(|p| p.asset.proxy)
  }

  pub fn view(&self) -> NativeView {
    self.view.clone()
  }

  pub fn aspect_ratio(&self) -> Option<f32> {
    self.clip.as_ref().map(|p| p.asset.aspect_ratio)
  }

  pub fn load(&mut self, asset: PreparedMedia, at_ms: u64) -> Result<(), String> {
    self.unload();
    self.clip = Some(Playback::new(asset, at_ms, self.muted, self.offscreen)?);
    Ok(())
  }

  pub fn warm(&self, asset: PreparedMedia, reverse: bool) -> Result<WarmClip, String> {
    let at_ms = if reverse {
      asset.end_ms
    } else {
      asset.start_ms
    };
    Playback::new(asset, at_ms, self.muted, self.offscreen).map(WarmClip)
  }

  /// Switch only after `WarmClip::prepare` has confirmed the initial seek.
  pub fn swap(&mut self, warm: &mut WarmClip, rate: f32, music_delay_ms: Option<u64>) -> bool {
    let Some(current) = self.clip.as_mut() else {
      return false;
    };
    if !warm.ready() {
      return false;
    }
    let next = &mut warm.0;
    // Recover the host time of the join before retargeting the surface.
    // Never skip an entire short shot to compensate for a late handoff.
    let join = music_delay_ms
      .filter(|delay| rate == 1. && *delay < next.end_ms - next.start_ms)
      .map(|delay| unsafe {
        CMClock::host_time_clock()
          .time()
          .subtract(media_time(delay))
      });
    // Mute may have changed while the neighbor was seeking.
    unsafe { next.player.setMuted(self.muted) };
    // The caller can keep the paused player and swap it back without a seek.
    next.attach(&self.surface);
    current.attached = false;
    std::mem::swap(current, next);
    if rate.is_finite() && rate != 0. {
      current.start_playback(rate, join);
    }
    true
  }

  pub fn unload(&mut self) {
    if self.clip.is_some() {
      // SAFETY: The view is live and accessed on the main thread.
      unsafe { self.surface.setPlayer(None) };
      self.clip = None;
    }
  }

  pub fn seek(&mut self, source_ms: u64) {
    if let Some(clip) = &mut self.clip {
      clip.clear_preview();
      clip.request_seek(source_ms, clip.rate());
    }
  }

  pub fn play(&mut self) {
    self.shuttle(1.);
  }

  pub fn play_range(&mut self, range: Range<u64>, mode: Audition) {
    let Some(clip) = &mut self.clip else { return };
    if range.start < clip.start_ms || range.end > clip.end_ms || range.is_empty() {
      return;
    }
    clip.request_seek(range.start, 1.);
    clip.set_preview(range, mode);
  }

  pub fn marked_preview(&self) -> Option<&Range<u64>> {
    let preview = self.clip.as_ref()?.preview.as_ref()?;
    matches!(preview.mode, Audition::Once | Audition::Loop).then_some(&preview.range)
  }

  pub fn cancel_preview(&mut self) {
    if self
      .clip
      .as_ref()
      .is_some_and(|clip| clip.preview.is_some())
    {
      self.pause();
    }
  }

  pub fn frame_bounds(&self) -> Option<Range<u64>> {
    Some(self.clip.as_ref()?.frame_bounds(false))
  }

  pub fn frame_at_ms(&self, source_ms: u64) -> Option<Range<u64>> {
    Some(
      self
        .clip
        .as_ref()?
        .frame_bounds_at(media_time(source_ms), false),
    )
  }

  pub fn jog_target(&self, at: u64, steps: i16) -> Option<u64> {
    let clip = self.clip.as_ref()?;
    (clip.start_ms..=clip.end_ms)
      .contains(&at)
      .then(|| clip.jog_target(at, steps))
  }

  // Out is exclusive in the data model. Navigate to the first instant
  // of its last sample so stepping forward leaves the selection.
  pub fn last_frame_start(&self, range: &Range<u64>) -> Option<u64> {
    let frame = self.frame_at_ms(range.end.checked_sub(1)?)?;
    Some(frame.start.max(range.start))
  }

  pub fn shuttle(&mut self, rate: f32) {
    if rate == 0. || !rate.is_finite() {
      self.pause();
      return;
    }
    let Some(clip) = &mut self.clip else {
      return;
    };
    clip.boundary = None;
    clip.clear_preview();
    let position = clip.source_ms();
    clip.scan = None;
    if rate > 0. && position == clip.end_ms {
      clip.request_seek(clip.start_ms, rate);
    } else if rate < 0. && (position == clip.start_ms || position == clip.end_ms) {
      clip.request_seek(clip.end_ms, rate);
    } else if let Some(seek) = &mut clip.seek {
      seek.resume_rate = rate;
    } else if !clip.seek_failed {
      clip.start_playback(rate, None);
    }
  }

  pub fn pause(&mut self) {
    if let Some(clip) = &mut self.clip {
      clip.boundary = None;
      clip.scan = None;
      if let Some(seek) = &mut clip.seek {
        seek.resume_rate = 0.;
      }
      // SAFETY: The player is live and accessed on the main thread.
      unsafe { clip.player.pause() };
      clip.clear_preview();
    }
  }

  pub fn step_frame(&mut self, direction: i32) {
    self.pause();
    if let Some(clip) = &mut self.clip
      && direction != 0
    {
      let frame = clip.frame_bounds(direction < 0);
      let target = if direction < 0 {
        frame.start
      } else {
        frame.end
      };
      clip.request_seek(target, 0.);
    }
  }

  pub fn set_muted(&mut self, muted: bool) {
    let muted = muted || self.offscreen;
    if self.muted == muted {
      return;
    }
    self.muted = muted;
    if let Some(clip) = &self.clip {
      // SAFETY: The player is live and accessed on the main thread.
      unsafe { clip.player.setMuted(muted) };
    }
  }

  /// After polling, consume a natural stop once, preserving the signed shuttle rate.
  pub fn take_boundary_rate(&mut self) -> Option<f32> {
    let clip = self.clip.as_mut()?;
    let boundary = clip.boundary.as_ref()?;
    if clip.seek.is_some() || clip.rate() != 0. {
      return None;
    }
    let rate = boundary.completed_rate()?;
    clip.boundary = None;
    Some(rate)
  }

  pub fn snapshot(&mut self) -> Snapshot {
    let Some(clip) = &mut self.clip else {
      return Snapshot::default();
    };
    clip.update_seek(Some(&self.surface));
    let error = clip.error();
    let mut rate = if error.is_some() {
      clip.boundary = None;
      clip.clear_preview();
      0.
    } else {
      clip.finish_preview();
      clip.advance_scan();
      clip.rate()
    };
    let source_ms = clip.source_ms();
    // The native end notification can follow the actual out point by
    // several display refreshes. Consume that edge exactly once.
    if source_ms == clip.end_ms
      && clip.seek.is_none()
      && matches!(clip.boundary, Some(Boundary::Native { rate: 1., .. }))
    {
      unsafe { clip.player.pause() };
      clip.boundary = Some(Boundary::Reached(1.));
      rate = 0.;
    }
    Snapshot {
      start_ms: clip.start_ms,
      end_ms: clip.end_ms,
      source_ms,
      playing: rate != 0.,
      seeking: error.is_none() && clip.seek.is_some(),
      audition: clip.preview.as_ref().map(|preview| preview.mode),
      rate,
      ready: error.is_none() && clip.attached,
      error,
    }
  }
}

impl Drop for Player {
  fn drop(&mut self) {
    self.unload();
  }
}

struct Playback {
  asset: Box<PreparedMedia>,
  item: Retained<AVPlayerItem>,
  player: Retained<AVPlayer>,
  track: Retained<AVAssetTrack>,
  start_ms: u64,
  end_ms: u64,
  preview: Option<Preview>,
  boundary: Option<Boundary>,
  seek: Option<PendingSeek>,
  scan: Option<Scan>,
  at_end: bool,
  attached: bool,
  seek_failed: bool,
  disable_audio_on_ready: bool,
}

struct Scan {
  origin_ms: u64,
  started: Instant,
  rate: f32,
}

/// Native notifications belong to exactly one uninterrupted playback pass.
/// Scanning uses exact seeks instead, so it signals the final seek explicitly.
enum Boundary {
  Native {
    rate: f32,
    observer: Retained<ProtocolObject<dyn NSObjectProtocol>>,
    ended: Receiver<()>,
  },
  Reached(f32),
}

impl Boundary {
  fn observe(item: &AVPlayerItem, rate: f32) -> Self {
    let (sender, ended) = mpsc::channel();
    let block = RcBlock::new(move |_: NonNull<NSNotification>| {
      let _ = sender.send(());
    });
    // SAFETY: The center copies the block. Delivery can occur on any thread,
    // and the callback only signals its own pass's channel.
    let observer = unsafe {
      NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
        Some(AVPlayerItemDidPlayToEndTimeNotification),
        Some(item),
        None,
        &block,
      )
    };
    Self::Native {
      rate,
      observer,
      ended,
    }
  }

  fn completed_rate(&self) -> Option<f32> {
    match self {
      Self::Native { rate, ended, .. } => ended.try_recv().ok().map(|()| *rate),
      Self::Reached(rate) => Some(*rate),
    }
  }
}

impl Drop for Boundary {
  fn drop(&mut self) {
    if let Self::Native { observer, .. } = self {
      // SAFETY: This is the same token and center used for registration.
      unsafe { NSNotificationCenter::defaultCenter().removeObserver(observer.as_ref()) };
    }
  }
}

struct PendingSeek {
  source_ms: u64,
  resume_rate: f32,
  in_flight: Option<InFlightSeek>,
}

struct InFlightSeek {
  source_ms: u64,
  completion: Receiver<bool>,
}

impl Drop for Playback {
  fn drop(&mut self) {
    self.boundary = None;
    // A discarded neighbor may still be seeking. Its completion handler only
    // owns a sender and cannot affect a replacement player.
    unsafe {
      self.player.pause();
      self.item.cancelPendingSeeks();
      self.player.replaceCurrentItemWithPlayerItem(None);
    }
  }
}

impl Playback {
  fn new(asset: PreparedMedia, at_ms: u64, muted: bool, offscreen: bool) -> Result<Self, String> {
    if asset.start_ms >= asset.end_ms || asset.end_ms > i64::MAX as u64 {
      return Err("Invalid clip time range.".into());
    }

    let main_thread = MainThreadMarker::new()
      .ok_or_else(|| "The video player must load media on the main thread.".to_string())?;
    let track = asset
      .video_track()
      .ok_or_else(|| "The video track is unavailable.".to_string())?;
    let item = asset.create_item(main_thread);
    // SAFETY: AVFoundation objects are configured and accessed on the main thread.
    let player = unsafe {
      item.setForwardPlaybackEndTime(media_time(asset.end_ms));
      item.setReversePlaybackEndTime(media_time(asset.start_ms));
      let player = AVPlayer::playerWithPlayerItem(Some(&item), main_thread);
      player.setActionAtItemEnd(AVPlayerActionAtItemEnd::Pause);
      player.setMuted(muted);
      player
    };
    let mut clip = Self {
      item,
      player,
      track,
      start_ms: asset.start_ms,
      end_ms: asset.end_ms,
      asset: Box::new(asset),
      preview: None,
      boundary: None,
      seek: None,
      scan: None,
      at_end: false,
      attached: false,
      seek_failed: false,
      disable_audio_on_ready: offscreen,
    };
    clip.request_seek(at_ms, 0.);
    Ok(clip)
  }

  fn attach(&mut self, surface: &AVPlayerView) {
    if !self.attached {
      // SAFETY: The player and view are live on the AppKit main thread.
      unsafe { surface.setPlayer(Some(&self.player)) };
      self.attached = true;
    }
  }

  fn finish_preview(&mut self) {
    let Some(preview) = &self.preview else { return };
    if self.seek.is_some() || self.rate() != 0. || self.source_ms() < preview.range.end {
      return;
    }
    match preview.mode {
      Audition::Loop => self.request_seek(preview.range.start, 1.),
      Audition::Once => self.clear_preview(),
      Audition::Around(around) => {
        self.clear_preview();
        self.request_seek(around.anchor_ms, 0.);
      }
    }
  }

  fn set_preview(&mut self, range: Range<u64>, mode: Audition) {
    // AVFoundation enforces the stop even between UI updates.
    unsafe { self.item.setForwardPlaybackEndTime(media_time(range.end)) };
    self.preview = Some(Preview { range, mode });
  }

  fn clear_preview(&mut self) {
    if self.preview.take().is_some() {
      // Restore the clip boundary before ordinary playback or seeking.
      unsafe { self.item.setForwardPlaybackEndTime(media_time(self.end_ms)) };
    }
  }

  fn request_seek(&mut self, source_ms: u64, rate: f32) {
    self.boundary = None;
    self.scan = None;
    let source_ms = source_ms.clamp(self.start_ms, self.end_ms);
    let resume_rate =
      if (rate > 0. && source_ms == self.end_ms) || (rate < 0. && source_ms == self.start_ms) {
        0.
      } else {
        rate
      };
    if let Some(seek) = &mut self.seek {
      // Keep one native seek active and retain only the newest scrub target.
      seek.source_ms = source_ms;
      seek.resume_rate = resume_rate;
    } else {
      // SAFETY: The player is live and accessed on the main thread.
      unsafe { self.player.pause() };
      self.seek = Some(PendingSeek {
        source_ms,
        resume_rate,
        in_flight: None,
      });
    }
    self.seek_failed = false;
    self.start_seek();
  }

  fn start_seek(&mut self) {
    let Some(seek) = &mut self.seek else {
      return;
    };
    // SAFETY: The player item is live and accessed on the main thread.
    if seek.in_flight.is_some() || unsafe { self.item.status() } != AVPlayerItemStatus::ReadyToPlay
    {
      return;
    }
    if self.disable_audio_on_ready {
      // Muting alone still starts an output queue. Its hardware clock can
      // stall a hidden player's video and even block currentTime on pause.
      // SAFETY: Track selection is available at ReadyToPlay. This runs on
      // the main thread before the first seek of each local item.
      unsafe {
        if let Some(audio) = AVMediaTypeAudio {
          let tracks = self.item.tracks();
          for index in 0..tracks.count() {
            let track = tracks.objectAtIndex(index);
            if track.assetTrack().is_some_and(|t| &*t.mediaType() == audio) {
              track.setEnabled(false);
            }
          }
        }
      }
      self.disable_audio_on_ready = false;
    }
    // At the out point, hold a frame from within the clip while reporting the
    // exact out point to the timeline.
    let frame_ms = seek.source_ms.min(self.end_ms - 1);
    let (sender, receiver) = mpsc::channel();
    let completion = RcBlock::new(move |finished: Bool| {
      let _ = sender.send(finished.as_bool());
    });
    seek.in_flight = Some(InFlightSeek {
      source_ms: seek.source_ms,
      completion: receiver,
    });
    // SAFETY: The player is live. AVFoundation copies the completion block and
    // can call it from another thread, where it only signals its seek's channel.
    unsafe {
      self
        .player
        .seekToTime_toleranceBefore_toleranceAfter_completionHandler(
          media_time(frame_ms),
          media_time(0),
          media_time(0),
          &completion,
        );
    }
  }

  fn update_seek(&mut self, surface: Option<&AVPlayerView>) {
    self.start_seek();
    let Some(seek) = &mut self.seek else {
      return;
    };
    let Some(in_flight) = &seek.in_flight else {
      return;
    };
    let finished = match in_flight.completion.try_recv() {
      Ok(finished) => finished,
      Err(TryRecvError::Disconnected) => false,
      Err(TryRecvError::Empty) => return,
    };
    if in_flight.source_ms != seek.source_ms {
      seek.in_flight = None;
      self.start_seek();
      return;
    }
    if finished {
      self.at_end = seek.source_ms == self.end_ms;
      let rate = seek.resume_rate;
      if let Some(surface) = surface {
        self.attach(surface);
        if rate != 0. {
          self.start_playback(rate, None);
        }
      }
    }
    self.seek_failed = !finished;
    self.seek = None;
  }

  fn source_time(&self) -> CMTime {
    if let Some(seek) = &self.seek {
      return media_time(seek.source_ms);
    }
    if self.at_end {
      return media_time(self.end_ms);
    }
    // SAFETY: The player is live and accessed on the main thread.
    unsafe { self.player.currentTime() }
  }

  fn source_ms(&self) -> u64 {
    let seconds = unsafe { self.source_time().seconds() };
    ((seconds * 1000.0).round() as u64).clamp(self.start_ms, self.end_ms)
  }

  fn rate(&self) -> f32 {
    if let Some(scan) = &self.scan {
      return scan.rate;
    }
    if let Some(seek) = &self.seek {
      // Keep the transport direction until a scan's final frame is decoded.
      if let Some(Boundary::Reached(rate)) = &self.boundary {
        return *rate;
      }
      return seek.resume_rate;
    }
    // SAFETY: The player is live and accessed on the main thread.
    unsafe { self.player.rate() }
  }

  fn start_playback(&mut self, rate: f32, join: Option<CMTime>) {
    self.at_end = false;
    // SAFETY: The item is ready and all player operations run on the main thread.
    unsafe {
      let supported = match rate {
        r if r < -1. => self.item.canPlayFastReverse(),
        -1. => self.item.canPlayReverse(),
        r if r < 0. => self.item.canPlaySlowReverse(),
        r if r < 1. => self.item.canPlaySlowForward(),
        r if r > 2. => self.item.canPlayFastForward(),
        _ => true,
      };
      if supported {
        self.boundary = self
          .preview
          .is_none()
          .then(|| Boundary::observe(&self.item, rate));
        // Account for the surface change as well. Leave at least 100 ms
        // of visible footage, even when a short incoming shot is late.
        if let Some(join) = join.filter(|join| {
          let elapsed_ms = CMClock::host_time_clock().time().subtract(*join).seconds() * 1000.;
          elapsed_ms + 100. < (self.end_ms - self.start_ms) as f64
        }) {
          // A host-time start requires automatic stall waiting to be off.
          // The incoming item has already completed its exact seek.
          self.player.setAutomaticallyWaitsToMinimizeStalling(false);
          self
            .player
            .setRate_time_atHostTime(rate, kCMTimeInvalid, join);
        } else {
          self.player.setAutomaticallyWaitsToMinimizeStalling(true);
          self.player.setRate(rate);
        }
      } else {
        self.player.pause();
        self.scan = Some(Scan {
          origin_ms: self.source_ms(),
          started: Instant::now(),
          rate,
        });
      }
    }
  }

  // For rates the decoder cannot play, sample the source against a wall clock.
  // Keep at most one exact seek outstanding, even when decoding a slow codec.
  fn advance_scan(&mut self) {
    if self.seek.is_some() {
      return;
    }
    let Some(scan) = self.scan.take() else { return };
    let offset_ms = scan.started.elapsed().as_secs_f64() * 1000. * f64::from(scan.rate);
    let target = scan
      .origin_ms
      .saturating_add_signed(offset_ms.round() as i64);
    if target != self.source_ms() {
      self.request_seek(target, 0.);
    }
    if (scan.rate > 0. && target < self.end_ms) || (scan.rate < 0. && target > self.start_ms) {
      self.scan = Some(scan);
    } else if self.preview.is_none() {
      // A failed or canceled seek discards this signal before it can be taken.
      self.boundary = Some(Boundary::Reached(scan.rate));
    }
  }

  fn error(&self) -> Option<String> {
    // SAFETY: The player and item are live and accessed on the main thread.
    unsafe {
      if self.item.status() == AVPlayerItemStatus::Failed
        || self.player.status() == AVPlayerStatus::Failed
      {
        return Some(
          self
            .item
            .error()
            .or_else(|| self.player.error())
            .map(|error| error.localizedDescription().to_string())
            .unwrap_or_else(|| "AVFoundation could not play this clip.".into()),
        );
      }
    }
    self
      .seek_failed
      .then(|| "Could not seek in this clip.".into())
  }
}

fn media_time(ms: u64) -> CMTime {
  // SAFETY: The scale is positive and loaded clip timestamps fit in i64.
  unsafe { CMTime::new(ms as i64, 1000) }
}
