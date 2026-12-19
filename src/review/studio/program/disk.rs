//! A disposable, bounded cache for expensive composited posters. Two slots
//! per bucket allow the last two edits to coexist. Missing, stale, short or
//! damaged entries fall back to the same renderer as a cold start.
use super::WIDTH;
use crate::render::Frame;
use sha2::{Digest, Sha256};
use std::{
  fs,
  io::{Read, Write},
  path::{Path, PathBuf},
};

const HEIGHT: u32 = WIDTH * 9 / 16;
const BYTES: usize = (WIDTH * HEIGHT * 4) as usize;
const HEADER: usize = 64 + 32;
const SIZE: u64 = (HEADER + BYTES) as u64;

fn slots(root: &Path, key: &str) -> Option<[PathBuf; 2]> {
  if key.len() != 64
    || !key.bytes().all(|c| c.is_ascii_hexdigit())
    || !root.symlink_metadata().ok()?.is_dir()
  {
    return None;
  }
  // 256 pairs of 320x180 BGRA images take at most 113 MiB.
  let bucket = &key[..2];
  Some(["a", "b"].map(|suffix| root.join(format!("v1-{bucket}-{suffix}.poster"))))
}

fn checksum(key: &str, bytes: &[u8]) -> [u8; 32] {
  let mut h = Sha256::new();
  h.update(key.as_bytes());
  h.update(bytes);
  h.finalize().into()
}

fn read(path: &Path, key: &str) -> Option<Frame> {
  let m = path.symlink_metadata().ok()?;
  if !m.is_file() || m.len() != SIZE {
    return None;
  }
  let mut file = fs::File::open(path).ok()?;
  let mut header = [0u8; HEADER];
  file.read_exact(&mut header).ok()?;
  if &header[..64] != key.as_bytes() {
    return None;
  }
  let mut bgra = vec![0; BYTES];
  file.read_exact(&mut bgra).ok()?;
  if header[64..] != checksum(key, &bgra) {
    return None;
  }
  Some(Frame {
    width: WIDTH,
    height: HEIGHT,
    bgra,
  })
}

pub(super) fn load(root: &Path, key: &str) -> Option<Frame> {
  slots(root, key)?
    .into_iter()
    .find_map(|path| read(&path, key))
}

pub(super) fn store(root: &Path, key: &str, frame: &Frame) -> Option<()> {
  if frame.width != WIDTH || frame.height != HEIGHT || frame.bgra.len() != BYTES {
    return None;
  }
  let paths = slots(root, key)?;
  let mut oldest = None;
  for path in &paths {
    let modified = match path.symlink_metadata() {
      Ok(m) if m.is_file() => Some(m.modified().ok()?),
      Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
      _ => continue,
    };
    if oldest.as_ref().is_none_or(|(last, _)| modified < *last) {
      oldest = Some((modified, path));
    }
  }
  let mut tmp = tempfile::NamedTempFile::new_in(root).ok()?;
  tmp.write_all(key.as_bytes()).ok()?;
  tmp.write_all(&checksum(key, &frame.bgra)).ok()?;
  tmp.write_all(&frame.bgra).ok()?;
  tmp.persist(oldest?.1).ok()?;
  Some(())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn poster_slots_check_the_full_input_key_and_all_pixels() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let key = "a".repeat(64);
    let alt = format!("aa{}", "b".repeat(62));
    let picture = |v| Frame {
      width: WIDTH,
      height: HEIGHT,
      bgra: vec![v; BYTES],
    };
    store(root, &key, &picture(4)).unwrap();
    assert!(load(root, &alt).is_none());
    store(root, &alt, &picture(7)).unwrap();
    assert_eq!(load(root, &key).unwrap().bgra, picture(4).bgra);
    assert_eq!(load(root, &alt).unwrap().bgra, picture(7).bgra);
    let first = slots(root, &key).unwrap()[0].clone();
    let mut record = fs::read(&first).unwrap();
    record[HEADER + 2] ^= 1;
    fs::write(&first, &record).unwrap();
    assert!(load(root, &key).is_none());
    fs::write(&first, [0]).unwrap();
    assert!(load(root, &key).is_none());
    assert!(load(root, "..").is_none());
  }
}
