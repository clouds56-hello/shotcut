use crate::library::Clip;
use rustix::{
  fs::{self, AtFlags, Mode, OFlags, RenameFlags},
  io::Errno,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
  fmt::Write as _,
  fs::File,
  io::{self, BufReader, Write},
  path::Path,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
  Pick,
  Maybe,
  Reject,
}

#[derive(PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
  schema_version: u32,
  segment_id: String,
  source_file: String,
  source_collection: String,
  start_ms: u64,
  end_ms: u64,
  decision: Decision,
}

impl Record {
  fn new(clip: &Clip, decision: Decision) -> Self {
    Self {
      schema_version: 1,
      segment_id: clip.segment_id.clone(),
      source_file: clip.source_file.clone(),
      source_collection: clip.source_collection.clone(),
      start_ms: clip.start_ms,
      end_ms: clip.end_ms,
      decision,
    }
  }
}

fn filename(clip: &Clip) -> String {
  let mut name = String::with_capacity(69);
  for byte in Sha256::digest(clip.segment_id.as_bytes()) {
    write!(name, "{byte:02x}").unwrap();
  }
  name.push_str(".json");
  name
}

// Resolve one component at a time. A renamed directory or a symlink cannot
// redirect later operations through a different parent path.
fn folder(directory: &Path, create: bool) -> io::Result<Option<File>> {
  let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
  let mut dir = fs::open(directory, flags, Mode::empty())?;
  for name in [".clip-review", "decisions"] {
    if create
      && let Err(error) = fs::mkdirat(&dir, name, Mode::RWXU)
      && error != Errno::EXIST
    {
      return Err(error.into());
    }
    dir = match fs::openat(&dir, name, flags, Mode::empty()) {
      Err(Errno::NOENT) if !create => return Ok(None),
      other => other?,
    };
  }
  Ok(Some(dir.into()))
}

fn read(dir: &File, name: &str, clip: &Clip) -> io::Result<Option<Decision>> {
  let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
  let file = match fs::openat(dir, name, flags, Mode::empty()) {
    Err(Errno::NOENT) => return Ok(None),
    other => File::from(other?),
  };
  if !file.metadata()?.is_file() {
    return Err(io::Error::other("Expected a regular decision file."));
  }
  let record: Record = serde_json::from_reader(BufReader::new(file))?;
  if record != Record::new(clip, record.decision) {
    return Err(io::Error::new(
      io::ErrorKind::InvalidData,
      "The decision uses a different clip or schema version.",
    ));
  }
  Ok(Some(record.decision))
}

pub fn load(directory: &Path, clip: &Clip) -> io::Result<Option<Decision>> {
  let Some(dir) = folder(directory, false)? else {
    return Ok(None);
  };
  read(&dir, &filename(clip), clip)
}

pub fn save(
  directory: &Path,
  clip: &Clip,
  previous: Option<Decision>,
  next: Option<Decision>,
) -> io::Result<()> {
  let stale = || io::Error::other("The decision changed on disk. Refresh before editing.");
  let Some(dir) = folder(directory, next.is_some() && previous.is_none())? else {
    return if previous.is_some() {
      Err(stale())
    } else {
      Ok(())
    };
  };
  // Avoid waiting on another process indefinitely during refresh or exit.
  dir.try_lock().map_err(|error| match error {
    std::fs::TryLockError::WouldBlock => io::Error::new(
      io::ErrorKind::WouldBlock,
      "Another window is saving flags. Refresh and try again.",
    ),
    std::fs::TryLockError::Error(error) => error,
  })?;
  let name = filename(clip);
  if read(&dir, &name, clip)? != previous {
    return Err(stale());
  }
  if next == previous {
    return Ok(());
  }
  let Some(decision) = next else {
    return Ok(fs::unlinkat(&dir, &name, AtFlags::empty())?);
  };

  let bytes = serde_json::to_vec_pretty(&Record::new(clip, decision))?;
  let temp = format!(".{name}.{}.tmp", std::process::id());
  let flags = OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
  let mut file = File::from(fs::openat(&dir, &temp, flags, Mode::RUSR | Mode::WUSR)?);
  let rename = if previous.is_none() {
    RenameFlags::NOREPLACE
  } else {
    RenameFlags::empty()
  };
  let result = file
    .write_all(&bytes)
    .and_then(|()| file.sync_all())
    .and_then(|()| Ok(fs::renameat_with(&dir, &temp, &dir, &name, rename)?));
  if result.is_err() {
    let _ = fs::unlinkat(&dir, &temp, AtFlags::empty());
  }
  result
}

#[cfg(test)]
mod tests {
  use super::{Decision::*, *};
  use serde_json::json;
  use std::{fs, os::unix::fs::symlink};
  use tempfile::tempdir;

  fn clip() -> Clip {
    serde_json::from_value(json!({
      "schema_version": 1, "segment_id": "snow/\u{2744}",
      "source_file": "source.mp4", "source_collection": "sample",
      "start_ms": 500, "end_ms": 2500, "description": "Turn",
      "image_quality": { "score": 4, "reason": "Clear" }
    }))
    .unwrap()
  }

  #[test]
  fn decisions_round_trip_without_changing_clip_files() -> io::Result<()> {
    let root = tempdir()?;
    let dir = root.path();
    let mut clip = clip();
    clip.metadata_path = dir.join("clip.json");
    let original = serde_json::to_vec(&clip)?;
    fs::write(&clip.metadata_path, &original)?;
    assert_eq!(load(dir, &clip)?, None);
    save(dir, &clip, None, None)?;
    assert!(!dir.join(".clip-review").exists());
    save(dir, &clip, None, Some(Pick))?;
    let path = dir.join(".clip-review/decisions/85cd3ef423d3467f0e063327adf0787d82353382d41507fbdb62adff3585930c.json");
    let record: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    assert_eq!(record["decision"], "pick");
    assert_eq!(load(dir, &clip)?, Some(Pick));
    save(dir, &clip, Some(Pick), Some(Maybe))?;
    assert!(save(dir, &clip, Some(Pick), Some(Reject)).is_err());
    assert!(save(dir, &clip, Some(Pick), None).is_err());
    assert_eq!(load(dir, &clip)?, Some(Maybe));
    save(dir, &clip, Some(Maybe), None)?;
    assert!(!path.exists());
    assert!(save(dir, &clip, Some(Maybe), Some(Pick)).is_err());
    assert_eq!(fs::read(clip.metadata_path)?, original);
    Ok(())
  }

  #[test]
  fn a_busy_folder_does_not_block_closing_or_overwrite_the_record() -> io::Result<()> {
    let root = tempdir()?;
    let clip = clip();
    save(root.path(), &clip, None, Some(Pick))?;
    let dir = folder(root.path(), false)?.unwrap();
    dir.lock()?;
    let error = save(root.path(), &clip, Some(Pick), Some(Reject)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    drop(dir);
    assert_eq!(load(root.path(), &clip)?, Some(Pick));
    Ok(())
  }

  #[test]
  fn invalid_records_cannot_be_replaced_or_cleared() -> io::Result<()> {
    let root = tempdir()?;
    let dir = root.path();
    let clip = clip();
    save(dir, &clip, None, Some(Pick))?;
    let path = dir.join(".clip-review/decisions").join(filename(&clip));
    let valid: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    let mut invalid = vec![b"{".to_vec()];
    for (key, value) in [
      ("schema_version", json!(2)),
      ("segment_id", json!("different")),
      ("source_file", json!("other.mov")),
      ("source_collection", json!("other")),
      ("start_ms", json!(600)),
      ("end_ms", json!(2300)),
      ("decision", json!("unknown")),
    ] {
      let mut changed = valid.clone();
      changed[key] = value;
      invalid.push(serde_json::to_vec(&changed)?);
    }
    for bytes in invalid {
      fs::write(&path, &bytes)?;
      assert!(load(dir, &clip).is_err());
      assert!(save(dir, &clip, None, Some(Reject)).is_err());
      assert!(save(dir, &clip, Some(Pick), None).is_err());
      assert_eq!(fs::read(&path)?, bytes);
    }
    Ok(())
  }

  #[test]
  fn symlinks_at_each_state_component_are_rejected() -> io::Result<()> {
    let external = tempdir()?;
    let clip = clip();
    save(external.path(), &clip, None, Some(Pick))?;
    let state = Path::new(".clip-review");
    let folder = state.join("decisions");
    let record = folder.join(filename(&clip));
    for relative in [state, &folder, &record] {
      let root = tempdir()?;
      let link = root.path().join(relative);
      fs::create_dir_all(link.parent().unwrap())?;
      symlink(external.path().join(relative), &link)?;
      assert!(load(root.path(), &clip).is_err());
      assert!(save(root.path(), &clip, Some(Pick), Some(Reject)).is_err());
      assert!(save(root.path(), &clip, Some(Pick), None).is_err());
      assert!(link.is_symlink());
      assert_eq!(load(external.path(), &clip)?, Some(Pick));
    }
    Ok(())
  }
}
