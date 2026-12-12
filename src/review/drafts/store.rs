use rustix::{
  fs::{self, AtFlags, Dir, FileType, Mode, OFlags, RenameFlags},
  io::Errno,
};
use serde::{Serialize, de::DeserializeOwned};
use std::{
  fs::File,
  io::{self, BufReader, Write},
  path::Path,
};

fn filename(version: u64) -> String {
  format!("{version:06}.json")
}

// Keep the directory pinned from enumeration through publication.
fn folder(root: &Path, create: bool) -> io::Result<File> {
  let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
  let mut dir = fs::open(root, flags, Mode::empty())?;
  for name in [".clip-review", "edits"] {
    if create
      && let Err(error) = fs::mkdirat(&dir, name, Mode::RWXU)
      && error != Errno::EXIST
    {
      return Err(error.into());
    }
    dir = fs::openat(&dir, name, flags, Mode::empty())?;
  }
  Ok(dir.into())
}

fn list(dir: &File) -> io::Result<Vec<u64>> {
  let mut result = Vec::new();
  for entry in Dir::read_from(dir)? {
    let entry = entry?;
    let Ok(name) = entry.file_name().to_str() else {
      continue;
    };
    let Some(version) = name
      .strip_suffix(".json")
      .and_then(|n| n.parse::<u64>().ok())
    else {
      continue;
    };
    if version == 0 || name != filename(version) {
      continue;
    }
    let stat = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
      return Err(io::Error::other("Expected a regular edit file."));
    }
    result.push(version);
  }
  result.sort_unstable();
  Ok(result)
}

pub(super) fn versions(root: &Path) -> io::Result<Vec<u64>> {
  match folder(root, false) {
    Ok(dir) => list(&dir),
    Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
    Err(error) => Err(error),
  }
}

pub(super) fn read<T: DeserializeOwned>(root: &Path, version: u64) -> io::Result<T> {
  if version == 0 {
    return Err(io::Error::new(
      io::ErrorKind::InvalidInput,
      "Versions start at one.",
    ));
  }
  let dir = folder(root, false)?;
  let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
  let file = File::from(fs::openat(&dir, filename(version), flags, Mode::empty())?);
  if !file.metadata()?.is_file() {
    return Err(io::Error::other("Expected a regular edit file."));
  }
  Ok(serde_json::from_reader(BufReader::new(file))?)
}

pub(super) fn append<T: Serialize>(root: &Path, edit: &T) -> io::Result<u64> {
  let bytes = serde_json::to_vec_pretty(edit)?;
  let dir = folder(root, true)?;
  dir.try_lock().map_err(|error| match error {
    std::fs::TryLockError::WouldBlock => io::Error::new(
      io::ErrorKind::WouldBlock,
      "Another window is saving an edit. Try again.",
    ),
    std::fs::TryLockError::Error(error) => error,
  })?;
  let version = list(&dir)?
    .last()
    .copied()
    .unwrap_or(0)
    .checked_add(1)
    .ok_or_else(|| io::Error::other("No more edit versions are available."))?;
  publish(&dir, version, &bytes)?;
  Ok(version)
}

fn publish(dir: &File, version: u64, bytes: &[u8]) -> io::Result<()> {
  let flags = OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
  let mode = Mode::RUSR | Mode::WUSR;
  // Leave unfinished files from an interrupted save untouched.
  let mut attempt = 0u64;
  let (temp, mut file) = loop {
    let temp = format!(".{version:06}.{attempt}.tmp");
    match fs::openat(dir, &temp, flags, mode) {
      Err(Errno::EXIST) => attempt += 1,
      other => break (temp, File::from(other?)),
    }
  };
  let result = file
    .write_all(bytes)
    .and_then(|()| file.sync_all())
    .and_then(|()| {
      Ok(fs::renameat_with(
        dir,
        &temp,
        dir,
        filename(version),
        RenameFlags::NOREPLACE,
      )?)
    });
  if result.is_err() {
    let _ = fs::unlinkat(dir, &temp, AtFlags::empty());
  }
  result
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::{Value, json};
  use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
  };
  use tempfile::tempdir;

  #[test]
  fn versions_round_trip_in_numeric_order_and_never_fill_gaps() -> io::Result<()> {
    let root = tempdir()?;
    let path = root.path();
    let edits = path.join(".clip-review/edits");
    assert!(versions(path)?.is_empty());
    assert!(read::<Value>(path, 1).is_err());
    assert!(!edits.exists());
    let edit = json!({"clips": ["second", "first"]});
    assert_eq!(append(path, &edit)?, 1);
    let first = edits.join("000001.json");
    assert_eq!(first.metadata()?.permissions().mode() & 0o077, 0);
    fs::write(edits.join("999999.json"), b"{")?;
    fs::write(edits.join("42.json"), b"unrelated")?;
    assert!(read::<Value>(path, 999999).is_err());
    assert_eq!(append(path, &2)?, 1_000_000);
    assert_eq!(versions(path)?, [1, 999999, 1_000_000]);
    assert_eq!(read::<Value>(path, 1)?, edit);
    assert_eq!(read::<u64>(path, 1_000_000)?, 2);
    assert_eq!(fs::read(edits.join("999999.json"))?, b"{");
    Ok(())
  }

  #[test]
  fn retries_after_a_busy_folder_or_interrupted_write_preserve_existing_files() -> io::Result<()> {
    let root = tempdir()?;
    let path = root.path();
    let dir = folder(path, true)?;
    let stale = path.join(".clip-review/edits/.000001.0.tmp");
    fs::write(&stale, b"unfinished")?;
    dir.try_lock().unwrap();
    assert_eq!(
      append(path, &1).unwrap_err().kind(),
      io::ErrorKind::WouldBlock
    );
    drop(dir);
    assert_eq!(append(path, &2)?, 1);
    assert!(publish(&folder(path, false)?, 1, b"3").is_err());
    assert_eq!(read::<u64>(path, 1)?, 2);
    assert_eq!(fs::read(stale)?, b"unfinished");
    assert_eq!(append(path, &4)?, 2);
    Ok(())
  }

  #[test]
  fn linked_directories_and_records_cannot_redirect_reads_or_writes() -> io::Result<()> {
    let other = tempdir()?;
    append(other.path(), &1)?;
    for relative in [
      ".clip-review",
      ".clip-review/edits",
      ".clip-review/edits/000001.json",
    ] {
      let root = tempdir()?;
      let link = root.path().join(relative);
      fs::create_dir_all(link.parent().unwrap())?;
      symlink(other.path().join(relative), &link)?;
      assert!(versions(root.path()).is_err());
      assert!(read::<u64>(root.path(), 1).is_err());
      assert!(append(root.path(), &2).is_err());
      assert!(link.is_symlink());
    }
    assert_eq!(versions(other.path())?, [1]);
    assert_eq!(read::<u64>(other.path(), 1)?, 1);
    Ok(())
  }
}
