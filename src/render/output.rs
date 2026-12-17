//! Render names stored in portable documents are untrusted. Both reveal
//! and thumbnail decoding must stay inside the local output directory.
use crate::library::storage::stamp;
use serde::Serialize;
use std::path::{Path, PathBuf};

pub(crate) fn check_output_name(name: &str, extension: &str) -> Result<(), String> {
  if name.len() > 240
    || name.starts_with('.')
    || name.trim() != name
    || name.contains(['/', '\\', ':'])
    || name.chars().any(char::is_control)
    || !Path::new(name)
      .extension()
      .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
  {
    return Err(format!(
      "Use a plain .{extension} filename without a directory."
    ));
  }
  Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Local {
  Available,
  QuickMatch,
  Changed,
  Missing,
  Unreadable,
  Unsafe,
}

pub(crate) fn local_path(
  root: &Path,
  name: &str,
  frame: bool,
) -> std::result::Result<PathBuf, Local> {
  check_output_name(name, if frame { "png" } else { "mp4" }).map_err(|_| Local::Unsafe)?;
  let mut path = root.to_owned();
  for (part, folder) in [(".clip-review", true), ("renders", true), (name, false)] {
    path.push(part);
    let info = path.symlink_metadata().map_err(|e| {
      if e.kind() == std::io::ErrorKind::NotFound {
        Local::Missing
      } else {
        Local::Unreadable
      }
    })?;
    if folder && !info.is_dir() || !folder && !info.is_file() {
      return Err(Local::Unsafe);
    }
  }
  Ok(path)
}

// A filename may be reused after a file is moved or deleted. Recheck
// identity in the worker and never cache different files under one key.
#[derive(Clone)]
pub(crate) struct Poster {
  root: PathBuf,
  name: String,
  pub stamp: String,
  pub frame: bool,
}

impl Poster {
  pub fn load(root: &Path, name: &str, frame: bool) -> Option<Self> {
    let path = local_path(root, name, frame).ok()?;
    Some(Self {
      root: root.into(),
      name: name.into(),
      stamp: stamp(&path).ok()?,
      frame,
    })
  }

  pub fn path(&self) -> Option<PathBuf> {
    let path = local_path(&self.root, &self.name, self.frame).ok()?;
    (stamp(&path).ok()? == self.stamp).then_some(path)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::{fs, os::unix::fs::symlink};

  #[test]
  fn poster_checks_the_local_output_again_before_decoding() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let parent = root.join(".clip-review");
    let folder = parent.join("renders");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("frame.png");
    fs::write(&file, b"one").unwrap();
    let poster = Poster::load(root, "frame.png", true).unwrap();
    assert_eq!(poster.path().as_ref(), Some(&file));
    fs::write(&file, b"other contents").unwrap();
    assert_eq!(poster.path(), None);
    assert_eq!(local_path(root, "../frame.png", true), Err(Local::Unsafe));
    fs::rename(&folder, root.join("moved")).unwrap();
    symlink(root.join("moved"), &folder).unwrap();
    assert_eq!(local_path(root, "frame.png", true), Err(Local::Unsafe));
    fs::rename(&parent, root.join("original")).unwrap();
    symlink(root.join("original"), &parent).unwrap();
    assert_eq!(local_path(root, "frame.png", true), Err(Local::Unsafe));
  }
}
