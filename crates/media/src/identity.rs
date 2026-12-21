//! V1's bounded sampler, isolated from the old project and media layouts.
use anyhow::{Context, Result, ensure};
use review_core::{Media, SourceIdentity};
use sha2::{Digest, Sha256};
use std::{
  fs::{File, Metadata},
  io::{self, Read, Seek, SeekFrom},
  os::unix::fs::MetadataExt,
  path::Path,
};

const BLOCK: u64 = 128 * 1024;
const WINDOWS: u64 = 16;
const BUDGET: u64 = BLOCK * WINDOWS;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
  device: u64,
  inode: u64,
  len: u64,
  modified: (i64, i64),
  changed: (i64, i64),
}

impl From<Metadata> for Stamp {
  fn from(m: Metadata) -> Self {
    Self {
      device: m.dev(),
      inode: m.ino(),
      len: m.len(),
      modified: (m.mtime(), m.mtime_nsec()),
      changed: (m.ctime(), m.ctime_nsec()),
    }
  }
}

fn sample(source: &mut (impl Read + Seek), bytes: u64) -> io::Result<String> {
  let mut digest = Sha256::new();
  digest.update(b"clip-review/source/v1");
  digest.update(bytes.to_le_bytes());
  let mut buffer = vec![0; BLOCK as usize];
  for n in 0..bytes.div_ceil(BLOCK).min(WINDOWS) {
    let offset = if bytes <= BUDGET {
      n * BLOCK
    } else {
      (u128::from(bytes - BLOCK) * u128::from(n) / u128::from(WINDOWS - 1)) as u64
    };
    let chunk = &mut buffer[..(bytes - offset).min(BLOCK) as usize];
    source.seek(SeekFrom::Start(offset))?;
    source.read_exact(chunk)?;
    digest.update(offset.to_le_bytes());
    digest.update(chunk);
  }
  Ok(hex::encode(digest.finalize()))
}

pub(crate) fn from_bytes(data: &[u8]) -> Result<SourceIdentity> {
  let bytes = data.len() as u64;
  Ok(SourceIdentity {
    bytes,
    sample_sha256: sample(&mut io::Cursor::new(data), bytes)?,
    sha256: Some(hex::encode(Sha256::digest(data))),
  })
}

fn read(path: &Path, stamp: Stamp, full: bool) -> Result<SourceIdentity> {
  let mut input = File::open(path)?;
  ensure!(
    Stamp::from(input.metadata()?) == stamp,
    "file changed before sampling"
  );
  let sample_sha256 = sample(&mut input, stamp.len)?;
  let sha256 = if full {
    input.rewind()?;
    let mut digest = Sha256::new();
    let mut block = vec![0; BLOCK as usize];
    let mut left = stamp.len;
    while left > 0 {
      let chunk = &mut block[..left.min(BLOCK) as usize];
      input.read_exact(chunk)?;
      digest.update(&*chunk);
      left -= chunk.len() as u64;
    }
    Some(hex::encode(digest.finalize()))
  } else {
    None
  };
  ensure!(
    Stamp::from(input.metadata()?) == stamp && Stamp::from(path.metadata()?) == stamp,
    "file changed during verification"
  );
  Ok(SourceIdentity {
    bytes: stamp.len,
    sample_sha256,
    sha256,
  })
}

/// Identify an explicitly selected movie. The input path remains local.
pub fn file_identity(path: &Path, full: bool) -> Result<SourceIdentity> {
  let metadata = path.symlink_metadata()?;
  ensure!(metadata.is_file(), "select an ordinary movie file");
  read(path, Stamp::from(metadata), full)
}

pub(crate) fn check(
  path: &Path,
  stamp: Stamp,
  reference: &SourceIdentity,
  full: bool,
) -> Result<()> {
  ensure!(
    !full || reference.sha256.is_some(),
    "no stored full digest for this source"
  );
  ensure!(stamp.len == reference.bytes, "source byte count changed");
  let actual = read(path, stamp, full)?;
  ensure!(
    actual.sample_sha256 == reference.sample_sha256,
    "source sample differs"
  );
  ensure!(
    !full || actual.sha256 == reference.sha256,
    "source full digest differs"
  );
  Ok(())
}

impl crate::MediaRoot {
  pub(crate) fn read_identity(&self, locator: &str, full: bool) -> Result<SourceIdentity> {
    let file = self.resolve(locator)?;
    let result = read(&file, Stamp::from(file.metadata()?), full)?;
    ensure!(
      file == self.resolve(locator)?,
      "source moved while checking"
    );
    Ok(result)
  }

  pub fn import(&self, path: &str, full: bool) -> Result<Media> {
    self.prepare_file(path, full)?.finish_while(|| true)
  }

  pub fn prepare_file(&self, path: &str, full: bool) -> Result<crate::PendingMedia> {
    let file = self.resolve(path)?;
    let stamp = Stamp::from(file.metadata()?);
    let media = self.inspect(path)?;
    let identity = read(
      &file,
      stamp,
      full || matches!(media, review_core::MediaKind::Lut3d { .. }),
    )?;
    let source = Media {
      folder: self.folder_id().cloned(),
      path: path.to_owned(),
      media,
      identity: Some(identity),
    };
    Ok(crate::PendingMedia::new(self, source, vec![(file, stamp)]))
  }

  pub fn verify(&self, media: &Media, locator: &str, full: bool) -> Result<()> {
    if let review_core::MediaKind::Frames(frames) = &media.media {
      return self.verify_frames(frames, locator, full, || true);
    }
    let reference = media
      .identity
      .as_ref()
      .context("no stored identity for this source")?;
    let file = self.resolve(locator)?;
    let full = full || matches!(media.media, review_core::MediaKind::Lut3d { .. });
    check(&file, Stamp::from(file.metadata()?), reference, full)?;
    ensure!(
      file == self.resolve(locator)?,
      "source moved during verification"
    );
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::io::Cursor;
  struct Counter {
    data: Cursor<Vec<u8>>,
    bytes: u64,
  }
  impl Read for Counter {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
      let n = self.data.read(b)?;
      self.bytes += n as u64;
      Ok(n)
    }
  }
  impl Seek for Counter {
    fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
      self.data.seek(p)
    }
  }
  #[test]
  fn sample_budget_and_coverage() -> Result<()> {
    for n in [
      1,
      BLOCK - 1,
      BLOCK,
      BLOCK + 1,
      BUDGET - 1,
      BUDGET,
      BUDGET + 1,
      4 * BUDGET,
    ] {
      let mut source = Counter {
        data: Cursor::new(vec![0; n as usize]),
        bytes: 0,
      };
      let before = sample(&mut source, n)?;
      assert_eq!(source.bytes, n.min(BUDGET));
      for index in [0, n - 1] {
        source.data.get_mut()[index as usize] = 1;
        assert_ne!(sample(&mut source, n)?, before);
        source.data.get_mut()[index as usize] = 0;
      }
    }
    Ok(())
  }
  #[test]
  fn relocation_and_unsampled_changes_are_distinct() -> Result<()> {
    use std::os::unix::fs::FileExt;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source");
    let other = dir.path().join("other");
    let file = File::create(&path)?;
    file.set_len(BUDGET * 4)?;
    let stamp = Stamp::from(path.metadata()?);
    let previous = read(&path, stamp, true)?;
    file.write_all_at(&[1], BLOCK + 4)?;
    let changed = Stamp::from(path.metadata()?);
    assert!(read(&path, stamp, false).is_err());
    check(&path, changed, &previous, false)?;
    assert!(check(&path, changed, &previous, true).is_err());
    file.write_all_at(&[0], BLOCK + 4)?;
    std::fs::rename(&path, &other)?;
    std::fs::write(&path, b"short")?;
    assert!(check(&path, Stamp::from(path.metadata()?), &previous, false).is_err());
    check(&other, Stamp::from(other.metadata()?), &previous, true)?;
    Ok(())
  }
}
