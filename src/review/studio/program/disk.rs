//! Fixed-size Program posters retain the original on-disk format.
use super::WIDTH;
use crate::{render::Frame, review::preview_cache::Store};
use std::path::Path;

const HEIGHT: u32 = WIDTH * 9 / 16;
const BYTES: usize = (WIDTH * HEIGHT * 4) as usize;
// 256 pairs of 320x180 BGRA images take at most 113 MiB.
const POSTERS: Store = Store {
  suffix: "poster",
  digits: 2,
  size: BYTES..=BYTES,
};

pub(super) fn load(root: &Path, key: &str) -> Option<Frame> {
  Some(Frame {
    width: WIDTH,
    height: HEIGHT,
    bgra: POSTERS.load(root, key)?,
  })
}

pub(super) fn store(root: &Path, key: &str, frame: &Frame) -> Option<()> {
  if frame.width != WIDTH || frame.height != HEIGHT {
    return None;
  }
  POSTERS.store(root, key, &frame.bgra)
}

#[cfg(test)]
mod tests {
  use super::*;
  use sha2::{Digest, Sha256};
  use std::fs;

  #[test]
  fn loads_existing_v1_posters_and_rejects_wrong_frame_sizes() {
    let d = tempfile::tempdir().unwrap();
    let key = "cb".repeat(32);
    let pixels = vec![23; BYTES];
    let digest = Sha256::new()
      .chain_update(key.as_bytes())
      .chain_update(&pixels)
      .finalize();
    let record = [key.as_bytes(), digest.as_slice(), &pixels].concat();
    fs::write(d.path().join("v1-cb-b.poster"), record).unwrap();
    let mut frame = load(d.path(), &key).unwrap();
    assert_eq!(frame.bgra, pixels);
    frame.bgra.pop();
    assert!(store(d.path(), &key, &frame).is_none());
    frame.bgra.push(0);
    std::mem::swap(&mut frame.width, &mut frame.height);
    assert!(store(d.path(), &key, &frame).is_none());
    assert_eq!(load(d.path(), &key).unwrap().bgra, pixels);
  }

  #[test]
  fn concurrent_posters_can_overflow_a_shared_bucket_without_evicting_each_other() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let key = |i: u8| format!("f0{i:02x}{}", "a".repeat(60));
    let count = 12;
    let ready = std::sync::Barrier::new(count as usize);
    std::thread::scope(|scope| {
      for i in 0..count {
        let ready = &ready;
        scope.spawn(move || {
          let frame = Frame {
            width: WIDTH,
            height: HEIGHT,
            bgra: vec![i; BYTES],
          };
          ready.wait();
          store(root, &key(i), &frame).unwrap();
        });
      }
    });
    for i in 0..count {
      assert_eq!(load(root, &key(i)).unwrap().bgra, vec![i; BYTES]);
    }
    assert_eq!(fs::read_dir(root).unwrap().count(), count as usize);
  }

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
    let first = root.join("v1-aa-a.poster");
    let mut record = fs::read(&first).unwrap();
    let middle = record.len() / 2;
    record[middle] ^= 1;
    fs::write(&first, &record).unwrap();
    assert!(load(root, &key).is_none());
    fs::write(&first, [0]).unwrap();
    assert!(load(root, &key).is_none());
    assert!(load(root, "..").is_none());
  }
}
