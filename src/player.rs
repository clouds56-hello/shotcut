use crate::media::PreparedMedia;
use block2::RcBlock;
use gpui::{App, NativeView, Window, rgb};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained, runtime::Bool};
use objc2_av_foundation::{
  AVPlayer, AVPlayerActionAtItemEnd, AVPlayerItem, AVPlayerItemStatus, AVPlayerStatus,
  AVPlayerTimeControlStatus,
};
use objc2_av_kit::{AVPlayerView, AVPlayerViewControlsStyle};
use objc2_core_media::CMTime;
use std::{
  ptr::NonNull,
  sync::mpsc::{self, Receiver, TryRecvError},
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
  pub start_ms: u64,
  pub end_ms: u64,
  pub source_ms: u64,
  pub playing: bool,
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
    let item = asset.create_item(main_thread);
    // SAFETY: AVFoundation objects are configured and accessed on the main thread.
    let player = unsafe {
      item.setForwardPlaybackEndTime(media_time(asset.end_ms));
      let player = AVPlayer::playerWithPlayerItem(Some(&item), main_thread);
      player.setActionAtItemEnd(AVPlayerActionAtItemEnd::Pause);
      player.setMuted(self.muted);
      player
    };
    let mut clip = Playback {
      item,
      player,
      start_ms: asset.start_ms,
      end_ms: asset.end_ms,
      seek: None,
      at_end: false,
      attached: false,
      seek_failed: false,
    };
    clip.request_seek(at_ms, false);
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
      clip.request_seek(source_ms, clip.playing());
    }
  }

  pub fn play(&mut self) {
    let Some(clip) = &mut self.clip else {
      return;
    };
    if clip.source_ms() == clip.end_ms {
      clip.request_seek(clip.start_ms, true);
    } else if let Some(seek) = &mut clip.seek {
      seek.resume = true;
    } else if !clip.seek_failed {
      // SAFETY: The player is live and accessed on the main thread.
      unsafe { clip.player.play() };
    }
  }

  pub fn pause(&mut self) {
    if let Some(clip) = &mut self.clip {
      if let Some(seek) = &mut clip.seek {
        seek.resume = false;
      }
      // SAFETY: The player is live and accessed on the main thread.
      unsafe { clip.player.pause() };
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
    Snapshot {
      start_ms: clip.start_ms,
      end_ms: clip.end_ms,
      source_ms: clip.source_ms(),
      playing: error.is_none() && clip.playing(),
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
  start_ms: u64,
  end_ms: u64,
  seek: Option<PendingSeek>,
  at_end: bool,
  attached: bool,
  seek_failed: bool,
}

struct PendingSeek {
  source_ms: u64,
  resume: bool,
  in_flight: Option<InFlightSeek>,
}

struct InFlightSeek {
  source_ms: u64,
  completion: Receiver<bool>,
}

impl Playback {
  fn request_seek(&mut self, source_ms: u64, resume: bool) {
    let source_ms = source_ms.clamp(self.start_ms, self.end_ms);
    let resume = resume && source_ms < self.end_ms;
    if let Some(seek) = &mut self.seek {
      // Keep one native seek active and retain only the newest scrub target.
      seek.source_ms = source_ms;
      seek.resume = resume;
    } else {
      // SAFETY: The player is live and accessed on the main thread.
      unsafe { self.player.pause() };
      self.seek = Some(PendingSeek {
        source_ms,
        resume,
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
        if seek.resume {
          self.player.play();
        }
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

  fn playing(&self) -> bool {
    if let Some(seek) = &self.seek {
      return seek.resume;
    }
    // SAFETY: The player is live and accessed on the main thread.
    unsafe { self.player.timeControlStatus() != AVPlayerTimeControlStatus::Paused }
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
