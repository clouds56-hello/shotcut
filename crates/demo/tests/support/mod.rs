use anyhow::{Result, ensure};
use review_core::{Id, Project};
use review_media::{Engine, Video};
use std::{path::Path, process::Command};

pub fn verify_movie(
  dir: &Path,
  engine: &mut Engine,
  project: &Project,
  frames: &[u64],
) -> Result<()> {
  verify_samples(dir, engine, project, frames, |_, _| Ok(()))
}

pub fn verify_samples(
  dir: &Path,
  engine: &mut Engine,
  project: &Project,
  frames: &[u64],
  mut inspect: impl FnMut(u64, &[u8]) -> Result<()>,
) -> Result<()> {
  let film: Id = "film".parse().unwrap();
  let size = project.sequence(&film)?.size;
  let step = project.sequence(&film)?.frame_duration;
  let movie = dir.join("first-light.mp4");
  let mut stream = Video::open(&movie)?;
  let sound = stream.audio(48_000 * 4, 2048)?;
  assert!(sound.iter().flatten().any(|s| s.abs() > 0.01));
  // FFmpeg decodes the finished movie in presentation order independently
  // of the editor's source reader. Include every join and both caption ends.

  let select = frames
    .iter()
    .map(|n| format!("eq(n\\,{n})"))
    .collect::<Vec<_>>()
    .join("+");
  let data = Command::new("ffmpeg")
    .args(["-v", "error", "-nostdin", "-i"])
    .arg(&movie)
    .args([
      "-vf",
      &format!("select={select}"),
      "-fps_mode",
      "passthrough",
      "-f",
      "rawvideo",
      "-pix_fmt",
      "rgb24",
      "-",
    ])
    .output()?;
  ensure!(
    data.status.success(),
    "{}",
    String::from_utf8_lossy(&data.stderr)
  );
  let bytes = size.width as usize * size.height as usize * 3;
  assert_eq!(data.stdout.len(), bytes * frames.len());
  for (n, decoded) in frames.iter().copied().zip(data.stdout.chunks_exact(bytes)) {
    inspect(n, decoded)?;
    let target = engine.pixels(project, &film, step.times(n)?)?;
    let mut diff = 0usize;
    let mut count = 0usize;
    for (expect, actual) in target
      .rgba
      .as_chunks::<4>()
      .0
      .iter()
      .zip(decoded.as_chunks::<3>().0)
      .step_by(11)
    {
      if expect[3] != 255 {
        continue;
      }
      for c in 0..3 {
        diff += usize::from(expect[c].abs_diff(actual[c]));
        count += 1;
      }
    }
    let error = diff as f64 / count as f64;
    ensure!(
      count > 100_000 && error < 5.0,
      "decoded frame {n} differs by {error:.3} levels"
    );
  }
  Ok(())
}
