//! Content-addressed, portable artwork. No paths supplied by a scene can
//! select arbitrary files. Original videos keep the existing clip resolver.
use super::*;
use crate::library::storage::{fingerprint, folder, hex, valid_digest};
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::{
  fs,
  io::Write,
  path::{Path, PathBuf},
};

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

pub fn import_frames(root: &Path, paths: &[PathBuf], fps: u32) -> Result<Source> {
  ensure!(
    (1..=120).contains(&fps) && (1..=3600).contains(&paths.len()),
    "Choose 1–3600 PNG frames and 1–120 fps."
  );
  let mut files = vec![];
  let mut size = None;
  for p in paths {
    ensure!(
      p.is_absolute() && p.symlink_metadata()?.is_file() && p.metadata()?.len() <= 64 << 20,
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
