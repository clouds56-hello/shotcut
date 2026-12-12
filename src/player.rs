use crate::media::PreparedMedia;
use block2::RcBlock;
use gpui::{App, NativeView, Window, rgb};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained, runtime::Bool};
use objc2_av_foundation::{
  AVAssetTrack, AVPlayer, AVPlayerActionAtItemEnd, AVPlayerItem, AVPlayerItemStatus, AVPlayerStatus,
};
use objc2_av_kit::{AVPlayerView, AVPlayerViewControlsStyle};
use objc2_core_media::{CMTime, CMTimeRoundingMethod};
use std::{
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
  pub rate: f32,
  pub ready: bool,
  pub error: Option<String>,
}

pub struct Player {
  view: NativeView,
  surface: Retained<AVPlayerView>,
  clip: Option<Playback>,
  muted: bool,
}

impl Player {
  pub fn new(window: &mut Window, cx: &mut App) -> Result<Self, String> {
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
      muted: false,
    })
  }

  pub fn view(&self) -> NativeView {
    self.view.clone()
  }

  pub fn load(&mut self, asset: PreparedMedia, at_ms: u64) -> Result<(), String> {
    self.unload();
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
      player.setMuted(self.muted);
      player
    };
    let mut clip = Playback {
      item,
      player,
      track,
      start_ms: asset.start_ms,
      end_ms: asset.end_ms,
      previewing: false,
      seek: None,
      scan: None,
      at_end: false,
      attached: false,
      seek_failed: false,
    };
    clip.request_seek(at_ms, 0.);
    self.clip = Some(clip);
    Ok(())
  }

  pub fn unload(&mut self) {
    let Some(clip) = self.clip.take() else {
      return;
    };
    // SAFETY: The view and player are still live and accessed on the main thread.
    unsafe {
      clip.player.pause();
      self.surface.setPlayer(None);
      clip.player.replaceCurrentItemWithPlayerItem(None);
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

  pub fn play_range(&mut self, range: std::ops::Range<u64>) {
    let Some(clip) = &mut self.clip else { return };
    if range.start < clip.start_ms || range.end > clip.end_ms || range.is_empty() {
      return;
    }
    clip.request_seek(range.start, 1.);
    // AVFoundation enforces the stop even between UI updates.
    unsafe { clip.item.setForwardPlaybackEndTime(media_time(range.end)) };
    clip.previewing = true;
  }

  pub fn cancel_preview(&mut self) {
    if self.clip.as_ref().is_some_and(|clip| clip.previewing) {
      self.pause();
    }
  }

  pub fn frame_bounds(&self) -> Option<std::ops::Range<u64>> {
    let clip = self.clip.as_ref()?;
    let current = clip.source_ms();
    if current == clip.end_ms {
      let start = clip
        .adjacent_frame(current, -1)
        .clamp(clip.start_ms, clip.end_ms - 1);
      return Some(start..clip.end_ms);
    }
    let next = clip
      .adjacent_frame(current, 1)
      .clamp(current + 1, clip.end_ms);
    Some(current..next)
  }

  pub fn shuttle(&mut self, rate: f32) {
    if rate == 0. || !rate.is_finite() {
      self.pause();
      return;
    }
    let Some(clip) = &mut self.clip else {
      return;
    };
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
      clip.start_playback(rate);
    }
  }

  pub fn pause(&mut self) {
    if let Some(clip) = &mut self.clip {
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
      let target = clip.adjacent_frame(clip.source_ms(), direction.signum());
      clip.request_seek(target, 0.);
    }
  }

  pub fn set_muted(&mut self, muted: bool) {
    self.muted = muted;
    if let Some(clip) = &self.clip {
      // SAFETY: The player is live and accessed on the main thread.
      unsafe { clip.player.setMuted(muted) };
    }
  }

  pub fn snapshot(&mut self) -> Snapshot {
    let Some(clip) = &mut self.clip else {
      return Snapshot::default();
    };
    clip.update_seek(&self.surface);
    let error = clip.error();
    let rate = if error.is_some() {
      0.
    } else {
      clip.advance_scan();
      clip.rate()
    };
    Snapshot {
      start_ms: clip.start_ms,
      end_ms: clip.end_ms,
      source_ms: clip.source_ms(),
      playing: rate != 0.,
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
  item: Retained<AVPlayerItem>,
  player: Retained<AVPlayer>,
  track: Retained<AVAssetTrack>,
  start_ms: u64,
  end_ms: u64,
  previewing: bool,
  seek: Option<PendingSeek>,
  scan: Option<Scan>,
  at_end: bool,
  attached: bool,
  seek_failed: bool,
}

struct Scan {
  origin_ms: u64,
  started: Instant,
  rate: f32,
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

impl Playback {
  fn clear_preview(&mut self) {
    if self.previewing {
      self.previewing = false;
      // Restore the clip boundary before ordinary playback or seeking.
      unsafe { self.item.setForwardPlaybackEndTime(media_time(self.end_ms)) };
    }
  }

  fn request_seek(&mut self, source_ms: u64, rate: f32) {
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

  fn update_seek(&mut self, surface: &AVPlayerView) {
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
      // SAFETY: The view and player are live and accessed on the main thread.
      unsafe {
        if !self.attached {
          // Reveal the video only once the initial seek reaches the clip.
          surface.setPlayer(Some(&self.player));
          self.attached = true;
        }
      }
      if seek.resume_rate != 0. {
        let rate = seek.resume_rate;
        self.start_playback(rate);
      }
    }
    self.seek_failed = !finished;
    self.seek = None;
  }

  fn source_ms(&self) -> u64 {
    if let Some(seek) = &self.seek {
      return seek.source_ms;
    }
    if self.at_end {
      return self.end_ms;
    }
    // SAFETY: The player is live and accessed on the main thread.
    let seconds = unsafe { self.player.currentTime().seconds() };
    ((seconds * 1000.0).round() as u64).clamp(self.start_ms, self.end_ms)
  }

  fn rate(&self) -> f32 {
    if let Some(scan) = &self.scan {
      return scan.rate;
    }
    if let Some(seek) = &self.seek {
      return seek.resume_rate;
    }
    // SAFETY: The player is live and accessed on the main thread.
    unsafe { self.player.rate() }
  }

  fn start_playback(&mut self, rate: f32) {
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
        self.player.setRate(rate);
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
    }
  }

  fn adjacent_frame(&self, current: u64, direction: i32) -> u64 {
    let from_out = current == self.end_ms && direction < 0;
    let at_ms = current.min(self.end_ms - 1);
    // AVPlayerItem.stepByCount ignores playback end times. Resolve the adjacent
    // sample in presentation order, then apply both trim bounds before seeking.
    // SAFETY: The loaded video track is retained and each cursor stays on this thread.
    unsafe {
      if self.track.canProvideSampleCursors()
        && let Some(cursor) = self
          .track
          .makeSampleCursorWithPresentationTimeStamp(media_time(at_ms))
      {
        if !from_out && cursor.stepInPresentationOrderByCount(i64::from(direction)) == 0 {
          return if direction < 0 {
            self.start_ms
          } else {
            self.end_ms
          };
        }
        // Round up so that a subsequent step still starts on the resolved sample.
        let timestamp = cursor.presentationTimeStamp();
        if timestamp.seconds().is_finite() {
          return timestamp
            .convert_scale(1000, CMTimeRoundingMethod::RoundTowardPositiveInfinity)
            .value
            .max(0) as u64;
        }
      }

      let fps = self.track.nominalFrameRate();
      let duration_ms = if fps.is_finite() && fps > 0. {
        (1000. / fps).round().max(1.) as i64
      } else {
        33
      };
      current.saturating_add_signed(i64::from(direction) * duration_ms)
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
