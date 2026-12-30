//! Display local names in file search, source rows and folder controls.
//! A short parent suffix distinguishes repeated camera directories.
//! Keep deep ancestors and absolute host paths out of labels.
use review_core::Id;
use std::{
  collections::BTreeMap,
  path::{Path, PathBuf},
};

fn suffix(path: &Path, count: usize) -> Option<String> {
  if let Some(address) = review_storage::Address::from_host(path).ok()? {
    return Some(address.label_suffix(count).to_owned());
  }
  let parts: Vec<_> = path
    .ancestors()
    .take(count)
    .map(|p| crate::folder_name(p)?.to_str())
    .collect::<Option<_>>()?;
  (!parts.is_empty()).then(|| parts.into_iter().rev().collect::<Vec<_>>().join("/"))
}

pub(super) fn labels(primary: &Path, folders: &BTreeMap<Id, PathBuf>) -> BTreeMap<Id, String> {
  let mut names = BTreeMap::new();
  let mut counts = BTreeMap::new();
  for n in 1..=3 {
    counts.clear();
    for path in folders.values().map(PathBuf::as_path).chain([primary]) {
      if let Some(name) = suffix(path, n) {
        *counts.entry(name.to_lowercase()).or_insert(0usize) += 1;
      }
    }
    for (id, path) in folders {
      if !names.contains_key(id)
        && let Some(name) = suffix(path, n)
        && counts[&name.to_lowercase()] == 1
      {
        names.insert(id.clone(), name);
      }
    }
    if names.len() == folders.len() {
      break;
    }
  }
  for (id, path) in folders {
    names
      .entry(id.clone())
      .or_insert_with(|| match suffix(path, 1) {
        Some(name) => format!("{id} · {name}"),
        None => id.to_string(),
      });
  }
  names
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn service_suffixes_use_decoded_folders_and_stop_before_the_host() {
    let id = |v: &str| v.parse::<Id>().unwrap();
    let cards = BTreeMap::from([
      (
        id("a"),
        PathBuf::from("webdavs://example.invalid/Left%20Camera/DCIM"),
      ),
      (id("b"), PathBuf::from("s3://bucket/Right/DCIM")),
      (
        id("c"),
        PathBuf::from("sftp://example.invalid/Left%20Camera/raw/DCIM"),
      ),
      (
        id("d"),
        PathBuf::from("smb-rs://example.invalid/share/raw/DCIM"),
      ),
      (id("e"), PathBuf::from("sftp://one.invalid/reels")),
      (id("f"), PathBuf::from("sftp://two.invalid/reels")),
      (id("g"), PathBuf::from("local/DCIM")),
    ]);
    let names = labels(Path::new("project"), &cards);
    for (key, expected) in [
      ("a", "Left Camera/DCIM"),
      ("b", "Right/DCIM"),
      ("c", "Left Camera/raw/DCIM"),
      ("d", "raw/DCIM"),
      ("e", "e · reels"),
      ("f", "f · reels"),
      ("g", "local/DCIM"),
    ] {
      assert_eq!(names[&id(key)], expected);
    }
    assert!(names.values().all(|label| !label.contains("invalid")));
  }

  #[test]
  fn use_the_shortest_distinguishing_suffix_for_file_and_folder_search() {
    let id = |v: &str| v.parse::<Id>().unwrap();
    let cards = BTreeMap::from([
      (id("a"), PathBuf::from("left/DCIM")),
      (id("b"), PathBuf::from("right/DCIM")),
      (id("c"), PathBuf::from("music")),
      (id("d"), PathBuf::from("north/back/card/takes")),
      (id("e"), PathBuf::from("south/back/card/takes")),
      (id("f"), PathBuf::from("copy/project")),
    ]);
    let names = labels(Path::new("main/project"), &cards);
    for (key, expected) in [
      ("a", "left/DCIM"),
      ("b", "right/DCIM"),
      ("c", "music"),
      ("d", "d · takes"),
      ("e", "e · takes"),
      ("f", "copy/project"),
    ] {
      assert_eq!(names[&id(key)], expected);
    }
  }
}
