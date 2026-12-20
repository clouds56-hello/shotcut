//! Photos and sound files have their own index. Nothing here extends the
//! recording tape or creates a clip until a photo is registered or placed.
use super::{
  Clip,
  storage::{filename, fingerprint, folder, hash_file, hex, stamp, valid_digest},
};
use anyhow::{Context as _, Result, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
  fs,
  path::{Path, PathBuf},
};

pub(crate) const HOLD_MS: u64 = 60_000;
const INPUTS: &str = "inputs";
pub(crate) const EMBEDDED_MUSIC: &str = "audio";

/// A prepared input and the copy restored from a sequence have different
/// paths. Both stores verify the content hash before making a file available.
/// Compare their keys without touching the disk during waveform redraws.
pub(crate) fn same_music_source(left: &Path, right: &Path) -> bool {
  fn stored_key(path: &Path) -> Option<(&Path, &str, &str)> {
    let hash_dir = path.parent()?;
    let store = hash_dir.parent()?;
    let cache = store.parent()?;
    let digest = hash_dir.file_name()?.to_str()?;
    if cache.file_name()? != ".clip-review"
      || !matches!(store.file_name()?.to_str()?, INPUTS | EMBEDDED_MUSIC)
      || !valid_digest(digest)
    {
      return None;
    }
    Some((cache, digest, path.file_name()?.to_str()?))
  }
  left == right || stored_key(left).is_some_and(|key| stored_key(right) == Some(key))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
  Image,
  Audio,
}

impl Kind {
  fn read(path: &Path) -> Option<Self> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
      "png" | "jpg" | "jpeg" | "webp" | "tif" | "tiff" | "bmp" | "heic" | "heif" => {
        Some(Self::Image)
      }
      "wav" | "mp3" | "m4a" | "aac" | "aif" | "aiff" | "caf" | "flac" => Some(Self::Audio),
      _ => None,
    }
  }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Asset {
  pub asset_id: String,
  pub file_name: String,
  pub kind: Kind,
  pub imported: bool,
  pub bytes: u64,
  #[serde(skip)]
  pub path: PathBuf,
  #[serde(skip)]
  stamp: String,
  #[serde(skip)]
  digest: Option<String>,
}

impl Asset {
  fn read(path: PathBuf, digest: Option<&str>) -> Result<Self> {
    let kind = Kind::read(&path).context("Choose a supported image or audio file.")?;
    let path = std::path::absolute(path)?;
    let name = filename(&path)?;
    let meta = path.symlink_metadata()?;
    ensure!(
      meta.is_file() && !name.starts_with('.') && !name.trim().is_empty(),
      "Choose a regular media file."
    );
    let stamp = stamp(&path)?;
    let id = hex(
      Sha256::new()
        .chain_update(name)
        .chain_update([0])
        .chain_update(digest.unwrap_or(&stamp)),
    );
    Ok(Self {
      asset_id: id,
      file_name: name.into(),
      kind,
      imported: digest.is_some(),
      bytes: meta.len(),
      path,
      stamp,
      digest: digest.map(str::to_owned),
    })
  }

  // An imported copy can be hidden by an identical source during a scan.
  // Resolve only the very same bytes, even if a file changed during import.
  pub fn matches_source(&self, root: &Path, source: &Self) -> bool {
    source.digest.is_none()
      && source.file_name == self.file_name
      && source.bytes == self.bytes
      && self
        .digest
        .as_ref()
        .is_some_and(|key| fingerprint(root, &source.path, false).is_ok_and(|v| v == *key))
  }

  pub fn current(&self) -> bool {
    self.path.symlink_metadata().is_ok_and(|m| m.is_file())
      && stamp(&self.path).is_ok_and(|s| s == self.stamp)
  }

  fn validate_input(&self) -> Result<()> {
    ensure!(self.current(), "Media changed. Refresh Images & Audio.");
    ensure!(
      self.bytes > 0 && self.bytes <= 512 * 1024 * 1024,
      "Choose a nonempty file up to 512 MiB."
    );
    match self.kind {
      Kind::Image => ensure!(
        crate::media::photo(&self.path, 64).is_some(),
        "Cannot decode image {}.",
        self.file_name
      ),
      Kind::Audio => {
        crate::media::read_music(&self.path, |_, _| false).map_err(anyhow::Error::msg)?;
      }
    }
    Ok(())
  }

  /// Pin bytes before preparing playback. A card can disappear after an edit.
  pub fn pin(&self, root: &Path) -> Result<Self> {
    self.validate_input()?;
    self.copy_into(root)
  }

  fn copy_into(&self, root: &Path) -> Result<Self> {
    let digest = fingerprint(root, &self.path, false)?;
    ensure!(
      self.digest.as_ref().is_none_or(|d| d == &digest),
      "An imported file has changed."
    );
    let dest = input_path(root, &digest, &self.file_name)?;
    if let Ok(meta) = dest.symlink_metadata() {
      ensure!(
        meta.is_file() && fingerprint(root, &dest, false)? == digest,
        "Conflicting local media copy."
      );
    } else {
      let mut tmp = tempfile::NamedTempFile::new_in(dest.parent().unwrap())?;
      let mut file = fs::File::open(&self.path)?;
      std::io::copy(&mut file, tmp.as_file_mut())?;
      ensure!(
        hash_file(tmp.path())? == digest && self.current(),
        "Media changed during import."
      );
      tmp.persist_noclobber(&dest)?;
    }
    Asset::read(dest, Some(&digest))
  }

  pub fn image_clip(&self, root: &Path) -> Result<Clip> {
    let digest = self
      .digest
      .as_deref()
      .context("Prepare the image before inserting it.")?;
    ensure!(self.kind == Kind::Image, "Choose an image.");
    let movie = prepare_movie(root, digest, &self.path)?;
    let clip = Clip {
      metadata_path: PathBuf::new(),
      linked_source: Some(movie),
      image_sha256: Some(digest.to_owned()),
      schema_version: 1,
      source_collection: "images".into(),
      segment_id: format!("still-{}", &self.asset_id[..24]),
      source_file: self.file_name.clone(),
      start_ms: 0,
      end_ms: HOLD_MS,
      description: self.file_name.clone(),
      time_points: vec![],
      image_quality: None,
      used_in: vec![],
      editorial_note: None,
      framing: None,
      recommended_camera_path: None,
    };
    clip.check_new().map_err(anyhow::Error::msg)?;
    Ok(clip)
  }
}

pub(crate) fn input_path(root: &Path, digest: &str, name: &str) -> Result<PathBuf> {
  ensure!(
    valid_digest(digest) && filename(Path::new(name))? == name,
    "Invalid input key."
  );
  Ok(folder(root, &[".clip-review", INPUTS, digest])?.join(name))
}

pub(crate) fn movie_path(root: &Path, digest: &str) -> Result<PathBuf, String> {
  if !valid_digest(digest) {
    return Err("Invalid image key.".into());
  }
  Ok(
    root
      .join(".clip-review/stills-v1")
      .join(format!("{digest}.mp4")),
  )
}

pub(crate) fn prepare_movie(root: &Path, digest: &str, source: &Path) -> Result<PathBuf> {
  let path = movie_path(root, digest).map_err(anyhow::Error::msg)?;
  let dir = folder(root, &[".clip-review", "stills-v1"])?;
  if let Ok(meta) = path.symlink_metadata() {
    ensure!(
      meta.is_file() && meta.len() > 0,
      "Invalid photo playback cache."
    );
    return Ok(path);
  }
  let temp = tempfile::tempdir_in(dir)?;
  let movie = temp.path().join("still.mp4");
  crate::render::encode_still(source, &movie, HOLD_MS / 1000).map_err(anyhow::Error::msg)?;
  ensure!(
    movie.metadata()?.len() > 0,
    "Could not make a playable image."
  );
  fs::hard_link(movie, &path)?;
  Ok(path)
}

pub(crate) fn import(root: &Path, paths: Vec<PathBuf>) -> Result<Vec<Asset>> {
  let items = paths
    .into_iter()
    .map(|path| {
      ensure!(path.is_absolute(), "Select a local file by absolute path.");
      Asset::read(path, None)
    })
    .collect::<Result<Vec<_>>>()?;
  // A corrupt file in a multiselection must not leave earlier files
  // silently imported. Check every stream before publishing a copy.
  for item in &items {
    item.validate_input()?;
  }
  items.iter().map(|item| item.copy_into(root)).collect()
}

fn entries(dir: &Path) -> impl Iterator<Item = fs::DirEntry> {
  let entries = if dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
    fs::read_dir(dir).ok()
  } else {
    None
  };
  entries.into_iter().flatten().filter_map(Result::ok)
}

pub(crate) fn scan(root: &Path, source: Option<&Path>) -> Vec<Asset> {
  let sources: std::collections::BTreeMap<_, _> = source
    .into_iter()
    .flat_map(entries)
    .filter_map(|e| Asset::read(e.path(), None).ok())
    .map(|a| (a.file_name.clone(), a))
    .collect();
  let mut assets = Vec::new();
  let cache = root.join(".clip-review");
  if cache.symlink_metadata().is_ok_and(|m| m.is_dir()) {
    for dir in entries(&cache.join(INPUTS)) {
      let digest = dir.file_name();
      let Some(key) = digest.to_str().filter(|k| valid_digest(k)) else {
        continue;
      };
      for file in entries(&dir.path()) {
        let Ok(asset) = Asset::read(file.path(), Some(key)) else {
          continue;
        };
        // A pinned copy of an online source should not add a second row.
        if !sources
          .get(&asset.file_name)
          .is_some_and(|a| asset.matches_source(root, a))
        {
          assets.push(asset);
        }
      }
    }
  }
  assets.extend(sources.into_values());
  assets.sort_by(|a, b| (&a.file_name, &a.asset_id).cmp(&(&b.file_name, &b.asset_id)));
  assets
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::os::unix::fs::symlink;

  #[test]
  fn portable_music_matches_only_the_same_pinned_file() {
    let key = "a".repeat(64);
    let input = Path::new(".clip-review/inputs").join(&key).join("song.wav");
    let saved = Path::new(".clip-review/audio").join(&key).join("song.wav");
    assert!(same_music_source(&input, &saved));
    for other in [
      PathBuf::from("song.wav"),
      saved.with_file_name("take.wav"),
      Path::new(".clip-review/audio")
        .join("b".repeat(64))
        .join("song.wav"),
      Path::new("other").join(&saved),
      Path::new("media/audio").join(key).join("song.wav"),
    ] {
      assert!(!same_music_source(&input, &other));
    }
  }

  #[test]
  fn scan_excludes_links_hidden_files_subfolders_and_video() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in ["a.JpEg", "b.FLAC", ".copy.wav", "sample.mov", "notes.txt"] {
      fs::write(root.join(name), b"media").unwrap();
    }
    fs::create_dir(root.join("folder.png")).unwrap();
    symlink(root.join("b.FLAC"), root.join("link.flac")).unwrap();
    let assets = scan(root, Some(root));
    assert_eq!(assets.len(), 2);
    assert_eq!(assets[0].kind, Kind::Image);
    assert_eq!(assets[1].kind, Kind::Audio);
    assert!(
      !serde_json::to_string(&assets)
        .unwrap()
        .contains(root.to_str().unwrap())
    );
    assert!(import(root, vec![root.join("link.flac")]).is_err());
    assert!(input_path(root, &"0".repeat(64), "../escape.png").is_err());
    assert!(movie_path(root, "../invalid").is_err());
  }

  #[test]
  fn corrupt_batch_is_rejected_and_replaced_media_gets_a_new_identity() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let photo = root.join("valid.png");
    let invalid = root.join("broken.png");
    image::RgbImage::new(120, 90).save(&photo).unwrap();
    fs::write(&invalid, b"not a photo").unwrap();
    assert!(import(root, vec![photo.clone(), invalid]).is_err());
    assert!(scan(root, None).is_empty());
    let item = Asset::read(photo.clone(), None).unwrap();
    let pinned = item.pin(root).unwrap();
    assert_eq!(scan(root, Some(root)).len(), 2);
    image::RgbImage::new(220, 120).save(&photo).unwrap();
    assert!(!item.current());
    assert!(item.pin(root).is_err());
    assert!(pinned.current());
    assert_eq!(scan(root, Some(root)).len(), 3);
    assert_ne!(Asset::read(photo, None).unwrap().asset_id, item.asset_id);
  }
}
