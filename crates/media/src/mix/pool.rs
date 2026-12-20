//! Open the recording on its first audible block. Windows are aligned to
//! the original recording, so a different read order or a second trim of
//! the same file never changes a decoder's boundary samples.
use super::*;
use review_core::Media;
use std::collections::{BTreeMap, VecDeque};

const OPEN_SOURCES: usize = 4;
const WINDOW: u64 = SAMPLE_RATE as u64;
const WARMUP: u64 = WINDOW / 4;
const WINDOWS: usize = 24;

struct Block {
  media: Id,
  start: u64,
  samples: Vec<[f32; 2]>,
}

pub(super) struct Pool {
  root: MediaRoot,
  media: BTreeMap<Id, Media>,
  open: VecDeque<(Id, Video)>,
  blocks: VecDeque<Block>,
}

impl Pool {
  pub fn new(root: &MediaRoot) -> Self {
    Self {
      root: root.clone(),
      media: BTreeMap::new(),
      open: VecDeque::new(),
      blocks: VecDeque::new(),
    }
  }

  pub fn register(&mut self, id: &Id, media: &Media) {
    self
      .media
      .entry(id.clone())
      .or_insert_with(|| media.clone());
  }

  fn decoder(&mut self, id: &Id) -> Result<&mut Video> {
    let entry = if let Some(index) = self.open.iter().position(|(key, _)| key == id) {
      self.open.remove(index).unwrap()
    } else {
      let media = &self.media[id];
      let root = self.root.select(media.folder.as_ref());
      if media.identity.is_some() {
        root.verify(media, &media.path, false)?;
      }
      let path = root.resolve(&media.path)?;
      if self.open.len() >= OPEN_SOURCES {
        self.open.pop_back();
      }
      (id.clone(), Video::open(&path)?)
    };
    self.open.push_front(entry);
    Ok(&mut self.open.front_mut().unwrap().1)
  }

  fn block(&mut self, media: &Id, start: u64) -> Result<&[[f32; 2]]> {
    let block = if let Some(index) = self
      .blocks
      .iter()
      .position(|b| b.start == start && &b.media == media)
    {
      self.blocks.remove(index).unwrap()
    } else {
      let from = start.saturating_sub(WARMUP);
      let skip = start - from;
      let mut samples = self.decoder(media)?.audio(from, (WINDOW + skip) as u32)?;
      if skip > 0 {
        samples.copy_within(skip as usize.., 0);
        samples.truncate(WINDOW as usize);
      }
      self.blocks.truncate(WINDOWS - 1);
      Block {
        media: media.clone(),
        start,
        samples,
      }
    };
    self.blocks.push_front(block);
    Ok(&self.blocks.front().unwrap().samples)
  }

  pub fn fill(&mut self, id: &Id, mut source: u64, mut out: &mut [[f32; 2]]) -> Result<()> {
    while !out.is_empty() {
      let start = source / WINDOW * WINDOW;
      let data = &self.block(id, start)?[(source - start) as usize..];
      let n = out.len().min(data.len());
      out[..n].copy_from_slice(&data[..n]);
      out = &mut out[n..];
      source += n as u64;
    }
    Ok(())
  }

  #[cfg(test)]
  pub fn resident(&self) -> (usize, usize) {
    (self.open.len(), self.blocks.len())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::MediaKind;
  use std::process::Command;

  #[test]
  fn lazy_reads_are_bounded_and_repeated_uses_share_decoded_samples() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = MediaRoot::new(tmp.path())?;
    let mut pool = Pool::new(&root);
    let source = tmp.path().join("sound.wav");
    let status = Command::new("ffmpeg")
      .args([
        "-v",
        "error",
        "-nostdin",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=488:duration=3:sample_rate=48000",
      ])
      .arg(&source)
      .status()?;
    ensure!(status.success(), "generate track");
    let mut ids = vec![];
    for i in 0..40 {
      let key: Id = format!("file-{i}").parse().unwrap();
      let name = format!("sound-{i}.wav");
      std::fs::copy(&source, tmp.path().join(&name))?;
      let media = root.import(&name, false)?;
      for _ in 0..100 {
        pool.register(&key, &media);
      }
      ids.push(key);
    }
    let missing: Id = "mist".parse().unwrap();
    pool.register(
      &missing,
      &Media {
        path: "unavailable.wav".into(),
        media: MediaKind::Audio {
          duration: Time::seconds(1),
        },
        folder: None,
        identity: None,
      },
    );
    assert_eq!(pool.media.len(), 41);
    assert_eq!(pool.resident(), (0, 0));
    let mut a = [[0.; 2]; 211];
    let mut b = a;
    for (i, id) in ids.iter().enumerate() {
      pool.fill(id, WINDOW - 96, &mut a)?;
      pool.fill(id, WINDOW - 96, &mut b)?;
      assert_eq!(a, b);
      assert!(a.iter().flatten().any(|s| s.abs() > 0.001));
      assert_eq!(
        pool.resident(),
        ((i + 1).min(OPEN_SOURCES), (2 * (i + 1)).min(WINDOWS))
      );
    }
    let last = pool.open.front().unwrap().0.clone();
    pool.fill(&ids[ids.len() - 6], WINDOW - 96, &mut a)?;
    assert_eq!(pool.open.front().unwrap().0, last);
    assert!(pool.fill(&missing, 0, &mut b).is_err());
    Ok(())
  }
}
