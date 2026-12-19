//! A project binds one clip library to independent, ordered shot lists.
//! Only the manifest and shot lists need to be online when opening a project.

pub(crate) mod guide;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
  collections::{BTreeMap, HashSet},
  fs,
  path::{Path, PathBuf},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
  pub(crate) schema_version: u32,
  #[serde(skip)]
  pub path: PathBuf,
  pub name: String,
  pub clips_dir: PathBuf,
  pub source_dir: PathBuf,
  pub sequences: Vec<Sequence>,
  pub default_sequence_id: Option<String>,
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  pub snapshots: BTreeMap<String, BTreeMap<String, u64>>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Sequence {
  pub sequence_id: String,
  pub name: String,
  pub file: PathBuf,
  pub music: Option<PathBuf>,
  pub mix: Option<PathBuf>,
  pub export: Option<PathBuf>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub guide: Option<guide::Guide>,
  #[serde(skip)]
  pub shots: Vec<Shot>,
  #[serde(skip)]
  pub effects: crate::effects::Recipe,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShotList {
  schema_version: u32,
  shots: Vec<Shot>,
  #[serde(default)]
  effects: crate::effects::Recipe,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Shot {
  pub shot_id: String,
  pub clip_id: String,
  pub start_ms: u64,
  pub end_ms: u64,
}

fn read_json<T: DeserializeOwned>(path: &Path, kind: &str) -> Result<T, String> {
  if !path.is_file() {
    return Err(format!("Expected a regular {kind} file."));
  }
  let data = fs::read(path).map_err(|e| format!("Cannot read {kind}: {e}"))?;
  serde_json::from_slice(&data).map_err(|e| format!("Invalid {kind} JSON: {e}"))
}

fn resolve(root: &Path, path: &Path) -> Result<PathBuf, String> {
  let text = path.to_string_lossy();
  if text.trim().is_empty() || text.contains('\0') {
    return Err("Project paths must be nonempty and contain no null bytes.".into());
  }
  Ok(root.join(path))
}

impl Project {
  pub fn portable(&self) -> bool {
    self.schema_version == 2
  }

  pub fn lock(&self) -> Result<Vec<fs::File>, String> {
    let mut locks = Vec::new();
    let mut paths = vec![&self.path];
    if self.portable() {
      paths.extend(
        self
          .sequences
          .iter()
          .map(|s| &s.file)
          .filter(|path| **path != self.path),
      );
    }
    for path in paths {
      let file = if self.portable() {
        crate::review::cut::lock_file(path).map_err(|e| e.to_string())?
      } else {
        fs::File::open(path).map_err(|e| format!("Cannot open the project. {e}"))?
      };
      file.try_lock().map_err(|e| match e {
        fs::TryLockError::WouldBlock => "This project is already open in Clip Review.".to_owned(),
        fs::TryLockError::Error(e) => format!("Cannot lock the project. {e}"),
      })?;
      locks.push(file);
    }
    Ok(locks)
  }
  pub fn load(path: &Path) -> Result<Self, String> {
    Self::load_at(path, None)
  }
  pub fn load_at(path: &Path, base: Option<&Path>) -> Result<Self, String> {
    if path.extension().is_some_and(|s| s == "cut") {
      return crate::review::cut::standalone(path, None).map_err(|e| e.to_string());
    }
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let mut project: Self = read_json(&path, "project")?;
    if !matches!(project.schema_version, 1 | 2) || project.name.trim().is_empty() {
      return Err("Expected a named project with schema_version 1 or 2.".into());
    }
    let root = base.or(path.parent()).ok_or("Missing project directory.")?;
    project.clips_dir = resolve(root, &project.clips_dir)?;
    project.source_dir = resolve(root, &project.source_dir)?;
    if project.portable() {
      if project.clips_dir.is_dir() {
        project.clips_dir = project
          .clips_dir
          .canonicalize()
          .map_err(|e| e.to_string())?;
      } else {
        project.clips_dir = crate::review::cut::local_library(root).map_err(|e| e.to_string())?;
      }
    }
    let mut ids = HashSet::new();
    for (i, sequence) in project.sequences.iter_mut().enumerate() {
      if sequence.sequence_id.trim().is_empty() || !ids.insert(sequence.sequence_id.clone()) {
        return Err(format!("Sequence {} needs a unique sequence_id.", i + 1));
      }
      if sequence.name.trim().is_empty() {
        return Err(format!("Sequence {} needs a name.", i + 1));
      }
      sequence.file = resolve(root, &sequence.file)?;
      for path in sequence
        .music
        .iter_mut()
        .chain(&mut sequence.mix)
        .chain(&mut sequence.export)
      {
        *path = resolve(root, path)?;
      }
      if project.schema_version == 2 {
        if sequence.file.extension().is_none_or(|s| s != "cut") {
          return Err("Expected a .cut document.".into());
        }
        crate::review::cut::read_definition(sequence, &project.clips_dir)
          .map_err(|e| format!("Sequence {}: {e}", i + 1))?;
        continue;
      }
      let list =
        ShotList::load(&sequence.file).map_err(|error| format!("Sequence {}: {error}", i + 1))?;
      sequence.effects = list.effects;
      sequence.shots = list.shots;
    }
    if let Some(default) = &project.default_sequence_id
      && !ids.contains(default)
    {
      return Err("The default_sequence_id does not match any sequence.".into());
    }
    for sequence in &project.sequences {
      if let Some(guide) = &sequence.guide {
        guide.validate(&project, &sequence.sequence_id)?;
      }
    }
    project.path = path;
    Ok(project)
  }
}

impl ShotList {
  fn load(path: &Path) -> Result<Self, String> {
    let list: Self = read_json(path, "sequence")?;
    if list.schema_version != 1 || list.shots.is_empty() {
      return Err("Expected schema_version 1 and at least one shot.".into());
    }
    let mut ids = HashSet::new();
    let mut duration = 0u64;
    for (i, shot) in list.shots.iter().enumerate() {
      if shot.shot_id.trim().is_empty() || !ids.insert(&shot.shot_id) {
        return Err(format!("Shot {} needs a unique shot_id.", i + 1));
      }
      if shot.clip_id.trim().is_empty() || shot.start_ms >= shot.end_ms {
        return Err(format!(
          "Shot {} needs a clip_id and a nonempty source interval.",
          i + 1
        ));
      }
      duration = duration
        .checked_add(shot.end_ms - shot.start_ms)
        .ok_or("The sequence is too long.")?;
    }
    list.effects.timeline(
      list
        .shots
        .iter()
        .map(|s| (s.shot_id.as_str(), s.start_ms..s.end_ms)),
    )?;
    Ok(list)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::{Value, json};
  use tempfile::tempdir;

  fn manifest() -> Value {
    json!({
      "schema_version": 1, "name": "Test", "clips_dir": "clips", "source_dir": "media",
      "default_sequence_id": "first",
      "sequences": [{"sequence_id":"first","name":"First","file":"first.json",
        "music":"score.wav","export":"renders/first.mp4"}]
    })
  }

  fn list() -> Value {
    json!({"schema_version":1,"shots":[
      {"shot_id":"opening","clip_id":"wide","start_ms":900,"end_ms":1500},
      {"shot_id":"return","clip_id":"wide","start_ms":100,"end_ms":300}
    ]})
  }

  #[test]
  fn relative_paths_and_reused_clips_survive_reload_without_media() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let path = root.join("project.json");
    let mut project = manifest();
    project["source_dir"] = json!(root.join("offline"));
    fs::write(&path, project.to_string()).unwrap();
    fs::write(root.join("first.json"), list().to_string()).unwrap();
    let loaded = Project::load(&path).unwrap();
    let window = loaded.lock().unwrap();
    assert!(Project::load(&path).unwrap().lock().is_err());
    drop(window);
    assert!(loaded.lock().is_ok());
    assert_eq!(loaded.clips_dir, root.join("clips"));
    assert_eq!(loaded.source_dir, root.join("offline"));
    let seq = &loaded.sequences[0];
    assert_eq!(seq.music, Some(root.join("score.wav")));
    assert_eq!(seq.export, Some(root.join("renders/first.mp4")));
    assert_eq!(seq.shots[0].shot_id, "opening");
    assert_eq!(seq.shots[1].shot_id, "return");
    assert_eq!(seq.shots[0].clip_id, seq.shots[1].clip_id);
    let mut update = list();
    update["shots"][0]["end_ms"] = json!(1200);
    fs::write(&seq.file, update.to_string()).unwrap();
    assert_eq!(
      Project::load(&loaded.path).unwrap().sequences[0].shots[0].end_ms,
      1200
    );
  }

  #[test]
  fn independent_sequences_can_share_shot_names() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let path = root.join("project.json");
    let mut project = manifest();
    project["sequences"].as_array_mut().unwrap().push(json!({
      "sequence_id":"second", "name":"Second", "file":"second.json"
    }));
    fs::write(&path, project.to_string()).unwrap();
    fs::write(root.join("first.json"), list().to_string()).unwrap();
    fs::write(root.join("second.json"), list().to_string()).unwrap();
    let loaded = Project::load(&path).unwrap();
    assert_eq!(loaded.sequences[0].shots, loaded.sequences[1].shots);
    assert!(loaded.sequences[1].export.is_none());
    assert!(loaded.sequences[1].music.is_none());
  }

  #[test]
  fn invalid_projects_never_return_a_partial_timeline() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("project.json");
    let file = dir.path().join("first.json");
    fs::write(&path, manifest().to_string()).unwrap();
    assert!(Project::load(&path).is_err());
    for (field, value) in [
      ("shot_id", json!("opening")),
      ("shot_id", json!(" ")),
      ("clip_id", json!("")),
      ("end_ms", json!(100)),
      ("end_ms", json!(u64::MAX)),
      ("unexpected", json!(true)),
    ] {
      let mut invalid = list();
      invalid["shots"][1][field] = value;
      fs::write(&file, invalid.to_string()).unwrap();
      assert!(Project::load(&path).is_err(), "{field}");
    }
    fs::write(file, list().to_string()).unwrap();
    let duplicate = manifest()["sequences"][0].clone();
    for (field, value) in [
      ("default_sequence_id", json!("unknown")),
      ("sequences", json!([duplicate, duplicate])),
      ("schema_version", json!(2)),
      ("source_dir", json!(" ")),
      ("unexpected", json!(true)),
    ] {
      let mut invalid = manifest();
      invalid[field] = value;
      fs::write(&path, invalid.to_string()).unwrap();
      assert!(Project::load(&path).is_err(), "{field}");
    }
  }
}
