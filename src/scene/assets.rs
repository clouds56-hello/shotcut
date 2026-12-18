//! Content-addressed, portable artwork. No paths supplied by a scene can
//! select arbitrary files. Original videos keep the existing clip resolver.
use super::*;
use crate::library::storage::{fingerprint, folder, hex, valid_digest};
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::{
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
  let dir = directory(root)?;
  let dest = path(&dir, &hash, ext)?;
  if dest.symlink_metadata().is_err() {
    let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
    temp.write_all(data)?;
    temp.persist_noclobber(&dest)?;
  }
  ensure!(
    dest.symlink_metadata()?.is_file() && fingerprint(root, &dest, false)? == hash,
    "Corrupt local artwork."
  );
  Ok(hash)
}

/// Copy one original frame out of the immutable store. A fresh regular
/// file keeps changes in an external image editor away from saved cuts.
pub(crate) fn export_png(root: &Path, digest: &str, id: &str, index: usize) -> Result<PathBuf> {
  use rustix::fs::{Mode, OFlags, open};
  let source = path(&directory(root)?, digest, "png")?;
  let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
  let file = fs::File::from(open(&source, flags, Mode::empty())?);
  let meta = file.metadata()?;
  ensure!(
    meta.is_file() && meta.len() <= MAX_PNG_BYTES,
    "Expected a regular PNG file."
  );
  let mut bytes = Vec::with_capacity(meta.len() as usize);
  file.take(meta.len() + 1).read_to_end(&mut bytes)?;
  ensure!(
    bytes.len() as u64 == meta.len()
      && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
      && hex(Sha256::new().chain_update(&bytes)) == digest,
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

pub fn import_frames(root: &Path, paths: &[PathBuf], fps: u32) -> Result<Source> {
  ensure!(
    (1..=120).contains(&fps) && (1..=3600).contains(&paths.len()),
    "Choose 1–3600 PNG frames and 1–120 fps."
  );
  let mut files = vec![];
  let mut size = None;
  for p in paths {
    ensure!(
      p.is_absolute() && p.symlink_metadata()?.is_file() && p.metadata()?.len() <= MAX_PNG_BYTES,
      "Choose regular PNG files by absolute path."
    );
    let bytes = fs::read(p)?;
    ensure!(
      bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
      "Expected PNG artwork."
    );
    let wh = image::ImageReader::with_format(std::io::Cursor::new(&bytes), image::ImageFormat::Png)
      .into_dimensions()?;
    ensure!(
      wh.0 > 0
        && wh.1 > 0
        && wh.0 <= 8192
        && wh.1 <= 8192
        && size.replace(wh).is_none_or(|s| s == wh)
        && crate::media::photo(p, 128).is_some(),
      "Frames must be decodable and the same size."
    );
    files.push(put(root, &bytes, "png")?);
  }
  Ok(Source::Frames { files, fps })
}

impl Stage {
  pub fn resources(&self) -> std::collections::BTreeSet<(&str, &'static str)> {
    let mut files = std::collections::BTreeSet::new();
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
    let resources = self.resources();
    if resources.is_empty() {
      return Ok(());
    }
    let dir = directory(root)?;
    for (hash, ext) in resources {
      let p = path(&dir, hash, ext)?;
      ensure!(
        p.symlink_metadata()?.is_file() && fingerprint(root, &p, false)? == hash,
        "Missing or changed scene resource."
      );
    }
    let mut animations = vec![];
    self.walk(&mut |s| {
      if let Source::Animation { animation } = s {
        animations.push(animation)
      }
    });
    for a in animations {
      crate::mesh::Animator::validate(&dir, a)?;
    }
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::os::unix::fs::symlink;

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
