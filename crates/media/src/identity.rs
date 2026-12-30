//! V1's bounded sampler, isolated from the old project and media layouts.
use anyhow::{Context, Result, ensure};
use review_core::{Media, SourceIdentity};
use sha2::{Digest, Sha256};
use std::{
  fs::File,
  io::{self, Read, Seek, SeekFrom},
  path::{Path, PathBuf},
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

impl Stamp {
  /// Check the object reached by the member name on every frame. For a
  /// network recording avoid opening it separately to resolve the name,
  /// identify a regular file and check whether the reader is still valid.
  pub(crate) fn resolve(path: &Path) -> io::Result<(PathBuf, Self)> {
    #[cfg(unix)]
    {
      let file = path.canonicalize()?;
      let m = file.metadata()?;
      if !m.is_file() {
        return Err(io::Error::other("expected a regular media file"));
      }
      Ok((file, Self::metadata(m)))
    }
    #[cfg(windows)]
    {
      use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
      use windows_sys::Win32::Storage::FileSystem::*;
      let file = Self::open_attributes(path)?;
      let raw = file.as_raw_handle();
      // SAFETY: The handle remains open through the type and name queries.
      if unsafe { GetFileType(raw) } != FILE_TYPE_DISK {
        return Err(io::Error::other("expected a disk file"));
      }
      let mut buffer = [0u16; 512];
      let name = |out: &mut [u16]| {
        // SAFETY: The capacity is in UTF-16 units. A larger result is
        // the required length including the terminator, never a prefix.
        let n = unsafe {
          GetFinalPathNameByHandleW(raw, out.as_mut_ptr(), out.len() as u32, VOLUME_NAME_DOS)
        };
        if n == 0 {
          return Err(io::Error::last_os_error());
        }
        Ok(n as usize)
      };
      let mut len = name(&mut buffer)?;
      let mut long;
      let path = if len >= buffer.len() {
        long = vec![0; len];
        len = name(&mut long)?;
        if len >= long.len() {
          return Err(io::Error::other("media path changed during lookup"));
        }
        &long[..len]
      } else {
        &buffer[..len]
      };
      let path = std::ffi::OsString::from_wide(path);
      Ok((path.into(), Self::file(&file)?))
    }
  }

  #[cfg(windows)]
  fn open_attributes(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES;
    File::options().access_mode(FILE_READ_ATTRIBUTES).open(path)
  }

  #[cfg(unix)]
  fn metadata(m: std::fs::Metadata) -> Self {
    use std::os::unix::fs::MetadataExt;
    Self {
      device: m.dev(),
      inode: m.ino(),
      len: m.len(),
      modified: (m.mtime(), m.mtime_nsec()),
      changed: (m.ctime(), m.ctime_nsec()),
    }
  }

  pub(crate) fn path(path: &Path) -> io::Result<Self> {
    #[cfg(unix)]
    return Ok(Self::metadata(path.metadata()?));
    #[cfg(windows)]
    return Self::file(&Self::open_attributes(path)?);
  }

  pub(crate) fn file(file: &File) -> io::Result<Self> {
    #[cfg(unix)]
    return Ok(Self::metadata(file.metadata()?));
    #[cfg(windows)]
    {
      use std::os::windows::io::AsRawHandle;
      use windows_sys::Win32::Storage::FileSystem::*;
      let mut info = BY_HANDLE_FILE_INFORMATION::default();
      // SAFETY: The file stays open through this synchronous query. A
      // copied replacement can have identical times and byte length.
      if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
      }
      if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        return Err(io::Error::other("expected a regular media file"));
      }
      let pair = |hi: u32, lo: u32| (u64::from(hi) << 32) | u64::from(lo);
      let time = |t: windows_sys::Win32::Foundation::FILETIME| {
        (pair(t.dwHighDateTime, t.dwLowDateTime) as i64, 0)
      };
      Ok(Self {
        device: info.dwVolumeSerialNumber.into(),
        inode: pair(info.nFileIndexHigh, info.nFileIndexLow),
        len: pair(info.nFileSizeHigh, info.nFileSizeLow),
        modified: time(info.ftLastWriteTime),
        changed: time(info.ftCreationTime),
      })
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
    Stamp::file(&input)? == stamp,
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
    Stamp::file(&input)? == stamp && Stamp::path(path)? == stamp,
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
  read(path, Stamp::path(path)?, full)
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
    let (file, stamp) = self.resolve_stamped(locator)?;
    let result = read(&file, stamp, full)?;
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
    let (file, stamp) = self.resolve_stamped(path)?;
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
    let (file, stamp) = self.resolve_stamped(locator)?;
    let full = full || matches!(media.media, review_core::MediaKind::Lut3d { .. });
    check(&file, stamp, reference, full)?;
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
    assert_eq!(selected, path.canonicalize()?);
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
    let stamp = Stamp::path(&path)?;
    let previous = read(&path, stamp, true)?;
    let overwrite = |byte| -> Result<()> {
      let mut file = File::options().write(true).open(&path)?;
      file.seek(SeekFrom::Start(BLOCK + 4))?;
      file.write_all(&[byte])?;
      file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(2))?;
      Ok(())
    };
    overwrite(1)?;
    let changed = Stamp::path(&path)?;
    assert!(read(&path, stamp, false).is_err());
    check(&path, changed, &previous, false)?;
    assert!(check(&path, changed, &previous, true).is_err());
    overwrite(0)?;
    std::fs::rename(&path, &other)?;
    std::fs::write(&path, b"short")?;
    assert!(check(&path, Stamp::path(&path)?, &previous, false).is_err());
    check(&other, Stamp::path(&other)?, &previous, true)?;
    Ok(())
  }
}
