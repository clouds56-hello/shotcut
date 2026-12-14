use rustix::{
  fs::{self, AtFlags, Dir, Mode, OFlags, RenameFlags},
  io::Errno,
};
use serde::{Serialize, de::DeserializeOwned};
use std::{
  fs::{File, TryLockError},
  hash::{BuildHasher, RandomState},
  io::{self, BufReader, Write},
  path::Path,
};

pub(super) fn new_id() -> String {
  // An opaque local identifier. Publication still checks for collisions.
  let seed = RandomState::new();
  format!("{:016x}{:016x}", seed.hash_one(0u8), seed.hash_one(1u8))
}

fn valid_id(id: &str) -> bool {
  id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

// Keep the directory pinned through enumeration, reads and publication.
fn folder(root: &Path, create: bool) -> io::Result<File> {
  let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
  let mut dir = fs::open(root, flags, Mode::empty())?;
  for name in [".clip-review", "notes"] {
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

fn read<T: DeserializeOwned>(dir: &File, name: &str) -> io::Result<T> {
  let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
  let file = File::from(fs::openat(dir, name, flags, Mode::empty())?);
  if !file.metadata()?.is_file() {
    return Err(io::Error::other("Expected a regular note file."));
  }
  Ok(serde_json::from_reader(BufReader::new(file))?)
}

pub(in crate::review) fn load<T: DeserializeOwned>(
  root: &Path,
) -> io::Result<Vec<(String, io::Result<T>)>> {
  let dir = match folder(root, false) {
    Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
    other => other?,
  };
  let mut notes = Vec::new();
  for entry in Dir::read_from(&dir)? {
    let entry = entry?;
    let Ok(name) = entry.file_name().to_str() else {
      continue;
    };
    if let Some(id) = name.strip_suffix(".json").filter(|id| valid_id(id)) {
      notes.push((id.to_owned(), read(&dir, name)));
    }
  }
  notes.sort_unstable_by(|a, b| a.0.cmp(&b.0));
  Ok(notes)
}

pub(super) fn save<T: Serialize + DeserializeOwned + PartialEq>(
  root: &Path,
  id: &str,
  before: Option<&T>,
  after: &T,
) -> io::Result<()> {
  if !valid_id(id) {
    return Err(io::Error::new(
      io::ErrorKind::InvalidInput,
      "Invalid note ID.",
    ));
  }
  let dir = folder(root, before.is_none())?;
  // Serialize competing windows from the comparison through the rename.
  dir.try_lock().map_err(|error| match error {
    TryLockError::WouldBlock => io::Error::new(
      io::ErrorKind::WouldBlock,
      "Another window is saving a note. Refresh and try again.",
    ),
    TryLockError::Error(error) => error,
  })?;
  let name = format!("{id}.json");
  let rename = if let Some(expected) = before {
    if &read::<T>(&dir, &name)? != expected {
      return Err(io::Error::other(
        "The note changed on disk. Refresh before editing.",
      ));
    }
    if expected == after {
      return Ok(());
    }
    RenameFlags::empty()
  } else {
    RenameFlags::NOREPLACE
  };
  let bytes = serde_json::to_vec_pretty(after)?;
  let temp = format!(".{}.tmp", new_id());
  let flags = OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
  let mut file = File::from(fs::openat(&dir, &temp, flags, Mode::RUSR | Mode::WUSR)?);
  let result = file
    .write_all(&bytes)
    .and_then(|()| file.sync_all())
    .and_then(|()| Ok(fs::renameat_with(&dir, &temp, &dir, &name, rename)?));
  if result.is_err() {
    let _ = fs::unlinkat(&dir, &temp, AtFlags::empty());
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

  const FIRST: &str = "00000000000000000000000000000001";
  const SECOND: &str = "00000000000000000000000000000002";
  const THIRD: &str = "00000000000000000000000000000003";

  #[test]
  fn private_notes_reject_duplicate_creates_and_stale_updates() -> io::Result<()> {
    let root = tempdir()?;
    let path = root.path();
    let dir = path.join(".clip-review/notes");
    assert!(load::<Value>(path)?.is_empty());
    assert!(!dir.exists());
    let id = new_id();
    assert!(valid_id(&id));
    assert_ne!(id, new_id());
    let open = json!({"text": "Hold this shot", "resolved": false});
    let resolved = json!({"text": "Hold this shot", "resolved": true});
    assert!(save(path, &id, Some(&open), &resolved).is_err());
    assert!(!dir.exists());
    save(path, &id, None, &open)?;
    assert!(save(path, &id, None, &resolved).is_err());
    save(path, &id, Some(&open), &resolved)?;
    assert!(save(path, &id, Some(&open), &open).is_err());
    assert_eq!(fs::read_dir(&dir)?.count(), 1);
    for item in [&dir, &dir.join(format!("{id}.json"))] {
      assert_eq!(item.metadata()?.permissions().mode() & 0o077, 0);
    }
    let notes = load::<Value>(path)?;
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].0, id);
    assert_eq!(notes[0].1.as_ref().unwrap(), &resolved);
    Ok(())
  }

  #[test]
  fn bad_records_are_isolated_and_listing_is_sorted_by_id() -> io::Result<()> {
    let root = tempdir()?;
    let path = root.path();
    save(path, THIRD, None, &3)?;
    save(path, FIRST, None, &1)?;
    let dir = path.join(".clip-review/notes");
    let broken = dir.join(format!("{SECOND}.json"));
    fs::write(&broken, b"{")?;
    fs::write(dir.join("unrelated.json"), b"0")?;
    fs::write(dir.join(".unfinished.tmp"), b"0")?;
    let notes = load::<i32>(path)?;
    let ids: Vec<_> = notes.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, [FIRST, SECOND, THIRD]);
    assert_eq!(notes[0].1.as_ref().unwrap(), &1);
    assert!(notes[1].1.is_err());
    assert_eq!(notes[2].1.as_ref().unwrap(), &3);
    assert!(save(path, SECOND, None, &2).is_err());
    assert!(save(path, SECOND, Some(&1), &2).is_err());
    assert_eq!(fs::read(broken)?, b"{");
    Ok(())
  }

  #[test]
  fn invalid_names_and_busy_directories_leave_notes_untouched() -> io::Result<()> {
    let root = tempdir()?;
    let path = root.path();
    for id in ["", "../other", "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF", "1234"] {
      let error = save(path, id, None, &1).unwrap_err();
      assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
    assert!(!path.join(".clip-review").exists());
    save(path, FIRST, None, &1)?;
    let dir = folder(path, false)?;
    dir.try_lock().unwrap();
    let error = save(path, FIRST, Some(&1), &2).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    drop(dir);
    save(path, FIRST, Some(&1), &2)?;
    Ok(())
  }

  #[test]
  fn linked_directories_and_records_never_redirect_reads_or_writes() -> io::Result<()> {
    let external = tempdir()?;
    save(external.path(), FIRST, None, &1)?;
    for relative in [".clip-review", ".clip-review/notes"] {
      let root = tempdir()?;
      let link = root.path().join(relative);
      fs::create_dir_all(link.parent().unwrap())?;
      symlink(external.path().join(relative), &link)?;
      assert!(load::<i32>(root.path()).is_err());
      assert!(save(root.path(), FIRST, Some(&1), &2).is_err());
      assert!(save(root.path(), SECOND, None, &2).is_err());
      assert!(link.is_symlink());
    }
    let root = tempdir()?;
    save(root.path(), SECOND, None, &2)?;
    let record = format!(".clip-review/notes/{FIRST}.json");
    let link = root.path().join(&record);
    symlink(external.path().join(&record), &link)?;
    let notes = load::<i32>(root.path())?;
    assert!(notes[0].1.is_err());
    assert_eq!(notes[1].1.as_ref().unwrap(), &2);
    assert!(save(root.path(), FIRST, None, &2).is_err());
    assert!(save(root.path(), FIRST, Some(&1), &2).is_err());
    assert!(link.is_symlink());
    let untouched = load::<i32>(external.path())?;
    assert_eq!(untouched.len(), 1);
    assert_eq!(untouched[0].1.as_ref().unwrap(), &1);
    Ok(())
  }
}
