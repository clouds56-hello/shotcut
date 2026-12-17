//! A local viewing copy for alpha movies the native player cannot open.
//! Its grid is for inspection only. Timeline playback and rendering always
//! decode the original file.
use super::{cache, process};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;

fn name(path: &Path) -> Result<String, String> {
  let mut key = cache::Key::new("alpha-preview-1");
  key.media(path)?;
  Ok(format!("{}.mp4", key.finish()))
}

#[derive(serde::Deserialize)]
struct Streams {
  streams: Vec<Video>,
  format: Option<Format>,
}

#[derive(serde::Deserialize)]
struct Format {
  duration: Option<String>,
}

#[derive(serde::Deserialize)]
struct Video {
  width: u32,
  height: u32,
  pix_fmt: String,
  start_time: Option<String>,
  duration: Option<String>,
}

fn alpha_video(path: &Path) -> Option<Video> {
  let probe = Command::new("ffprobe")
    .env_remove("FFREPORT")
    .args([
      "-v",
      "quiet",
      "-select_streams",
      "v:0",
      "-show_entries",
      "stream=width,height,pix_fmt,start_time,duration:format=duration",
      "-of",
      "json",
      "-protocol_whitelist",
      "file",
      "-i",
    ])
    .arg(path)
    .stdin(Stdio::null())
    .output()
    .ok()?;
  if !probe.status.success() {
    return None;
  }
  let mut data = serde_json::from_slice::<Streams>(&probe.stdout).ok()?;
  let mut stream = data.streams.pop()?;
  if stream.duration.is_none() {
    stream.duration = data.format.and_then(|f| f.duration);
  }
  let alpha = ["rgba", "argb", "abgr", "bgra", "yuva", "gbrap", "ya"]
    .iter()
    .any(|format| stream.pix_fmt.starts_with(format));
  (alpha
    && [stream.width, stream.height]
      .into_iter()
      .all(|d| (2..=4096).contains(&d) && d.is_multiple_of(2)))
  .then_some(stream)
}

/// Give still readers a source interval without creating the movie.
pub(crate) fn details(source: &Path) -> Option<(std::ops::Range<u64>, [u32; 2])> {
  let v = alpha_video(&process::local(source).ok()?)?;
  let start = v.start_time.as_deref().unwrap_or("0").parse::<f64>().ok()?;
  let duration = v.duration?.parse::<f64>().ok()?;
  if !start.is_finite() || !duration.is_finite() {
    return None;
  }
  let range = (1000. * start).ceil() as u64..(1000. * (start + duration)).floor() as u64;
  (!range.is_empty()).then_some((range, [v.width, v.height]))
}

pub(crate) fn movie(root: &Path, source: &Path) -> Option<PathBuf> {
  let path = process::local(source).ok()?;
  let id = name(&path).ok()?;
  let dir = process::directory(&root.join(".clip-review")).ok()?;
  let target = process::directory(&dir.join("cache")).ok()?.join(&id);
  let stop = AtomicBool::new(false);
  cache::cached(&target, &stop, || {
    let video = alpha_video(&path).ok_or("Unsupported preview format.")?;
    let pending = process::Pending::new(&target)?;
    video.encode(&path, &pending.path, &stop)?;
    if name(&path)? != id {
      return Err("The source changed while preparing its preview.".into());
    }
    pending.publish(&target, &stop)
  })
  .ok()?;
  Some(target)
}

impl Video {
  fn encode(&self, input: &Path, output: &Path, stop: &AtomicBool) -> Result<(), String> {
    // Generate the grid at cell resolution using the movie's own PTS for
    // both branches. A generated color stream would impose its frame rate.
    let grid = format!(
      "split[fg][base];[base]scale=ceil(iw/32):ceil(ih/32):flags=neighbor,\
      format=gray,geq=lum='40+14*mod(X+Y,2)',scale={}:{}:flags=neighbor,\
      format=yuv420p[grid];[grid][fg]overlay=alpha=straight",
      self.width, self.height
    );
    let mut cmd = process::ffmpeg();
    cmd
      .args(["-threads", "2", "-filter_threads", "1", "-noautorotate"])
      .args(["-protocol_whitelist", "file", "-i"])
      .arg(input)
      .args([
        "-map", "0:v:0", "-map", "0:a:0?", "-sn", "-dn", "-vf", &grid,
      ])
      .args(["-fps_mode", "passthrough", "-enc_time_base:v", "1:90000"])
      .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-threads:v", "2"])
      .args([
        "-preset",
        "ultrafast",
        "-crf",
        "14",
        "-c:a",
        "aac",
        "-f",
        "mp4",
      ])
      .arg(output);
    process::Process::start(&mut cmd)?.finish(stop, "Cannot prepare alpha preview.")
  }
}
