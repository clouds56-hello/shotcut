//! Content-addressed, portable artwork. No paths supplied by a scene can
//! select arbitrary files. Original videos keep the existing clip resolver.
use super::*;
use crate::library::storage::{file_stamp, fingerprint, folder, hex, valid_digest};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
  cell::RefCell,
  collections::{BTreeSet, HashMap},
  fs,
  io::{Read, Write},
  path::{Path, PathBuf},
};

const MAX_PNG_BYTES: u64 = 64 << 20;
pub(crate) const COPIES: &str = "Artwork";

pub fn directory(root: &Path) -> Result<PathBuf> {
  folder(root, &[".clip-review", "scene"])
}

pub fn path(dir: &Path, digest: &str, ext: &str) -> Result<PathBuf> {
  ensure!(
    valid_digest(digest) && matches!(ext, "png" | "json"),
    "Invalid artwork key."
  );
  Ok(dir.join(format!("{digest}.{ext}")))
}

pub fn put(root: &Path, data: &[u8], ext: &str) -> Result<String> {
  let hash = hex(Sha256::new().chain_update(data));
  store(root, data, ext, &hash)?;
  Ok(hash)
}

fn store(root: &Path, data: &[u8], ext: &str, hash: &str) -> Result<()> {
  let dir = directory(root)?;
  let dest = path(&dir, hash, ext)?;
  if dest.symlink_metadata().is_err() {
    let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
    temp.write_all(data)?;
    // An animation pin may have published the very same image meanwhile.
    if let Err(e) = temp.persist_noclobber(&dest)
      && e.error.kind() != std::io::ErrorKind::AlreadyExists
    {
      return Err(e.into());
    }
  }
  ensure!(
    dest.symlink_metadata()?.is_file() && fingerprint(root, &dest, false)? == hash,
    "Corrupt local artwork."
  );
  Ok(())
}

/// Copy one original frame out of the immutable store. A fresh regular
/// file keeps changes in an external image editor away from saved cuts.
pub(crate) fn export_png(root: &Path, digest: &str, id: &str, index: usize) -> Result<PathBuf> {
  let source = path(&directory(root)?, digest, "png")?;
  let bytes = read_png(&source)?;
  ensure!(
    hex(Sha256::new().chain_update(&bytes)) == digest,
    "Missing or changed PNG artwork."
  );
  let folder = folder(root, &[COPIES])?;
  let stem = id
    .chars()
    .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
    .take(40)
    .collect::<String>();
  let mut copy = tempfile::Builder::new()
    .prefix(&format!(
      "{}-{:04}-",
      if stem.is_empty() { "frame" } else { &stem },
      index + 1
    ))
    .suffix(".png")
    .tempfile_in(folder)?;
  copy.write_all(&bytes)?;
  Ok(copy.into_temp_path().keep()?)
}

fn read_png(file: &Path) -> Result<Vec<u8>> {
  use rustix::fs::{Mode, OFlags, open};
  let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
  let input = fs::File::from(open(file, flags, Mode::empty())?);
  let meta = input.metadata()?;
  ensure!(
    meta.is_file() && meta.len() <= MAX_PNG_BYTES,
    "Expected a regular PNG file."
  );
  let mut bytes = Vec::with_capacity(meta.len() as usize);
  input.take(meta.len() + 1).read_to_end(&mut bytes)?;
  ensure!(
    bytes.len() as u64 == meta.len() && bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
    "Expected PNG artwork."
  );
  Ok(bytes)
}

pub fn import_frames(
  root: &Path,
  paths: &[PathBuf],
  fps: u32,
  mut progress: impl FnMut(usize) -> bool,
) -> Result<Source> {
  ensure!(
    (1..=120).contains(&fps) && (1..=3600).contains(&paths.len()),
    "Choose 1–3600 PNG frames and 1–120 fps."
  );
  let mut files = Vec::with_capacity(paths.len());
  let mut size = None;
  let mut checked = std::collections::HashSet::new();
  for (index, p) in paths.iter().enumerate() {
    ensure!(progress(index), "Import cancelled.");
    let frame = || format!("PNG frame {} of {}", index + 1, paths.len());
    ensure!(p.is_absolute(), "{} needs an absolute path.", frame());
    let bytes = read_png(p).with_context(frame)?;
    let hash = hex(Sha256::new().chain_update(&bytes));
    if checked.insert(hash.clone()) {
      // Validate the exact bytes being stored, row by row. A separate
      // thumbnail read can succeed on a different or truncated file.
      let mut image = png::Decoder::new(std::io::Cursor::new(&bytes))
        .read_info()
        .with_context(frame)?;
      let wh = image.info().size();
      ensure!(
        (1..=8192).contains(&wh.0)
          && (1..=8192).contains(&wh.1)
          && size.replace(wh).is_none_or(|s| s == wh),
        "{} must match the other frames and fit within 8192 by 8192.",
        frame()
      );
      while image.next_row().with_context(frame)?.is_some() {}
      image.finish().with_context(frame)?;
      store(root, &bytes, "png", &hash).with_context(frame)?;
    }
    files.push(hash);
  }
  Ok(Source::Frames { files, fps })
}

type Resources<'a> = BTreeSet<(&'a str, &'static str)>;

// One edit may validate the same stage during preflight, application and
// history capture. Only remember successful checks of immutable data. Never
// retain decoded images, mesh geometry or the viewer's active project.
#[derive(Default)]
struct Verified {
  files: HashMap<String, String>,
  animations: HashMap<String, Animation>,
}

thread_local! {
  static VERIFIED: RefCell<Verified> = RefCell::new(Verified::default());
}

// An extracted scene copy was just compared byte-for-byte with the checked
// document payload. Reuse that result only while the same file is unchanged.
pub(crate) fn remember_verified(hash: &str, stamp: String) {
  VERIFIED.with_borrow_mut(|cache| cache.remember(hash, stamp));
}

impl Verified {
  fn remember(&mut self, hash: &str, stamp: String) {
    if self.files.len() >= 8192 {
      self.files.clear();
    }
    self.files.insert(hash.to_owned(), stamp);
  }

  fn check(&mut self, root: &Path, dir: &Path, hash: &str, ext: &str) -> Result<()> {
    let p = path(dir, hash, ext)?;
    // Always stat the file itself. A link to a once valid payload must fail.
    let stamp = file_stamp(&p.symlink_metadata()?)?;
    if self.files.get(hash) != Some(&stamp) {
      ensure!(
        fingerprint(root, &p, false)? == hash,
        "Missing or changed scene resource."
      );
      self.remember(hash, stamp);
    }
    Ok(())
  }

  fn check_motion(&mut self, stage: &Stage, dir: &Path) -> Result<()> {
    // The same manifest can be placed more than once with distinct controls.
    let mut pending = Vec::new();
    let mut seen = HashMap::new();
    stage.walk(&mut |source| {
      if let Source::Animation { animation } = source
        && self.animations.get(&animation.manifest) != Some(animation)
        && seen.insert(&animation.manifest, animation) != Some(animation)
      {
        pending.push(animation);
      }
    });
    crate::library::storage::check_files(&pending, |a| {
      crate::mesh::Animator::validate(dir, a).map(|_| ())
    })?;
    for animation in pending {
      if self.animations.len() >= 512 {
        self.animations.clear();
      }
      self
        .animations
        .insert(animation.manifest.clone(), animation.clone());
    }
    Ok(())
  }
}

impl Stage {
  pub fn resources(&self) -> Resources<'_> {
    let mut files = BTreeSet::new();
    self.walk(&mut |s| match s {
      Source::Frames { files: frames, .. } => {
        files.extend(frames.iter().map(|v| (v.as_str(), "png")))
      }
      Source::Animation { animation: a } => {
        files.insert((a.manifest.as_str(), "json"));
        files.extend(a.images.iter().map(|v| (v.as_str(), "png")));
      }
      _ => {}
    });
    files
  }

  pub fn check_assets(&self, root: &Path) -> Result<()> {
    self.checked_resources(root).map(|_| ())
  }

  pub(crate) fn checked_resources(&self, root: &Path) -> Result<Resources<'_>> {
    let resources = self.resources();
    if resources.is_empty() {
      return Ok(resources);
    }
    let dir = directory(root)?;
    VERIFIED.with_borrow_mut(|cache| -> Result<()> {
      for &(hash, ext) in &resources {
        cache.check(root, &dir, hash, ext)?;
      }
      cache.check_motion(self, &dir)
    })?;
    Ok(resources)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::os::unix::fs::symlink;

  #[test]
  fn png_sequence_validates_whole_frames_and_preserves_repeats() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let a = root.join("a.png");
    let b = root.join("b.png");
    let bad = root.join("broken.png");
    image::RgbaImage::new(31, 28).save(&a)?;
    image::RgbaImage::from_pixel(31, 28, image::Rgba([8, 12, 36, 9])).save(&b)?;
    let paths = [b.clone(), a.clone(), b.clone()];
    let mut calls = vec![];
    let source = import_frames(root, &paths, 24, |index| {
      calls.push(index);
      true
    })?;
    assert_eq!(calls, [0, 1, 2]);
    let Source::Frames { files, fps } = source else {
      panic!()
    };
    assert_eq!(fps, 24);
    assert_eq!(files[0], files[2]);
    assert_ne!(files[0], files[1]);
    assert_eq!(fs::read_dir(directory(root)?)?.count(), 2);
    assert_eq!(
      fs::read(path(&directory(root)?, &files[0], "png")?)?,
      fs::read(&b)?
    );
    assert!(import_frames(root, &paths, 24, |i| i < 1).is_err());
    let reject = || {
      let error = import_frames(root, &[a.clone(), bad.clone()], 24, |_| true).unwrap_err();
      assert!(error.to_string().contains("frame 2 of 2"), "{error}");
    };
    let bytes = fs::read(&a)?;
    fs::write(&bad, &bytes[..bytes.len() - 18])?;
    reject();
    image::RgbaImage::new(31, 25).save(&bad)?;
    reject();
    fs::remove_file(&bad)?;
    symlink(&a, &bad)?;
    reject();
    assert!(import_frames(root, &paths, 0, |_| true).is_err());
    assert!(import_frames(root, &[], 30, |_| true).is_err());
    Ok(())
  }

  #[test]
  fn png_copies_reject_changed_content_and_linked_files_or_folders() {
    let root = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let other = elsewhere.path().join("original.png");
    image::RgbaImage::new(4, 4).save(&other).unwrap();
    let bytes = fs::read(&other).unwrap();
    let hash = put(root.path(), &bytes, "png").unwrap();
    let cache = path(&directory(root.path()).unwrap(), &hash, "png").unwrap();
    let output = root.path().join(COPIES);
    let save = || export_png(root.path(), &hash, "../../drawing", 0);
    symlink(elsewhere.path(), &output).unwrap();
    assert!(save().is_err());
    assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 1);
    fs::remove_file(&output).unwrap();
    let copy = save().unwrap();
    assert_eq!(copy.parent(), Some(output.as_path()));
    fs::write(&copy, b"new").unwrap();
    assert_eq!(fs::read(&cache).unwrap(), bytes);
    fs::write(&cache, b"broken").unwrap();
    assert!(save().is_err());
    fs::remove_file(&cache).unwrap();
    symlink(&other, &cache).unwrap();
    assert!(save().is_err());
    assert_eq!(fs::read_dir(&output).unwrap().count(), 1);
  }
}
