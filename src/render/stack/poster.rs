//! Retain the midpoint of a video input across sessions. Never write
//! arbitrary scrub positions, detail strips or rendered composites here.
use super::*;
use crate::library::storage;
use sha2::{Digest, Sha256};
use std::{
  fs,
  io::{Read, Write},
};

const WIDTH: u32 = LayerInput::POSTER_WIDTH;
const HEIGHT: u32 = WIDTH * 9 / 16;
const BYTES: usize = (WIDTH * HEIGHT * 4) as usize;

struct Poster {
  path: PathBuf,
}

impl LayerInput {
  pub(crate) const POSTER_WIDTH: u32 = 128;

  fn poster(&self, at: u64) -> Option<Poster> {
    let p = &self.stage.tracks[0].placements[0];
    if at != p.start_ms + (p.end_ms - p.start_ms) / 2 {
      return None;
    }
    let binding = self.bindings.entries.get(&p.id)?;
    let Media::Video(path, offset) = &binding.media else {
      return None;
    };
    let ms = p.time.source_ms(p.local(at)?, binding.duration);
    let ms = clock::recording_ms(*offset, *offset + binding.duration, ms).floor() as u64;
    let mut key = cache::Key::new("layer-poster-1");
    key.media(path).ok()?;
    key.add(&(ms, WIDTH)).ok()?;
    let root = self.bindings.dir.parent()?.parent()?;
    let folder = storage::folder(root, &[".clip-review", "cache", "layer-posters"]).ok()?;
    Some(Poster {
      path: folder.join(key.finish()),
    })
  }

  pub(crate) fn cached_poster(&self, at: u64) -> Option<LayerFrame> {
    self.poster(at)?.read()
  }

  pub(crate) fn strip_frames(
    &self,
    times: &[u64],
    width: u32,
  ) -> Result<Vec<Option<LayerFrame>>, String> {
    let ([at], WIDTH) = (times, width) else {
      return self.frames(times, width);
    };
    let Some(slot) = self.poster(*at) else {
      return self.frames(times, width);
    };
    if let Some(frame) = slot.read() {
      return Ok(vec![Some(frame)]);
    }
    let frames = self.frames(times, width)?;
    if let [Some(frame)] = frames.as_slice()
      && self
        .poster(*at)
        .is_some_and(|current| current.path == slot.path)
    {
      let _ = slot.write(frame);
    }
    Ok(frames)
  }
}

impl Poster {
  fn read(&self) -> Option<LayerFrame> {
    let info = self.path.symlink_metadata().ok()?;
    if !info.is_file() || info.len() != (8 + BYTES + 32) as u64 {
      return None;
    }
    let mut file = fs::File::open(&self.path).ok()?;
    let mut data = vec![0; BYTES + 8];
    let mut hash = [0; 32];
    file.read_exact(&mut data).ok()?;
    file.read_exact(&mut hash).ok()?;
    if Sha256::digest(&data)[..] != hash {
      return None;
    }
    let size = &data[BYTES..];
    let w = u32::from_le_bytes(size[..4].try_into().ok()?);
    let h = u32::from_le_bytes(size[4..].try_into().ok()?);
    if w == 0 || h == 0 {
      return None;
    }
    data.truncate(BYTES);
    Some(LayerFrame {
      picture: Frame {
        width: WIDTH,
        height: HEIGHT,
        bgra: data,
      },
      source_size: Some((w, h)),
    })
  }

  fn write(&self, frame: &LayerFrame) -> std::io::Result<()> {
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
      .write(&LayerFrame {
        picture,
        source_size: Some((512, 64)),
      })
      .unwrap();
    let p = &mut layer.stage.tracks[0].placements[0];
    p.start_ms += 3000;
    p.end_ms += 3000;
    let frame = layer.cached_poster(3500).unwrap();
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
