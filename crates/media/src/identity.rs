//! V1's bounded sampler, isolated from the old project and media layouts.
use anyhow::{Context, Result, ensure};
use review_core::{Media, SourceIdentity};
use review_storage::Member;
pub(crate) use review_storage::Stamp;
use sha2::{Digest, Sha256};
use std::{
  io::{self, Read, Seek, SeekFrom},
  path::Path,
};

const BLOCK: u64 = 128 * 1024;
const WINDOWS: u64 = 16;
const BUDGET: u64 = BLOCK * WINDOWS;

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

pub(crate) fn read(path: &Member, stamp: Stamp, full: bool) -> Result<SourceIdentity> {
  let file = path.open_blocking(stamp)?;
  let mut input = file.cursor();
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
  file.check()?;
  ensure!(path.stat()? == stamp, "file changed during verification");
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
  let (file, stamp) = Member::resolve(path)?;
  read(&file, stamp, full)
}

pub(crate) fn check(
  path: &Member,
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
  pub fn read_identity(&self, locator: &str, full: bool) -> Result<SourceIdentity> {
    let (file, stamp) = self.resolve_stamped(locator)?;
    let result = read(&file, stamp, full)?;
    ensure!(
      (file, stamp) == self.resolve_stamped(locator)?,
      "source moved while checking"
    );
    Ok(result)
  }

  pub fn import(&self, path: &str, full: bool) -> Result<Media> {
    self.prepare_file(path, full)?.finish_while(|| true)
  }

  pub fn prepare_file(&self, path: &str, full: bool) -> Result<crate::PendingMedia> {
    let (file, stamp) = self.resolve_stamped(path)?;
    let media = self.inspect_file(path, &file, stamp)?;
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
    let (file, stamp) = self.resolve_stamped(locator)?;
    let full = full || matches!(media.media, review_core::MediaKind::Lut3d { .. });
    check(&file, stamp, reference, full)?;
    ensure!(
      (file, stamp) == self.resolve_stamped(locator)?,
      "source moved during verification"
    );
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::{fs::File, io::Cursor};

  #[test]
  #[cfg(windows)]
  fn resolve_a_long_unicode_member_and_recheck_its_target_on_every_lookup() -> Result<()> {
    use std::{fs, os::windows::fs::symlink_file};
    let temp = tempfile::tempdir()?;
    let base = temp.path().canonicalize()?;
    let card = base.join("Camera #1");
    let pieces = (0..6)
      .map(|i| format!("take-{i}-{}", "雪".repeat(90)))
      .collect::<Vec<_>>();
    let folder = pieces.iter().fold(card.clone(), |p, part| p.join(part));
    fs::create_dir_all(&folder)?;
    let path = folder.join("plate.png");
    fs::write(&path, b"first")?;
    let member = format!("{}/plate.png", pieces.join("/"));
    let root = crate::MediaRoot::new(&card)?;
    let (selected, first) = root.resolve_stamped(&member)?;
    assert_eq!(selected.local_path(), Some(path.canonicalize()?.as_path()));
    assert!(first == Stamp::path(&path)?);
    fs::rename(&path, folder.join("prior"))?;
    fs::write(&path, b"other")?;
    let (_, second) = root.resolve_stamped(&member)?;
    assert!(second != first && second == Stamp::path(&path)?);
    fs::rename(&path, folder.join("updated"))?;
    let outside = base.join("elsewhere");
    fs::write(&outside, b"other")?;
    symlink_file(&outside, &path)?;
    assert!(root.resolve_stamped(&member).is_err());
    assert!(root.resolve_stamped(&pieces.join("/")).is_err());
    Ok(())
  }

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
    use std::io::Write;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source");
    let other = dir.path().join("other");
    let file = File::create(&path)?;
    file.set_len(BUDGET * 4)?;
    drop(file);
    let (member, stamp) = Member::resolve(&path)?;
    let previous = read(&member, stamp, true)?;
    let overwrite = |byte| -> Result<()> {
      let mut file = File::options().write(true).open(&path)?;
      file.seek(SeekFrom::Start(BLOCK + 4))?;
      file.write_all(&[byte])?;
      file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(2))?;
      Ok(())
    };
    overwrite(1)?;
    let changed = Stamp::path(&path)?;
    assert!(read(&member, stamp, false).is_err());
    check(&member, changed, &previous, false)?;
    assert!(check(&member, changed, &previous, true).is_err());
    overwrite(0)?;
    std::fs::rename(&path, &other)?;
    std::fs::write(&path, b"short")?;
    assert!(check(&member, Stamp::path(&path)?, &previous, false).is_err());
    let (moved, stamp) = Member::resolve(&other)?;
    check(&moved, stamp, &previous, true)?;
    Ok(())
  }
}
