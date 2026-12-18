use super::process::{Pending, Process, directory, ffmpeg};
use super::{
  AudioMode, FPS, Picture, Plan, Renderer, Video, cached_audio, check, dimensions, times, validate,
};
use crate::compositor::lut_path;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::AtomicBool;

const CHUNK: usize = FPS as usize * 4;
// A scene shader change invalidates both sampled program previews and
// encoded chunks. Leave the source-only and audio caches intact.
pub(super) const SCENE_VERSION: &str = "scene-2";
const ENCODE_ERROR: &str = "Cannot encode the video stream.";
const MUX_ERROR: &str = "Cannot combine video and audio.";

pub(super) struct Key(Sha256);

impl Key {
  pub(super) fn new(version: &str) -> Self {
    let mut digest = Sha256::new();
    digest.update(version);
    Self(digest)
  }

  pub(super) fn add(&mut self, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|_| "Cannot fingerprint the render settings.")?;
    self.0.update((bytes.len() as u64).to_le_bytes());
    self.0.update(bytes);
    Ok(())
  }

  pub(super) fn media(&mut self, path: &Path) -> Result<(), String> {
    let m = path
      .metadata()
      .map_err(|_| "Cannot inspect a render input.")?;
    if !m.is_file() {
      return Err("Expected a local media file.".into());
    }
    self.add(&(
      m.dev(),
      m.ino(),
      m.len(),
      m.mtime(),
      m.mtime_nsec(),
      m.ctime(),
      m.ctime_nsec(),
    ))
  }

  pub(super) fn finish(self) -> String {
    self
      .0
      .finalize()
      .iter()
      .map(|v| format!("{v:02x}"))
      .collect()
  }
}

/// Only the worker constructs cache names. Recognize another worker publishing
/// the same immutable chunk concurrently, but never follow a link in its place.
pub(super) fn cached(
  path: &Path,
  cancel: &AtomicBool,
  build: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
  let invalid = "Invalid render cache entry. Clear the local render cache and try again.";
  let valid = || match path.symlink_metadata() {
    Ok(m) if m.is_file() && m.len() > 44 => {
      let mut header = [0u8; 12];
      File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|_| invalid)?;
      let recognized = if path.extension().is_some_and(|e| e == "wav") {
        &header[..4] == b"RIFF"
          && &header[8..] == b"WAVE"
          && u64::from(u32::from_le_bytes(header[4..8].try_into().unwrap())) + 8 == m.len()
      } else {
        &header[4..8] == b"ftyp"
      };
      if recognized {
        Ok(true)
      } else {
        Err(invalid.to_owned())
      }
    }
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
    _ => Err(invalid.to_owned()),
  };
  check(cancel)?;
  if !valid()?
    && let Err(err) = build()
    && !valid()?
  {
    return Err(err);
  }
  check(cancel)
}

pub(super) fn key(
  plan: &Plan,
  pictures: &[Picture],
  width: u32,
  hardware: bool,
) -> Result<String, String> {
  let mut key = Key::new("video-2");
  key.add(&(width, hardware, FPS, pictures))?;
  if pictures.iter().any(|p| p.program)
    && let Some(stage) = &plan.recipe.scene
  {
    key.add(&(SCENE_VERSION, stage))?;
    plan.stack.key(&mut key)?;
  }
  inputs(&mut key, plan, pictures)?;
  Ok(key.finish())
}

pub(super) fn inputs(key: &mut Key, plan: &Plan, pictures: &[Picture]) -> Result<(), String> {
  let mut rows = BTreeSet::new();
  let mut luts = BTreeSet::new();
  for p in pictures {
    for image in std::iter::once(&p.first).chain(&p.second) {
      if p.program && plan.recipe.scene.as_ref().is_some_and(|s| s.primary.hidden) {
        continue;
      }
      rows.insert(image.row);
      if let Some(name) = &image.layer.grade.filters.lut
        && !p.framing
      {
        luts.insert(name);
      }
    }
    if let Some(name) = &p.global.filters.lut {
      luts.insert(name);
    }
  }
  for row in rows {
    key.media(&plan.shot(row)?.path)?;
  }
  for name in luts {
    key.media(&lut_path(&plan.lut_dir, name)?)?;
  }
  Ok(())
}

pub fn video(
  plan: &Plan,
  request: &Video,
  cancel: &AtomicBool,
  mut progress: impl FnMut(f32),
) -> Result<(), String> {
  validate(plan, &request.range)?;
  dimensions(request.width)?;
  check(cancel)?;
  let output = Pending::new(&request.output)?;
  let cache = directory(&request.cache_dir)?;
  progress(0.);
  let audio = match request.audio {
    AudioMode::Mix => cached_audio(plan, request.range.clone(), &cache, cancel)?,
    AudioMode::CopyMusic => super::song::original(plan, request)?,
  };
  let stamp = || {
    let mut key = Key::new("export-audio");
    key.media(&audio)?;
    Ok::<_, String>(key.finish())
  };
  let song = (request.audio == AudioMode::CopyMusic)
    .then(stamp)
    .transpose()?;
  progress(0.1);
  let mut reported = 0.1;
  let mut update = |value: f32| {
    if value > reported {
      reported = value;
      progress(value);
    }
  };
  let hardware = request.hardware && cfg!(target_os = "macos");
  let chunks = match encode(plan, request, &cache, hardware, cancel, &mut update) {
    Err(e) if hardware && e == ENCODE_ERROR => {
      // Never splice two encoders' parameter sets into the same MP4.
      check(cancel)?;
      encode(plan, request, &cache, false, cancel, &mut update)?
    }
    result => result?,
  };
  mux(&chunks, &cache, &audio, request.audio, &output.path, cancel)?;
  if let Some(key) = song
    && stamp()? != key
  {
    return Err(
      "The original music file changed during export. Check the song and try again.".into(),
    );
  }
  output.publish(&request.output, cancel)?;
  progress(1.);
  Ok(())
}

fn encode(
  plan: &Plan,
  request: &Video,
  cache: &Path,
  hardware: bool,
  cancel: &AtomicBool,
  progress: &mut impl FnMut(f32),
) -> Result<Vec<String>, String> {
  let mut renderer = None;
  let mut files = Vec::new();
  let mut times = times(&request.range).peekable();
  let duration = (request.range.end - request.range.start) as f32;
  while times.peek().is_some() {
    check(cancel)?;
    let pictures = times
      .by_ref()
      .take(CHUNK)
      .map(|time| plan.picture(time, request.view))
      .collect::<Result<Vec<_>, _>>()?;
    let name = format!("{}.mp4", key(plan, &pictures, request.width, hardware)?);
    let path = cache.join(&name);
    let fraction = |t: u64| 0.1 + 0.85 * (t - request.range.start) as f32 / duration;
    cached(&path, cancel, || {
      if renderer.is_none() {
        renderer = Some(Renderer::new(plan, request.width, hardware)?);
      }
      let renderer = renderer.as_mut().unwrap();
      let output = Pending::new(&path)?;
      let mut process = encoder(&output.path, request.width, hardware)?;
      let mut pipe = process.0.stdin.take().unwrap();
      for p in &pictures {
        let frame = renderer.draw(p, cancel)?;
        pipe.write_all(&frame.bgra).map_err(|_| ENCODE_ERROR)?;
        progress(fraction(p.time_ms));
      }
      drop(pipe);
      process.finish(cancel, ENCODE_ERROR)?;
      output.publish(&path, cancel)
    })?;
    progress(fraction(times.peek().copied().unwrap_or(request.range.end)));
    files.push(name);
  }
  Ok(files)
}

fn encoder(path: &Path, width: u32, hardware: bool) -> Result<Process, String> {
  let mut command = ffmpeg();
  command
    .args([
      "-f",
      "rawvideo",
      "-pix_fmt",
      "bgra",
      "-s:v",
      &format!("{width}x{}", width * 9 / 16),
    ])
    .args(["-r", &FPS.to_string(), "-i", "pipe:0", "-an"])
    .args([
      "-vf",
      "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p",
    ])
    .args([
      "-colorspace",
      "bt709",
      "-color_primaries",
      "bt709",
      "-color_trc",
      "bt709",
    ]);
  if hardware {
    let bitrate = (u64::from(width).pow(2) * 5).max(1_000_000);
    command.args([
      "-c:v",
      "h264_videotoolbox",
      "-b:v",
      &bitrate.to_string(),
      "-allow_sw",
      "1",
    ]);
  } else {
    command.args([
      "-c:v", "libx264", "-preset", "veryfast", "-crf", "17", "-threads", "4",
    ]);
  }
  command
    .args([
      "-g",
      "60",
      "-bf",
      "0",
      "-video_track_timescale",
      "90000",
      "-f",
      "mp4",
    ])
    .arg(path)
    .stdin(Stdio::piped());
  Process::start(&mut command)
}

fn mux(
  chunks: &[String],
  cache: &Path,
  audio: &Path,
  mode: AudioMode,
  output: &Path,
  cancel: &AtomicBool,
) -> Result<(), String> {
  check(cancel)?;
  // Only generated hex names appear in the concat input. A relative file:
  // URL resolves against this child's cache directory even with stdin input.
  let mut command = ffmpeg();
  command.current_dir(cache).args([
    "-protocol_whitelist",
    "file,pipe",
    "-f",
    "concat",
    "-safe",
    "0",
    "-i",
    "pipe:0",
  ]);
  if mode == AudioMode::CopyMusic {
    command.args(["-protocol_whitelist", "file", "-f", "mov"]);
  }
  command
    .arg("-i")
    .arg(audio)
    .args(["-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy"]);
  match mode {
    AudioMode::Mix => command.args(["-c:a", "aac", "-b:a", "192k"]),
    AudioMode::CopyMusic => command.args([
      "-c:a",
      "copy",
      "-map_metadata:s:a:0",
      "-1",
      "-map_chapters",
      "-1",
    ]),
  };
  command
    .args([
      "-movflags",
      "+faststart",
      "-map_metadata",
      "-1",
      "-f",
      "mp4",
    ])
    .arg(output)
    .stdin(Stdio::piped());
  let mut child = Process::start(&mut command)?;
  let mut pipe = child.0.stdin.take().unwrap();
  for name in chunks {
    check(cancel)?;
    writeln!(pipe, "file file:{name}").map_err(|_| MUX_ERROR)?;
  }
  drop(pipe);
  child.finish(cancel, MUX_ERROR)
}
