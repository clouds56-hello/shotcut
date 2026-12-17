//! Full-song export can explicitly keep the original AAC packets. Check
//! the source stream outside the UI thread before rendering any pictures.
use super::process::local;
use super::{FPS, Plan, Video};
use serde::{Deserialize, Serialize};
use std::{
  path::PathBuf,
  process::{Command, Stdio},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AudioMode {
  #[default]
  Mix,
  CopyMusic,
}

#[derive(Deserialize)]
struct Probe {
  streams: Vec<Stream>,
}

#[derive(Deserialize)]
struct Stream {
  codec_name: String,
  channels: u32,
  sample_rate: String,
  time_base: String,
  start_pts: i64,
  duration_ts: u64,
}

impl Stream {
  fn check(&self, ms: u64) -> Result<(), String> {
    if self.codec_name != "aac" || self.channels != 2 {
      return Err("Use a stereo AAC soundtrack or export the mix.".into());
    }
    let rate = self.sample_rate.parse::<u32>().unwrap_or_default();
    if rate == 0 || self.time_base != format!("1/{rate}") || self.start_pts != 0 {
      return Err("Use a soundtrack starting at zero with a sample clock.".into());
    }
    // The picture ends on a video frame. Preserve a sub-frame tail
    // without accidentally restoring a trimmed section of a longer song.
    let picture = u128::from(ms) * u128::from(rate);
    let music = u128::from(self.duration_ts) * 1000;
    if self.duration_ts == 0 || music.abs_diff(picture) * u128::from(FPS) >= 1000 * u128::from(rate)
    {
      return Err("Match the song and picture to within one frame or export the mix.".into());
    }
    Ok(())
  }
}

pub(crate) fn check_music_copy(plan: &Plan) -> Result<&std::path::Path, String> {
  let track = plan.music.as_ref().ok_or("Enable the music track first.")?;
  if !track.solo && !plan.recipe.mixer.a1.muted {
    return Err("Solo A2 or mute A1 before copying the original music.".into());
  }
  if track.level != 100 || !track.curve.is_empty() || plan.recipe.mixer.main != Default::default() {
    return Err(
      "Keep music at 100% without automation and the main output at 0 dB, or export the mix."
        .into(),
    );
  }
  let region = track
    .region
    .ok_or("Place the whole song at the start of the sequence.")?;
  if region.source_in_ms != 0
    || region.tape_in_ms != 0
    || region.fade_in_ms != 0
    || region.fade_out_ms != 0
  {
    return Err("Use music without trims, offset or fades, or export the mix.".into());
  }
  Ok(&track.path)
}

pub(super) fn original(plan: &Plan, request: &Video) -> Result<PathBuf, String> {
  let duration = plan.timeline.duration_ms();
  if request.range != (0..duration) {
    return Err("Copy the original music only for a full export.".into());
  }
  let path = local(check_music_copy(plan)?)?;
  let result = Command::new("ffprobe")
    .args([
      "-v",
      "error",
      "-protocol_whitelist",
      "file",
      "-f",
      "mov",
      "-i",
    ])
    .arg(&path)
    .args([
      "-select_streams",
      "a:0",
      "-show_entries",
      "stream=codec_name,channels,sample_rate,time_base,start_pts,duration_ts",
      "-of",
      "json",
    ])
    .stdin(Stdio::null())
    .stderr(Stdio::null())
    .output()
    .map_err(|_| "Cannot inspect music. Check the local FFprobe installation.")?;
  let error = "Use stereo AAC in M4A or MP4, or export the mix.";
  let report: Probe = serde_json::from_slice(&result.stdout).map_err(|_| error)?;
  report
    .streams
    .first()
    .filter(|_| result.status.success())
    .ok_or(error)?
    .check(duration)?;
  Ok(path)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn copy_requires_a_sample_clock_and_less_than_one_frame_of_difference() {
    let mut audio = Stream {
      codec_name: "aac".into(),
      channels: 2,
      sample_rate: "48000".into(),
      time_base: "1/48000".into(),
      start_pts: 0,
      duration_ts: 48_432,
    };
    audio.check(1000).unwrap();
    for samples in [0, 46_400, 49_600, 96_000] {
      audio.duration_ts = samples;
      assert!(audio.check(1000).is_err());
    }
    audio.duration_ts = 49_599;
    audio.check(1000).unwrap();
    audio.start_pts = 1;
    assert!(audio.check(1000).is_err());
    audio.start_pts = 0;
    audio.time_base = "1/90000".into();
    assert!(audio.check(1000).is_err());
    audio.time_base = "1/48000".into();
    audio.channels = 1;
    assert!(audio.check(1000).is_err());
    audio.channels = 2;
    audio.codec_name = "alac".into();
    assert!(audio.check(1000).is_err());
  }
}
