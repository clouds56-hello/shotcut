//! Optional editorial context. Timings, counts and actual media always
//! come from the displayed revision. Never store a second shot list here.
use super::Project;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Guide {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub reference_sequence_id: Option<String>,
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  pub shots: BTreeMap<String, Caption>,
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  pub inputs: BTreeMap<String, Credit>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Caption {
  #[serde(skip_serializing_if = "String::is_empty")]
  pub title: String,
  #[serde(skip_serializing_if = "String::is_empty")]
  pub chapter: String,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub keywords: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Credit {
  #[serde(skip_serializing_if = "String::is_empty")]
  pub label: String,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub files: Vec<Attachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
  pub label: String,
  pub path: PathBuf,
  pub role: Role,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
  Model,
  Artwork,
  Notes,
  Alternate,
}

fn valid(text: &str) -> bool {
  !text.trim().is_empty() && text.len() <= 1024 && !text.chars().any(char::is_control)
}

impl Attachment {
  fn safe(&self) -> bool {
    let path = &self.path;
    valid(&self.label)
      && path.to_str().is_some_and(|s| valid(s) && !s.contains('\\'))
      && path.components().all(|c| matches!(c, Component::Normal(_)))
  }

  // Missing models don't prevent a cut from opening. Resolve again on
  // each reveal so a replaced symlink cannot point outside the project.
  pub fn resolve(&self, manifest: &Path) -> Result<PathBuf, String> {
    let root = manifest
      .parent()
      .and_then(|d| d.canonicalize().ok())
      .ok_or("The project folder is unavailable.")?;
    if self.safe()
      && let Ok(file) = root.join(&self.path).canonicalize()
      && file.starts_with(root)
      && file.is_file()
    {
      return Ok(file);
    }
    Err(format!("{} is unavailable in this project.", self.label))
  }
}

impl Guide {
  pub fn validate(&self, project: &Project, id: &str) -> Result<(), String> {
    if let Some(reference) = &self.reference_sequence_id
      && (reference == id
        || !project
          .sequences
          .iter()
          .any(|s| s.sequence_id == *reference))
    {
      return Err("Choose another project sequence as the picture reference.".into());
    }
    // Captions and credits may also describe a past or alternate edit.
    for (key, caption) in &self.shots {
      if !valid(key)
        || ![&caption.title, &caption.chapter]
          .iter()
          .all(|s| s.is_empty() || valid(s))
        || !caption.keywords.iter().all(|s| valid(s))
      {
        return Err("Use a shot ID and short, single-line captions and keywords.".into());
      }
    }
    for (key, credit) in &self.inputs {
      if !valid(key)
        || (!credit.label.is_empty() && !valid(&credit.label))
        || !credit.files.iter().all(Attachment::safe)
      {
        return Err("Use an input ID, a short label and paths inside the project folder.".into());
      }
    }
    Ok(())
  }
}

impl Project {
  /// Write only the sequence's editorial context. Keep snapshots and
  /// untouched relative paths as authored, including on an offline volume.
  pub(crate) fn set_guide(
    &mut self,
    id: &str,
    guide: Option<Guide>,
    dry_run: bool,
  ) -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    use std::{fs, io::Write};
    ensure!(
      self.portable() && self.path.extension().is_some_and(|s| s == "cutproj"),
      "Guide edits need a .cutproj project."
    );
    let root = self.path.parent().context("Missing project directory.")?;
    if let Some(guide) = &guide {
      guide.validate(self, id).map_err(anyhow::Error::msg)?;
    }
    let index = self
      .sequences
      .iter()
      .position(|s| s.sequence_id == id)
      .context("Unknown sequence.")?;
    let bytes = fs::read(&self.path)?;
    let current: Project = serde_json::from_slice(&bytes)?;
    ensure!(
      current.schema_version == self.schema_version
        && current.name == self.name
        && current
          .sequences
          .iter()
          .map(|s| (&s.sequence_id, root.join(&s.file), &s.guide))
          .eq(
            self
              .sequences
              .iter()
              .map(|s| (&s.sequence_id, s.file.clone(), &s.guide))
          ),
      "Project changed on disk. Reload before editing the guide."
    );
    if !dry_run && self.sequences[index].guide != guide {
      let mut doc: serde_json::Value = serde_json::from_slice(&bytes)?;
      let target = doc["sequences"][index]
        .as_object_mut()
        .context("Invalid sequence.")?;
      if let Some(value) = &guide {
        target.insert("guide".to_string(), serde_json::to_value(value)?);
      } else {
        target.remove("guide");
      }
      let mut tmp = tempfile::NamedTempFile::new_in(root)?;
      serde_json::to_writer_pretty(&mut tmp, &doc)?;
      tmp.write_all(b"\n")?;
      tmp.as_file().sync_all()?;
      ensure!(
        fs::read(&self.path)? == bytes,
        "Project changed while saving the guide."
      );
      tmp.persist(&self.path)?;
      self.sequences[index].guide = guide;
    }
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::{fs, os::unix::fs::symlink};

  #[test]
  fn links_are_relative_and_rechecked_when_revealed() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("cut");
    fs::create_dir(&root).unwrap();
    let doc = root.join("test.cutproj");
    let file = temp.path().join("model.blend");
    fs::write(&file, b"outside").unwrap();
    let mut art = Attachment {
      label: "Ring".into(),
      role: Role::Model,
      path: "model.blend".into(),
    };
    assert!(art.safe());
    assert!(art.resolve(&doc).is_err());
    let link = root.join(&art.path);
    fs::write(&link, b"inside").unwrap();
    assert_eq!(art.resolve(&doc).unwrap(), link.canonicalize().unwrap());
    fs::remove_file(&link).unwrap();
    symlink(&file, &link).unwrap();
    assert!(art.resolve(&doc).is_err());
    for bad in [
      "../model.blend",
      "/model.blend",
      "foo/../model.blend",
      "",
      "a\\b",
      "x\ny",
    ] {
      art.path = bad.into();
      assert!(!art.safe());
    }
  }
}
