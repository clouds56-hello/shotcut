//! Load a complete source browser or just the animation a placement needs.
//! IDs must be unambiguous even when skipping unrelated meshes and scene files.
use super::*;
use serde::de::{self, SeqAccess, Visitor};
use serde_json::value::RawValue;
use std::fmt;

const MAX_SHOTS: usize = 512;
const MANIFEST_BYTES: usize = 32 << 20;
const ENTRY_BYTES: usize = 8 << 20;
const SCENE_BYTES: usize = 6 << 20;
const TOTAL_SCENE_BYTES: usize = 96 << 20;

#[derive(Deserialize)]
struct Manifest<'a> {
  schema_version: u32,
  #[serde(borrow, deserialize_with = "entries")]
  shots: Vec<&'a RawValue>,
}

fn entries<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<&'de RawValue>, D::Error> {
  struct Shots;

  impl<'de> Visitor<'de> for Shots {
    type Value = Vec<&'de RawValue>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
      write!(f, "up to {MAX_SHOTS} motion shots")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Self::Value, A::Error> {
      let mut shots = Vec::new();
      while let Some(item) = items.next_element::<&RawValue>()? {
        if shots.len() == MAX_SHOTS {
          return Err(de::Error::invalid_length(MAX_SHOTS + 1, &self));
        }
        if item.get().len() > ENTRY_BYTES {
          return Err(de::Error::custom("Motion entry exceeds its size limit."));
        }
        shots.push(item);
      }
      Ok(shots)
    }
  }

  d.deserialize_seq(Shots)
}

#[derive(Deserialize)]
struct Identity {
  id: String,
}

impl Book {
  pub fn load(path: &Path) -> Result<Self> {
    Self::read_study(path, None)
  }

  /// Resolve an ID against the current files. A missing sibling's scene or
  /// artwork must not prevent a valid placement from finding its reference.
  pub fn select(path: &Path, id: &str) -> Result<Shot> {
    Self::read_study(path, Some(id))?
      .shots
      .pop()
      .context("Unknown animation.")
  }

  fn read_study(path: &Path, wanted: Option<&str>) -> Result<Self> {
    let file = path
      .canonicalize()
      .context("Cannot find the motion study.")?;
    let root = file.parent().context("Missing motion folder.")?;
    let bytes = read(&file, MANIFEST_BYTES)?;
    let manifest: Manifest = serde_json::from_slice(&bytes)?;
    ensure!(
      manifest.schema_version == 1 && !manifest.shots.is_empty(),
      "Invalid motion study."
    );
    let mut ids = HashSet::new();
    let mut remaining = TOTAL_SCENE_BYTES;
    let mut shots = Vec::new();
    for raw in manifest.shots {
      if let Some(wanted) = wanted {
        let Identity { id } = serde_json::from_str(raw.get())?;
        if id != wanted {
          ensure!(
            identifier(&id) && ids.insert(id),
            "Invalid or duplicate shot."
          );
          continue;
        }
      }
      let entry: Entry = serde_json::from_str(raw.get())?;
      ensure!(
        identifier(&entry.id) && ids.insert(entry.id.clone()),
        "Invalid or duplicate shot."
      );
      let id = entry.id.clone();
      let shot = entry
        .load(root, &mut remaining)
        .with_context(|| format!("Cannot load animation {id}"))?;
      shots.push(shot);
    }
    Ok(Self { shots })
  }
}

impl Entry {
  fn load(self, root: &Path, remaining: &mut usize) -> Result<Shot> {
    let path = resolve(root, &self.scene, "json")?;
    let json = read(&path, (*remaining).min(SCENE_BYTES))?;
    *remaining -= json.len();
    let mut shot: Shot = serde_json::from_slice(&json)?;
    shot.reference = Some(Reference::new(root, &self.reference)?);
    shot.reference_size = self.reference_size;
    shot.validate(path.parent().context("Missing scene folder.")?, self)?;
    Ok(shot)
  }
}
