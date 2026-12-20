//! Bounded stores for review-only data. Two candidate buckets per key keep
//! adjacent jobs from evicting each other. A miss or a failed write never
//! prevents the caller from producing a fresh result.
use crate::library::storage::valid_digest;
use rustix::fs::{Mode, OFlags, open};
use sha2::{Digest, Sha256};
use std::{
  fs,
  io::{Read, Write},
  ops::RangeInclusive,
  path::{Path, PathBuf},
};

const HEADER: usize = 64 + 32;

pub(super) struct Store {
  pub suffix: &'static str,
  pub digits: usize,
  pub size: RangeInclusive<usize>,
}

fn checksum(key: &str, bytes: &[u8]) -> [u8; 32] {
  let mut h = Sha256::new();
  h.update(key.as_bytes());
  h.update(bytes);
  h.finalize().into()
}

fn open_record(path: &Path) -> Option<(fs::File, fs::Metadata)> {
  let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
  let file = fs::File::from(open(path, flags, Mode::empty()).ok()?);
  let metadata = file.metadata().ok()?;
  metadata.is_file().then_some((file, metadata))
}

impl Store {
  fn slots(&self, root: &Path, key: &str) -> Option<[PathBuf; 4]> {
    if !valid_digest(key) || !root.symlink_metadata().ok()?.is_dir() {
      return None;
    }
    let (bucket, rest) = key.split_at_checked(self.digits)?;
    let alternate = rest.get(..self.digits)?;
    let slot = |prefix, suffix| root.join(format!("v1-{prefix}-{suffix}.{}", self.suffix));
    Some([
      slot(bucket, "a"),
      slot(bucket, "b"),
      slot(alternate, "a"),
      slot(alternate, "b"),
    ])
  }

  fn read(&self, path: &Path, key: &str) -> Option<Vec<u8>> {
    let (mut file, metadata) = open_record(path)?;
    let size = usize::try_from(metadata.len()).ok()?.checked_sub(HEADER)?;
    if !self.size.contains(&size) {
      return None;
    }
    let mut header = [0u8; HEADER];
    file.read_exact(&mut header).ok()?;
    if &header[..64] != key.as_bytes() {
      return None;
    }
    let mut bytes = vec![0; size];
    file.read_exact(&mut bytes).ok()?;
    (header[64..] == checksum(key, &bytes)).then_some(bytes)
  }

  pub fn load(&self, root: &Path, key: &str) -> Option<Vec<u8>> {
    self
      .slots(root, key)?
      .into_iter()
      .find_map(|path| self.read(&path, key))
  }

  pub fn store(&self, root: &Path, key: &str, bytes: &[u8]) -> Option<()> {
    if !self.size.contains(&bytes.len()) {
      return None;
    }
    let paths = self.slots(root, key)?;
    let mut tmp = tempfile::NamedTempFile::new_in(root).ok()?;
    tmp.write_all(key.as_bytes()).ok()?;
    tmp.write_all(&checksum(key, bytes)).ok()?;
    tmp.write_all(bytes).ok()?;
    let mut available = Vec::new();
    let mut oldest = None;
    // Prefer overwriting the same key, even if a lower slot is free.
    // A duplicate in a later slot could hide a refreshed record.
    for path in &paths {
      let modified = match path.symlink_metadata() {
        Ok(m) if m.is_file() => m.modified().ok()?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
          available.push(path);
          continue;
        }
        _ => continue,
      };
      let mut id = [0; 64];
      if open_record(path)
        .is_some_and(|(mut file, _)| file.read_exact(&mut id).is_ok() && id == key.as_bytes())
      {
        tmp.persist(path).ok()?;
        return Some(());
      }
      if oldest.as_ref().is_none_or(|(last, _)| modified < *last) {
        oldest = Some((modified, path));
      }
    }
    for path in available {
      match tmp.persist_noclobber(path) {
        Ok(_) => return Some(()),
        Err(e) => tmp = e.file,
      }
    }
    tmp.persist(oldest?.1).ok()?;
    Some(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const STORE: Store = Store {
    suffix: "test",
    digits: 3,
    size: 2..=32,
  };

  #[test]
  fn replacement_keeps_only_the_latest_record_for_the_same_key() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let key = "ababcd".to_owned() + &"8".repeat(58);
    STORE.store(root, &key, b"first").unwrap();
    STORE.store(root, &key, b"longer result").unwrap();
    assert_eq!(STORE.load(root, &key).unwrap(), b"longer result");
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    let slots = STORE.slots(root, &key).unwrap();
    fs::rename(&slots[0], &slots[3]).unwrap();
    STORE.store(root, &key, b"ok").unwrap();
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    assert_eq!(STORE.load(root, &key).unwrap(), b"ok");
    let mut record = fs::read(&slots[3]).unwrap();
    record[HEADER] ^= 1;
    fs::write(&slots[3], record).unwrap();
    assert!(STORE.load(root, &key).is_none());
    STORE.store(root, &key, b"again").unwrap();
    assert_eq!(STORE.load(root, &key).unwrap(), b"again");
  }

  #[test]
  fn slots_bound_storage_and_ignore_oversized_or_indirect_files() {
    use std::os::unix::fs::symlink;
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let key = |n| format!("001e33{n:058x}");
    for n in 0..16 {
      STORE.store(root, &key(n), &[n; 12]).unwrap();
      assert_eq!(STORE.load(root, &key(n)).unwrap(), [n; 12]);
    }
    assert_eq!(fs::read_dir(root).unwrap().count(), 4);
    let paths = STORE.slots(root, &key(16)).unwrap();
    for f in &paths {
      fs::write(f, [0; HEADER + 33]).unwrap();
    }
    assert!(STORE.load(root, &key(15)).is_none());
    assert!(STORE.store(root, &key(16), &[0; 33]).is_none());
    assert!(STORE.store(root, &key(16), &[]).is_none());
    let link = root.join("alias");
    symlink(root, &link).unwrap();
    assert!(STORE.store(&link, &key(16), &[0; 16]).is_none());
    let target = root.join("keep");
    fs::write(&target, b"unchanged").unwrap();
    for f in &paths {
      fs::remove_file(f).unwrap();
      symlink(&target, f).unwrap();
    }
    assert!(STORE.store(root, &key(16), b"ignored").is_none());
    assert_eq!(fs::read(target).unwrap(), b"unchanged");
  }
}
