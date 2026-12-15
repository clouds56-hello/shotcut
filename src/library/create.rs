//! Publish new clip metadata only. The source file is always read-only.
use super::{Clip, Path};
use std::io::{self, Write};

impl Clip {
  pub(crate) fn check_new(&self) -> Result<(), String> {
    self.validate()?;
    let id = &self.segment_id;
    if id.len() > 128
      || id.starts_with('.')
      || !id
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
    {
      return Err("Use up to 128 letters, digits, dots, dashes or underscores for clip_id. Omit a leading dot.".into());
    }
    Ok(())
  }

  pub(crate) fn write_new(mut self, directory: &Path) -> Result<Self, String> {
    self.check_new()?;
    let path = directory.join(format!("{}.json", self.segment_id));
    // Readers only see finished JSON. Two writers racing for one name
    // cannot replace each other's files, even through a symbolic link.
    let write = || -> io::Result<()> {
      let mut file = tempfile::Builder::new()
        .prefix(".new-clip-")
        .tempfile_in(directory)?;
      serde_json::to_writer_pretty(&mut file, &self)?;
      writeln!(file)?;
      file.as_file().sync_all()?;
      file.persist_noclobber(&path).map_err(|e| e.error)?;
      Ok(())
    };
    write().map_err(|e| match e.kind() {
      io::ErrorKind::AlreadyExists => {
        "Clip file already exists. Choose a different clip ID or reload the library.".into()
      }
      kind => format!("Could not save a new clip ({kind})."),
    })?;
    self.metadata_path = path;
    Ok(self)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::{fs, os::unix::fs::symlink};
  fn new_clip() -> Clip {
    serde_json::from_value(serde_json::json!({
      "schema_version":1,"source_collection":"examples","segment_id":"arrival","source_file":"take.mp4",
      "description":"Skier enters the frame.","start_ms":100,"end_ms":900,
      "image_quality":{"score":4,"reason":"Clear edges"}
    })).unwrap()
  }

  #[test]
  fn creation_never_replaces_a_file_or_follows_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let saved = new_clip().write_new(dir.path()).unwrap();
    let original = fs::read(&saved.metadata_path).unwrap();
    let mut other = new_clip();
    other.description = "A later revision".into();
    assert!(other.clone().write_new(dir.path()).is_err());
    other.segment_id = "alias".into();
    symlink(&saved.metadata_path, dir.path().join("alias.json")).unwrap();
    assert!(other.write_new(dir.path()).is_err());
    assert_eq!(fs::read(&saved.metadata_path).unwrap(), original);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
  }

  #[test]
  fn invalid_names_and_metadata_leave_no_partial_files() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["", "../clip", ".hidden", "a/b", "a\\b", "a:b"] {
      let mut clip = new_clip();
      clip.segment_id = name.into();
      assert!(clip.write_new(dir.path()).is_err());
    }
    let mut invalid = new_clip();
    invalid.image_quality.as_mut().unwrap().score = 0;
    assert!(invalid.write_new(dir.path()).is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
  }

  #[test]
  fn unreviewed_images_have_no_rating_and_video_still_requires_one() {
    let mut clip = new_clip();
    clip.image_quality = None;
    assert!(clip.check_new().is_err());
    clip.source_file = "cover.jpg".into();
    clip.image_sha256 = Some("a".repeat(64));
    clip.start_ms = 0;
    clip.end_ms = crate::library::inputs::HOLD_MS;
    clip.check_new().unwrap();
    assert!(clip.reviewed_quality().is_none());
    let stored = serde_json::to_value(&clip).unwrap();
    assert_eq!(stored.get("image_quality"), Some(&serde_json::Value::Null));
    let mut old: Clip = serde_json::from_value(stored).unwrap();
    old.image_quality = Some(crate::library::ImageQuality {
      score: 3,
      reason: "Imported still, pending review.".into(),
    });
    assert!(old.reviewed_quality().is_none());
    old.image_quality.as_mut().unwrap().reason = "Soft edges in the snow".into();
    assert_eq!(old.reviewed_quality().unwrap().score, 3);
  }
}
