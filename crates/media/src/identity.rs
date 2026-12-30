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

fn windows(bytes: u64) -> impl Iterator<Item = (u64, usize)> {
  (0..bytes.div_ceil(BLOCK).min(WINDOWS)).map(move |n| {
    let offset = if bytes <= BUDGET {
      n * BLOCK
    } else {
      (u128::from(bytes - BLOCK) * u128::from(n) / u128::from(WINDOWS - 1)) as u64
    };
    (offset, (bytes - offset).min(BLOCK) as usize)
  })
}

fn header(bytes: u64) -> Sha256 {
  let mut digest = Sha256::new();
  digest.update(b"clip-review/source/v1");
  digest.update(bytes.to_le_bytes());
  digest
}

fn sample(source: &mut (impl Read + Seek), bytes: u64) -> io::Result<String> {
  let mut digest = header(bytes);
  let mut buffer = vec![0; BLOCK as usize];
  for (offset, len) in windows(bytes) {
    let chunk = &mut buffer[..len];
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
  read_while(path, stamp, full, || true)
}

fn read_while(
  path: &Member,
  stamp: Stamp,
  full: bool,
  mut current: impl FnMut() -> bool,
) -> Result<SourceIdentity> {
  // Interrupting the visitor drops any pending service ranges without
  // queuing another batch or returning a partial identity.
  let mut active = || {
    if current() {
      Ok(())
    } else {
      Err(io::Error::new(
        io::ErrorKind::Interrupted,
        "Media verification cancelled",
      ))
    }
  };
  active()?;
  let file = path.open_blocking(stamp)?;
  let mut sampled = header(stamp.len);
  let sha256 = if full {
    // Hash both identities during the same pass. Sampling windows may
    // straddle a read boundary, and each offset enters the digest once.
    const CHUNK: u64 = review_storage::MAX_READ as u64;
    let mut digest = Sha256::new();
    let ranges = (0..stamp.len.div_ceil(CHUNK)).map(|index| {
      let offset = index * CHUNK;
      (offset, CHUNK.min(stamp.len - offset) as usize)
    });
    let sample = windows(stamp.len).collect::<Vec<_>>();
    file.visit_ranges_blocking(ranges, |offset, data| {
      active()?;
      digest.update(data);
      let end = offset + data.len() as u64;
      for &(start, len) in &sample {
        let stop = start + len as u64;
        if start < end && stop > offset {
          if start >= offset {
            sampled.update(start.to_le_bytes());
          }
          sampled.update(
            &data[start.saturating_sub(offset) as usize..(stop.min(end) - offset) as usize],
          );
        }
      }
      Ok(())
    })?;
    Some(hex::encode(digest.finalize()))
  } else {
    file.visit_ranges_blocking(windows(stamp.len), |offset, data| {
      active()?;
      sampled.update(offset.to_le_bytes());
      sampled.update(data);
      Ok(())
    })?;
    None
  };
  active()?;
  let sample_sha256 = hex::encode(sampled.finalize());
  file.check_blocking()?;
  ensure!(
    path.stat_blocking()? == stamp,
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
  let (file, stamp) = Member::resolve(path)?;
  read(&file, stamp, full)
}

pub(crate) fn check(
  path: &Member,
  stamp: Stamp,
  reference: &SourceIdentity,
  full: bool,
) -> Result<()> {
  check_while(path, stamp, reference, full, || true)
}

pub(crate) fn check_while(
  path: &Member,
  stamp: Stamp,
  reference: &SourceIdentity,
  full: bool,
  current: impl Fn() -> bool,
) -> Result<()> {
  ensure!(
    !full || reference.sha256.is_some(),
    "no stored full digest for this source"
  );
  ensure!(stamp.len == reference.bytes, "source byte count changed");
  let actual = read_while(path, stamp, full, current)?;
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
    self.read_identity_while(locator, full, || true)
  }

  pub(crate) fn read_identity_while(
    &self,
    locator: &str,
    full: bool,
    current: impl Fn() -> bool,
  ) -> Result<SourceIdentity> {
    let (file, stamp) = self.resolve_stamped(locator)?;
    let result = read_while(&file, stamp, full, current)?;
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
    self.prepare_file_while(path, full, || true)
  }

  pub fn prepare_file_while(
    &self,
    path: &str,
    full: bool,
    mut current: impl FnMut() -> bool,
  ) -> Result<crate::PendingMedia> {
    ensure!(current(), "Import cancelled");
    let (file, stamp) = self.resolve_stamped(path)?;
    let media = self.inspect_file(path, &file, stamp)?;
    let identity = read_while(
      &file,
      stamp,
      full || matches!(media, review_core::MediaKind::Lut3d { .. }),
      current,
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
    self.verify_while(media, locator, full, || true)
  }

  pub fn verify_while(
    &self,
    media: &Media,
    locator: &str,
    full: bool,
    current: impl Fn() -> bool,
  ) -> Result<()> {
    ensure!(current(), "Media verification cancelled");
    if let review_core::MediaKind::Frames(frames) = &media.media {
      return self.verify_frames(frames, locator, full, current);
    }
    let reference = media
      .identity
      .as_ref()
      .context("no stored identity for this source")?;
    let (file, stamp) = self.resolve_stamped(locator)?;
    let full = full || matches!(media.media, review_core::MediaKind::Lut3d { .. });
    check_while(&file, stamp, reference, full, current)?;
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
  fn one_pass_full_verification_matches_independent_byte_and_seek_samples() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("take");
    for length in [
      0,
      1,
      BLOCK,
      BUDGET - 5,
      BUDGET,
      BUDGET + 1,
      5 * 1024 * 1024 + 707,
      4 * BUDGET + 13,
    ] {
      let data = (0..length).map(|n| (n % 241) as u8).collect::<Vec<_>>();
      std::fs::write(&path, &data)?;
      let expected = from_bytes(&data)?;
      assert_eq!(file_identity(&path, true)?, expected);
      assert_eq!(
        file_identity(&path, false)?.sample_sha256,
        expected.sample_sha256
      );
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
