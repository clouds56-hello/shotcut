//! One representative frame for a whole placement. A timed filmstrip,
//! marked position or single frame request must always sample its own time.
use super::*;
use crate::library::storage;
use sha2::{Digest, Sha256};
use std::{
  fs,
  io::{Read, Write},
  ops::Range,
};

const WIDTH: u32 = LayerInput::POSTER_WIDTH;
const HEIGHT: u32 = WIDTH * 9 / 16;
const BYTES: usize = (WIDTH * HEIGHT * 4) as usize;
const HEADER: usize = 16;

struct Poster {
  path: PathBuf,
  range: Range<u64>,
}

struct Sample {
  at: u64,
  frame: LayerFrame,
}

// Sum squared alpha to favor legible shapes over a very faint wash.
// Do this before adding a checkerboard or removing the fit margins.
fn visibility(frame: &LayerFrame) -> u64 {
  frame
    .picture
    .bgra
    .as_chunks::<4>()
    .0
    .iter()
    .map(|p| u64::from(p[3]).pow(2))
    .sum()
}

fn probes(range: Range<u64>) -> Vec<u64> {
  if range.is_empty() {
    return Vec::new();
  }
  let length = range.end - range.start;
  let middle = range.start + length / 2;
  if length <= 9 {
    return range.filter(|&t| t != middle).collect();
  }
  // A handful of samples can share one decoder on short effects.
  // Keep long clips bounded even when every probe needs a fresh seek.
  let steps: &[u64] = if length > 6000 {
    &[0, 10, 30, 40]
  } else {
    &[0, 5, 10, 16, 24, 30, 35, 40]
  };
  steps
    .iter()
    .map(|&n| range.start + ((u128::from(length) * u128::from(n) / 40) as u64).min(length - 1))
    .collect()
}

impl LayerInput {
  pub(crate) const POSTER_WIDTH: u32 = 128;

  fn poster(&self, at: u64) -> Option<Poster> {
    let p = &self.stage.tracks[0].placements[0];
    let length = p.end_ms - p.start_ms;
    if at != p.start_ms + length / 2 {
      return None;
    }
    let binding = self.bindings.entries.get(&p.id)?;
    let Media::Video(path, offset) = &binding.media else {
      return None;
    };
    // Equal midpoint timestamps need not have the same alternatives.
    // Key the entire source interval and clock, independent of placement.
    let mut key = cache::Key::new("layer-poster-2");
    key.media(path).ok()?;
    key
      .add(&(offset, binding.duration, &p.time, length, WIDTH))
      .ok()?;
    let root = self.bindings.dir.parent()?.parent()?;
    let folder = storage::folder(root, &[".clip-review", "cache", "layer-posters"]).ok()?;
    Some(Poster {
      path: folder.join(key.finish()),
      range: p.start_ms..p.end_ms,
    })
  }

  pub(crate) fn cached_poster(&self, at: u64) -> Option<(u64, LayerFrame)> {
    let sample = self.poster(at)?.read()?;
    Some((sample.at, sample.frame))
  }

  pub(crate) fn midpoint(&self) -> u64 {
    let p = &self.stage.tracks[0].placements[0];
    p.start_ms + (p.end_ms - p.start_ms) / 2
  }

  fn exact_frame(&self, at: u64, width: u32) -> Option<LayerFrame> {
    self.frames(&[at], width).ok()?.pop()?
  }

  fn choose(&self, at: u64, range: Range<u64>) -> Option<Sample> {
    let mut best = Sample {
      at,
      frame: self.exact_frame(at, WIDTH)?,
    };
    let center = visibility(&best.frame);
    // About fourteen opaque pixels at poster resolution. Keep a normal
    // midpoint, including small handwriting, without probing its neighbors.
    if center >= 14 * 255 * 255 {
      return Some(best);
    }
    let times = probes(range);
    let mut score = center.saturating_mul(2);
    if !times.is_empty()
      && let Ok(frames) = self.frames(&times, WIDTH)
    {
      for (time, frame) in times.into_iter().zip(frames) {
        let Some(frame) = frame else { continue };
        let visible = visibility(&frame);
        if visible > score {
          score = visible;
          best = Sample { at: time, frame };
        }
      }
    }
    Some(best)
  }

  pub(crate) fn moving(&self) -> bool {
    let p = &self.stage.tracks[0].placements[0];
    match &p.source {
      Source::Clip { .. } => self
        .bindings
        .entries
        .get(&p.id)
        .is_some_and(|b| matches!(b.media, Media::Video(..))),
      Source::Frames { files, .. } => files.len() > 1,
      Source::Sequence { .. } | Source::Animation { .. } => true,
      _ => false,
    }
  }

  // Use the small sample to choose the time at every display resolution.
  // Never probe beyond the sequence end when the placement is truncated.
  pub(crate) fn representative(&self, at: u64, width: u32) -> Option<(u64, LayerFrame)> {
    let p = &self.stage.tracks[0].placements[0];
    if !self.moving() || at != self.midpoint() {
      return Some((at, self.exact_frame(at, width)?));
    }
    let slot = self.poster(at);
    let chosen = if let Some(hit) = slot.as_ref().and_then(Poster::read) {
      hit
    } else {
      let selected = self.choose(at, p.start_ms..p.end_ms)?;
      if let Some(slot) = slot
        && self
          .poster(at)
          .is_some_and(|current| current.path == slot.path)
      {
        let _ = slot.write(&selected);
      }
      selected
    };
    let frame = if width == WIDTH {
      chosen.frame
    } else {
      self.exact_frame(chosen.at, width)?
    };
    Some((chosen.at, frame))
  }
}

impl Poster {
  fn read(&self) -> Option<Sample> {
    let info = self.path.symlink_metadata().ok()?;
    if !info.is_file() || info.len() != (HEADER + BYTES + 32) as u64 {
      return None;
    }
    let mut file = fs::File::open(&self.path).ok()?;
    let mut data = vec![0; BYTES + HEADER];
    let mut hash = [0; 32];
    file.read_exact(&mut data).ok()?;
    file.read_exact(&mut hash).ok()?;
    if Sha256::digest(&data)[..] != hash {
      return None;
    }
    let size = &data[BYTES..];
    let w = u32::from_le_bytes(size[..4].try_into().ok()?);
    let h = u32::from_le_bytes(size[4..8].try_into().ok()?);
    let offset = u64::from_le_bytes(size[8..].try_into().ok()?);
    let at = self.range.start.checked_add(offset)?;
    if !self.range.contains(&at) || w == 0 || h == 0 {
      return None;
    }
    data.truncate(BYTES);
    Some(Sample {
      at,
      frame: LayerFrame {
        picture: Frame {
          width: WIDTH,
          height: HEIGHT,
          bgra: data,
        },
        source_size: Some((w, h)),
      },
    })
  }

  fn write(&self, sample: &Sample) -> std::io::Result<()> {
    if !self.range.contains(&sample.at) {
      return Ok(());
    }
    let frame = &sample.frame;
    let offset = sample.at - self.range.start;
    let Some((w, h)) = frame.source_size else {
      return Ok(());
    };
    if frame.picture.width != WIDTH
      || frame.picture.height != HEIGHT
      || frame.picture.bgra.len() != BYTES
    {
      return Ok(());
    }
    let mut file = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
    let mut hash = Sha256::new();
    for part in [
      frame.picture.bgra.as_slice(),
      &w.to_le_bytes(),
      &h.to_le_bytes(),
      &offset.to_le_bytes(),
    ] {
      file.write_all(part)?;
      hash.update(part);
    }
    file.write_all(&hash.finalize())?;
    file.persist(&self.path)?;
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn movie(path: &Path) -> LayerInput {
    let stage = serde_json::from_value(serde_json::json!({
      "tracks":[{"id":"upper","placements":[{"id":"segment","start_ms":0,
        "end_ms":1000,"source":{"kind":"clip","clip_id":"take"}}]}]
    }))
    .unwrap();
    let input = Binding {
      duration: 1400,
      media: Media::Video(path.into(), 150),
    };
    LayerInput {
      stage,
      bindings: Bindings {
        entries: BTreeMap::from([("segment".into(), input)]),
        dir: path.parent().unwrap().join(".clip-review/scene"),
      },
    }
  }

  #[test]
  fn probes_keep_to_distinct_instants_inside_the_placement() {
    for length in [0, 1, 2, 3, 8, 9, 10, 23, 6000, 6001, u64::MAX] {
      let range = (u64::MAX - length)..u64::MAX;
      let times = probes(range.clone());
      assert!(times.windows(2).all(|p| p[0] < p[1]));
      assert!(times.iter().all(|t| range.contains(t)));
      assert!(!times.contains(&(range.start + length / 2)));
      assert_eq!(
        times.len(),
        match length {
          0..=9 => length.saturating_sub(1) as usize,
          10..=6000 => 8,
          _ => 4,
        }
      );
    }
  }

  #[test]
  #[ignore = "requires Metal and FFmpeg"]
  fn a_flash_can_represent_a_placement_without_changing_timed_frames() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flash.mov");
    let mut encoder = crate::render::process::ffmpeg()
      .args([
        "-f",
        "rawvideo",
        "-pixel_format",
        "rgba",
        "-video_size",
        "128x72",
        "-framerate",
        "10",
        "-i",
        "pipe:0",
        "-c:v",
        "qtrle",
        "-pix_fmt",
        "argb",
      ])
      .arg(&path)
      .stdin(std::process::Stdio::piped())
      .spawn()
      .unwrap();
    let mut stdin = encoder.stdin.take().unwrap();
    for i in 0..16 {
      let pixel = match i {
        0 | 13 => [255, 0, 0, 255],
        7 => [0, 255, 0, 255],
        _ => [0; 4],
      };
      stdin.write_all(&pixel.repeat(BYTES / 4)).unwrap();
    }
    drop(stdin);
    assert!(encoder.wait().unwrap().success());
    let mut layer = movie(&path);
    assert_eq!(visibility(&layer.exact_frame(500, WIDTH).unwrap()), 0);
    for width in [WIDTH, 256, 640] {
      let (at, frame) = layer.representative(500, width).unwrap();
      assert_eq!(at, 600);
      assert_eq!(frame.picture.width, width);
      assert!(frame.picture.bgra[1] > 240);
      assert_eq!(layer.poster(500).unwrap().read().unwrap().at, at);
    }
    assert_eq!(visibility(&layer.exact_frame(500, WIDTH).unwrap()), 0);
    layer.stage.tracks[0].placements[0].time.rate = 0.5;
    let (at, empty) = layer.representative(500, WIDTH).unwrap();
    assert_eq!(at, 500);
    assert_eq!(visibility(&empty), 0);
    let p = &mut layer.stage.tracks[0].placements[0];
    p.time.rate = 1.;
    p.end_ms = 500;
    let (at, empty) = layer.representative(250, WIDTH).unwrap();
    assert_eq!(at, 250);
    assert_eq!(visibility(&empty), 0);
  }

  #[test]
  fn posters_follow_recording_time_and_file_replacements() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("take.mov");
    fs::write(&path, "a").unwrap();
    let mut layer = movie(&path);
    assert!(layer.poster(499).is_none());
    let file = layer.poster(500).unwrap();
    let picture = Frame {
      width: WIDTH,
      height: HEIGHT,
      bgra: vec![33; BYTES],
    };
    file
      .write(&Sample {
        at: 600,
        frame: LayerFrame {
          picture,
          source_size: Some((512, 64)),
        },
      })
      .unwrap();
    let p = &mut layer.stage.tracks[0].placements[0];
    p.start_ms += 3000;
    p.end_ms += 3000;
    assert_eq!(layer.poster(3500).unwrap().read().unwrap().at, 3600);
    let (at, frame) = layer.cached_poster(3500).unwrap();
    assert_eq!(at, 3600);
    assert_eq!(frame.source_size, Some((512, 64)));
    assert_eq!(frame.picture.bgra, vec![33; BYTES]);
    layer.stage.tracks[0].placements[0].time.rate = 0.5;
    assert!(layer.cached_poster(3500).is_none());
    fs::write(&path, "new recording").unwrap();
    assert!(movie(&path).cached_poster(500).is_none());

    let mut data = fs::read(&file.path).unwrap();
    data[BYTES] ^= 1;
    fs::write(&file.path, data).unwrap();
    assert!(file.read().is_none());
    fs::write(&file.path, "short").unwrap();
    assert!(file.read().is_none());
  }
}
