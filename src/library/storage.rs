//! Files shared by the media pool and portable sequence documents.
use anyhow::{Context as _, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
  fmt::Write as _,
  fs,
  io::{self, Read, Write},
  os::unix::fs::MetadataExt,
  path::{Path, PathBuf},
};

/// Keep a save exclusive from the on-disk comparison through publication.
/// A media helper can temporarily share the open file description between
/// fork and exec. Closing our descriptor alone may then leave the next
/// queued save locked out. Release explicitly, including on early returns.
#[must_use]
pub(crate) struct WriteLock<'a>(&'a fs::File);

impl<'a> WriteLock<'a> {
  pub(crate) fn acquire(file: &'a fs::File, busy: &'static str) -> io::Result<Self> {
    file.try_lock().map_err(|error| match error {
      fs::TryLockError::WouldBlock => io::Error::new(io::ErrorKind::WouldBlock, busy),
      fs::TryLockError::Error(error) => error,
    })?;
    Ok(Self(file))
  }
}

impl Drop for WriteLock<'_> {
  fn drop(&mut self) {
    let _ = self.0.unlock();
  }
}

pub(crate) fn hex(digest: Sha256) -> String {
  let mut id = String::with_capacity(64);
  for byte in digest.finalize() {
    write!(id, "{byte:02x}").unwrap();
  }
  id
}

pub(crate) fn folder(root: &Path, names: &[&str]) -> Result<PathBuf> {
  let mut path = root.to_path_buf();
  for name in names {
    path.push(name);
    match fs::create_dir(&path) {
      Ok(()) => (),
      Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
      Err(e) => return Err(e.into()),
    }
    ensure!(
      path.symlink_metadata()?.is_dir(),
      "Invalid local cache directory"
    );
  }
  Ok(path)
}

pub(crate) fn stamp(path: &Path) -> Result<String> {
  file_stamp(&path.metadata()?)
}

pub(crate) fn file_stamp(m: &fs::Metadata) -> Result<String> {
  ensure!(m.is_file(), "Expected a regular source");
  Ok(format!(
    "{}-{}-{}-{}-{}-{}-{}",
    m.dev(),
    m.ino(),
    m.len(),
    m.mtime(),
    m.mtime_nsec(),
    m.ctime(),
    m.ctime_nsec()
  ))
}

pub(crate) fn valid_digest(key: &str) -> bool {
  key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Verify independent files on a few readers. Keep results and failures in
/// document order, and keep small checks on the caller's thread.
pub(crate) fn check_files<T: Sync, R: Send>(
  files: &[T],
  check: impl Fn(&T) -> Result<R> + Sync,
) -> Result<Vec<R>> {
  use std::thread;
  let run = |batch: &[T]| batch.iter().map(&check).collect::<Result<Vec<_>>>();
  if files.len() < 8 {
    return run(files);
  }
  let readers = thread::available_parallelism()
    .map_or(1, usize::from)
    .min(4);
  let (first, rest) = files.split_at(files.len().div_ceil(readers));
  thread::scope(|scope| {
    let jobs = rest
      .chunks(first.len())
      .map(|batch| {
        let job = thread::Builder::new().spawn_scoped(scope, move || run(batch));
        (batch, job)
      })
      .collect::<Vec<_>>();
    let mut results = run(first)?;
    for (batch, job) in jobs {
      results.extend(match job {
        Ok(handle) => handle
          .join()
          .map_err(|_| anyhow::anyhow!("File check failed"))??,
        Err(_) => run(batch)?,
      });
    }
    Ok(results)
  })
}

pub(crate) fn hash_file(path: &Path) -> Result<String> {
  let mut source = fs::File::open(path)?;
  let mut hash = Sha256::new();
  let mut buffer = vec![0; 1024 * 1024];
  loop {
    let size = source.read(&mut buffer)?;
    if size == 0 {
      break;
    }
    hash.update(&buffer[..size]);
  }
  Ok(hex(hash))
}

pub(crate) fn fingerprint(root: &Path, path: &Path, force: bool) -> Result<String> {
  let id = stamp(path)?;
  let cache = folder(root, &[".clip-review", "sha256"])?;
  let record = cache.join(&id);
  if !force
    && record
      .symlink_metadata()
      .is_ok_and(|m| m.is_file() && m.len() == 64)
    && let Ok(key) = fs::read_to_string(&record)
    && valid_digest(&key)
  {
    return Ok(key);
  }
  let key = hash_file(path)?;
  ensure!(id == stamp(path)?, "Source changed during hashing");
  let mut temp = tempfile::NamedTempFile::new_in(cache)?;
  temp.write_all(key.as_bytes())?;
  temp.persist(record)?;
  Ok(key)
}

pub(crate) fn filename(path: &Path) -> Result<&str> {
  let name = path
    .file_name()
    .and_then(|s| s.to_str())
    .context("Missing resource name")?;
  ensure!(
    !name.contains(['/', '\\', ':', '\0']) && !name.chars().any(char::is_control),
    "Invalid resource name"
  );
  Ok(name)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn file_checks_report_the_first_error_in_document_order() -> Result<()> {
    for len in [0, 1, 7, 8, 15, 32, 101] {
      let files: Vec<_> = (0..len).collect();
      assert_eq!(check_files(&files, |n| Ok(*n))?, files);
      if len >= 8 {
        let first = len / 3;
        let result = check_files(&files, |n| {
          ensure!(*n != first && *n != len - 1, "failed at {n}");
          Ok(())
        });
        assert_eq!(
          result.unwrap_err().to_string(),
          format!("failed at {first}")
        );
      }
    }
    Ok(())
  }

  #[test]
  fn a_shared_descriptor_cannot_keep_a_completed_save_locked() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let dir = fs::File::open(root.path())?;
    let next = fs::File::open(root.path())?;
    let duplicate = {
      let _guard = WriteLock::acquire(&dir, "busy")?;
      let duplicate = dir.try_clone()?;
      let Err(error) = WriteLock::acquire(&next, "busy") else {
        panic!("concurrent writer acquired the lock");
      };
      assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
      assert_eq!(error.to_string(), "busy");
      duplicate
    };
    drop(dir);
    let _guard = WriteLock::acquire(&next, "busy")?;
    drop(duplicate);
    Ok(())
  }
}
