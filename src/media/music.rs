use super::{
  AudioBuffer,
  audio::{enabled_track, read_track},
  file_url, precise_asset, time_in_ms,
};
use objc2::{
  AnyThread,
  rc::{Retained, autoreleasepool},
};
use objc2_avf_audio::AVAudioPlayer;
use objc2_core_media::CMTimeRoundingMethod;
use objc2_foundation::NSURL;
use std::{fs, path::Path};

enum MusicError {
  File,
  Duration,
  NoAudio,
  Decode,
  Output,
}

// Native errors may include the full path of the selected file.
impl From<MusicError> for String {
  fn from(error: MusicError) -> Self {
    match error {
      MusicError::File => "The selected music file is unavailable.",
      MusicError::Duration => "The music file has no usable duration.",
      MusicError::NoAudio => "The music file has no readable audio track.",
      MusicError::Decode => "Could not decode the music file.",
      MusicError::Output => "Could not prepare music playback.",
    }
    .into()
  }
}

fn music_url(path: &Path) -> Result<Retained<NSURL>, MusicError> {
  let path = fs::canonicalize(path).map_err(|_| MusicError::File)?;
  if !path.is_file() {
    return Err(MusicError::File);
  }
  file_url(&path).map_err(|_| MusicError::File)
}

/// Decode on a background worker without requiring a video track. Returning
/// false from the callback cancels decoding and keeps the full track duration.
#[allow(deprecated)]
pub(crate) fn read_music(
  path: &Path,
  mut consume: impl FnMut(u64, AudioBuffer<'_>) -> bool,
) -> Result<u64, String> {
  autoreleasepool(|_| {
    let url = music_url(path)?;
    let asset = precise_asset(&url);
    let track = enabled_track(&asset)
      .map_err(|_| MusicError::Decode)?
      .ok_or(MusicError::NoAudio)?;
    // In AAC files the container duration can exclude an extra priming
    // interval. The edited track end agrees with the decoded samples.
    let duration_ms = time_in_ms(
      unsafe { track.timeRange().end() },
      CMTimeRoundingMethod::RoundHalfAwayFromZero,
    )
    .filter(|ms| *ms > 0)
    .ok_or(MusicError::Duration)? as u64;
    let mut has_samples = false;
    read_track(&asset, &track, None, |buffer| {
      has_samples = true;
      consume(duration_ms, buffer)
    })
    .map_err(|_| MusicError::Decode)?;
    if !has_samples {
      return Err(MusicError::NoAudio.into());
    }
    Ok(duration_ms)
  })
}

/// Owned by the viewer thread. The decoder runs separately from this player.
pub(crate) struct MusicPlayer {
  player: Retained<AVAudioPlayer>,
  duration_ms: u64,
}

impl MusicPlayer {
  /// Validate the decoded file and duration in both modes. Hidden review
  /// uses the picture clock and must never start the hardware output queue.
  pub(crate) fn open(path: &Path, offscreen: bool) -> Result<(u64, Option<Self>), String> {
    // The file URL is retained during initialization. The player stays on
    // this thread and starts muted until the viewer applies its mix.
    autoreleasepool(|_| unsafe {
      let url = music_url(path)?;
      let player = AVAudioPlayer::initWithContentsOfURL_error(AVAudioPlayer::alloc(), &url)
        .map_err(|_| MusicError::Decode)?;
      let duration = (player.duration() * 1000.).round();
      if !duration.is_finite() || duration < 1. || duration > i64::MAX as f64 {
        return Err(MusicError::Duration.into());
      }
      let duration_ms = duration as u64;
      if offscreen {
        return Ok((duration_ms, None));
      }
      player.setVolume(0.);
      if !player.prepareToPlay() {
        return Err(MusicError::Output.into());
      }
      Ok((
        duration_ms,
        Some(Self {
          player,
          duration_ms,
        }),
      ))
    })
  }

  pub(crate) fn position_ms(&self) -> u64 {
    let position = unsafe { self.player.currentTime() };
    ((position * 1000.).round() as u64).min(self.duration_ms)
  }

  pub(crate) fn playing(&self) -> bool {
    unsafe { self.player.isPlaying() }
  }

  pub(crate) fn play(&self) -> bool {
    unsafe { self.player.play() }
  }

  pub(crate) fn pause(&self) {
    unsafe { self.player.pause() };
  }

  pub(crate) fn seek(&self, ms: u64) {
    let seconds = ms.min(self.duration_ms) as f64 / 1000.;
    unsafe { self.player.setCurrentTime(seconds) };
  }

  pub(crate) fn set_volume(&self, volume: f32) {
    let volume = if volume.is_finite() {
      volume.clamp(0., 1.)
    } else {
      0.
    };
    unsafe { self.player.setVolume(volume) };
  }
}

impl Drop for MusicPlayer {
  fn drop(&mut self) {
    unsafe { self.player.stop() };
  }
}
