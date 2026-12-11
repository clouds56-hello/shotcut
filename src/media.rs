use crate::library::Clip;
use std::{
  env, fs,
  path::{Path, PathBuf},
  process::{Child, Command, Stdio},
};

pub fn preview_frame(
  source_dir: &Path,
  clip: &Clip,
  at_ms: Option<u64>,
) -> Result<Vec<u8>, String> {
  let duration = clip_duration(clip)?;
  let frame_ms = at_ms.unwrap_or(clip.start_ms + duration / 2);
  let frame_ms = frame_ms
    .max(clip.start_ms)
    .min(clip.end_ms - duration.min(34));
  let mut command = decoder(source_dir, clip, frame_ms)?;
  let output = command
    .args(["-t", &seconds(clip.end_ms - frame_ms), "-map", "0:v:0"])
    .args(["-frames:v", "1", "-an", "-sn", "-dn"])
    .args(["-vf", &video_filter(clip, 1200, 800)])
    .args(["-c:v", "mjpeg", "-q:v", "3", "-f", "image2pipe", "pipe:1"])
    .output()
    .map_err(|error| format!("Could not extract a preview frame: {error}"))?;
  if output.status.success() && !output.stdout.is_empty() {
    Ok(output.stdout)
  } else {
    let details = String::from_utf8_lossy(&output.stderr);
    let reason = details.lines().find(|line| !line.trim().is_empty());
    Err(match reason {
      Some(reason) => format!("Preview failed: {reason}"),
      None => "The clip has no previewable frame at this time.".into(),
    })
  }
}

pub struct Playback {
  player: Child,
  decoder: Child,
}

impl Drop for Playback {
  fn drop(&mut self) {
    stop(&mut self.player);
    stop(&mut self.decoder);
  }
}

pub fn play_clip(source_dir: &Path, clip: &Clip, at_ms: Option<u64>) -> Result<Playback, String> {
  let duration = clip_duration(clip)?;
  let start_ms = at_ms
    .unwrap_or(clip.start_ms)
    .max(clip.start_ms)
    .min(clip.end_ms - duration.min(34));
  let player = tool_path("ffplay", "CLIP_REVIEW_FFPLAY")?;

  // Decode the selected interval first so FFplay never starts at an earlier keyframe.
  let filter = format!("{},fps=30", video_filter(clip, 1080, 720));
  let mut decoder = decoder(source_dir, clip, start_ms)?
    .args(["-t", &seconds(clip.end_ms - start_ms)])
    .args(["-map", "0:v:0", "-map", "0:a:0?", "-vf", &filter])
    .args(["-c:v", "rawvideo", "-threads:v", "1", "-pix_fmt", "yuv420p"])
    .args(["-c:a", "pcm_s16le", "-ac", "2", "-ar", "48000"])
    .args(["-f", "nut", "pipe:1"])
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .spawn()
    .map_err(|error| format!("Could not decode the clip: {error}"))?;
  let Some(raw_media) = decoder.stdout.take() else {
    stop(&mut decoder);
    return Err("Could not connect the video stream to the player.".into());
  };
  match Command::new(player)
    .args([
      "-hide_banner",
      "-loglevel",
      "error",
      "-nostats",
      "-autoexit",
    ])
    .args([
      "-window_title",
      &format!("Clip preview · {}", clip.source_file),
    ])
    .args(["-protocol_whitelist", "pipe", "-f", "nut", "-i", "pipe:0"])
    .stdin(Stdio::from(raw_media))
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn()
  {
    Ok(player) => Ok(Playback { player, decoder }),
    Err(error) => {
      stop(&mut decoder);
      Err(format!("Could not start FFplay: {error}"))
    }
  }
}

fn clip_duration(clip: &Clip) -> Result<u64, String> {
  clip
    .end_ms
    .checked_sub(clip.start_ms)
    .filter(|duration| *duration > 0)
    .ok_or_else(|| "Invalid clip time range.".into())
}

fn decoder(source_dir: &Path, clip: &Clip, start_ms: u64) -> Result<Command, String> {
  let name = Path::new(&clip.source_file);
  if name.file_name() != Some(name.as_os_str()) || clip.source_file.contains('\\') {
    return Err("Invalid source filename.".into());
  }
  let source = fs::canonicalize(source_dir.join(name))
    .ok()
    .filter(|path| path.is_file())
    .ok_or_else(|| {
      format!(
        "Source file {} was not found in the selected folder.",
        clip.source_file
      )
    })?;
  let mut command = Command::new(tool_path("ffmpeg", "CLIP_REVIEW_FFMPEG")?);
  command
    .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-ss"])
    .arg(seconds(start_ms))
    .args(["-protocol_whitelist", "file,pipe"]);
  if clip
    .framing
    .as_ref()
    .and_then(|framing| framing.rotation_degrees)
    .is_some()
  {
    command.arg("-noautorotate");
  }
  command.arg("-i").arg(source).stdin(Stdio::null());
  Ok(command)
}

fn video_filter(clip: &Clip, max_width: u32, max_height: u32) -> String {
  let mut filters = Vec::new();
  if let Some(framing) = &clip.framing {
    match framing.rotation_degrees.unwrap_or(0).rem_euclid(360) {
      90 => filters.push("transpose=clock".into()),
      180 => filters.push("hflip,vflip".into()),
      270 => filters.push("transpose=cclock".into()),
      _ => {}
    }
    if let Some(crop) = &framing.landscape_crop {
      filters.push(format!(
        "crop={}:{}:{}:{}:exact=1",
        crop.width, crop.height, crop.x, crop.y
      ));
    }
  }
  filters.push(format!(
    "scale=w='min({max_width},iw)':h='min({max_height},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2,setsar=1"
  ));
  filters.join(",")
}

fn seconds(ms: u64) -> String {
  format!("{}.{:03}", ms / 1000, ms % 1000)
}

fn tool_path(program: &str, variable: &str) -> Result<PathBuf, String> {
  if let Some(path) = env::var_os(variable) {
    let path = PathBuf::from(path);
    if path.is_file() {
      return Ok(path);
    }
    return Err(format!(
      "{variable} does not point to an existing {program} executable."
    ));
  }
  let mut directories: Vec<_> = env::var_os("PATH")
    .map(|paths| env::split_paths(&paths).collect())
    .unwrap_or_default();
  if let Some(directory) = env::current_exe()
    .ok()
    .and_then(|path| path.parent().map(Path::to_path_buf))
  {
    directories.push(directory);
  }
  directories.extend(["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"].map(PathBuf::from));
  if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
    directories.push(home.join(".local/bin"));
  }
  directories
    .into_iter()
    .map(|directory| directory.join(program))
    .find(|path| path.is_file())
    .ok_or_else(|| format!("{program} is unavailable. Install FFmpeg or set {variable}."))
}

fn stop(child: &mut Child) {
  let _ = child.kill();
  let _ = child.wait();
}
