//! One SQLite document per sequence. Edits are immutable. Only the selected
//! branch and its head/checkpoint move. No path from a document is trusted.
pub(super) mod changes;
mod events;
mod history;
mod migrate;
mod navigation;
mod numbers;
mod outputs;
mod resources;
mod view;

pub(in crate::review) use events::{record_render, save_note};
use numbers::Numbers;
pub(in crate::review) use outputs::OutputComparison;
use resources::Check;

use super::{Drafts, Edit, store};
use crate::{
  library::{Clip, Library},
  project::{Project, Sequence},
  review::Review,
};
use anyhow::{Context as _, Result, bail, ensure};
pub(crate) use migrate::cli;
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
  collections::{BTreeMap, HashMap},
  fs,
  path::{Path, PathBuf},
  time::{SystemTime, UNIX_EPOCH},
};

fn now() -> u64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .unwrap_or_default()
    .as_millis() as u64
}

fn open(path: &Path, write: bool) -> Result<Connection> {
  let flags = if write {
    OpenFlags::SQLITE_OPEN_READ_WRITE
  } else {
    OpenFlags::SQLITE_OPEN_READ_ONLY
  };
  ensure!(
    path.symlink_metadata()?.is_file(),
    "Expected a regular sequence file"
  );
  let db = Connection::open_with_flags(
    path,
    flags | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW,
  )?;
  db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON;")?;
  let pragma = |key: &str| db.pragma_query_value(None, key, |r| r.get::<_, u32>(0));
  ensure!(
    pragma("application_id")? == 1129665585 && pragma("user_version")? == 1,
    "Unsupported sequence document"
  );
  Ok(db)
}

pub(crate) fn lock_file(path: &Path) -> Result<fs::File> {
  // Darwin flock and SQLite byte-range locks can conflict in one process.
  // A separate stable inode also survives atomic manifest replacement.
  let parent = path.parent().context("No project directory")?;
  let name = path.file_name().context("Missing document name")?;
  let folder = resources::folder(parent, &[".clip-review", "locks"])?;
  let file = rustix::fs::open(
    folder.join(name),
    rustix::fs::OFlags::CREATE
      | rustix::fs::OFlags::RDWR
      | rustix::fs::OFlags::NOFOLLOW
      | rustix::fs::OFlags::CLOEXEC,
    rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
  )?;
  Ok(file.into())
}

pub(crate) fn local_library(root: &Path) -> Result<PathBuf> {
  resources::folder(root, &[".clip-review", "library"])
}

pub(crate) fn standalone(path: &Path, source: Option<&Path>) -> Result<Project> {
  let path = std::path::absolute(path)?;
  let root = path.parent().context("Missing document directory")?;
  let clips = resources::folder(root, &[".clip-review", "standalone"])?;
  let mut seq = Sequence {
    file: path.clone(),
    ..Default::default()
  };
  read_definition(&mut seq, &clips)?;
  Ok(Project {
    schema_version: 2,
    path: path.clone(),
    name: seq.name.clone(),
    clips_dir: clips,
    source_dir: std::path::absolute(source.unwrap_or(root))?,
    default_sequence_id: Some(seq.sequence_id.clone()),
    sequences: vec![seq],
    snapshots: Default::default(),
  })
}

pub(crate) fn read_definition(seq: &mut Sequence, root: &Path) -> Result<()> {
  let db = open(&seq.file, false)?;
  let (id, name, music, mix): (String, String, Option<String>, Option<String>) =
    db.query_row("SELECT id,name,music,mix FROM document", [], |r| {
      Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
    })?;
  ensure!(
    !id.trim().is_empty()
      && !name.trim().is_empty()
      && (seq.sequence_id.is_empty() || seq.sequence_id == id),
    "Sequence identity mismatch"
  );
  seq.sequence_id = id;
  if seq.name.is_empty() {
    seq.name = name;
  }
  let resolve = |key: &str| resources::asset_path(root, key, "music");
  seq.music = music.as_deref().map(resolve).transpose()?;
  seq.mix = mix.as_deref().map(resolve).transpose()?;
  let base = resources::thaw(&db, root, 1)?;
  ensure!(
    base.sequence_id.as_ref() == Some(&seq.sequence_id),
    "Invalid initial revision"
  );
  seq.shots = base.project_shots();
  seq.effects = base.effects;
  Ok(())
}

#[derive(Clone, Serialize, Debug)]
struct Revision {
  revision: u64,
  parent: Option<u64>,
  copied_from: Option<u64>,
  branch: String,
  actor: String,
  operation: String,
  created_ms: Option<u64>,
  version: Option<u64>,
}

impl Revision {
  fn insert(&self, db: &Connection, body: &str) -> Result<()> {
    db.execute(
      "INSERT INTO revisions VALUES (?,?,?,?,?,?,?,?,?)",
      params![
        self.revision,
        self.parent,
        self.copied_from,
        self.branch,
        self.actor,
        self.operation,
        self.created_ms,
        self.version,
        body
      ],
    )?;
    Ok(())
  }
}

#[derive(Clone, Copy, Debug, Serialize)]
struct Ref {
  head: u64,
  checkpoint: u64,
}

impl Ref {
  // A file or a note can preview the current head. That preview only
  // branches if another edit advances the working cut in the meantime.
  fn fork_from(self, preview: Option<u64>) -> Option<u64> {
    preview.filter(|r| *r != self.head)
  }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub(in crate::review) struct DisplayedRevision {
  pub(in crate::review) revision: u64,
  version: Option<u64>,
  pub(in crate::review) edit_starts_branch: bool,
}

impl DisplayedRevision {
  pub(in crate::review) fn label(&self) -> String {
    let mut label = format!("r{}", self.revision);
    if let Some(version) = self.version {
      label.push_str(&format!(" · v{version}"));
    }
    label
  }
}

struct History {
  path: PathBuf,
  branch: String,
  branches: BTreeMap<String, Ref>,
  revisions: Vec<Revision>,
  current: Edit,
  source_names: std::collections::HashSet<String>,
  verification: Value,
  labels: changes::Labels,
  details: Option<changes::Details>,
  outputs: Option<outputs::Panel>,
  numbers: Numbers,
}

impl History {
  fn active(&self) -> Ref {
    self.branches[&self.branch]
  }
  fn info(&self, rev: u64) -> Result<&Revision> {
    let idx = self
      .revisions
      .binary_search_by_key(&rev, |r| r.revision)
      .map_err(|_| anyhow::anyhow!("Unknown revision"))?;
    Ok(&self.revisions[idx])
  }
  fn version(&self, rev: u64) -> Option<u64> {
    let mut next = Some(rev);
    while let Some(id) = next {
      let entry = self.info(id).ok()?;
      if entry.version.is_some() {
        return entry.version;
      }
      next = entry.parent;
    }
    None
  }
  fn dirty(&self) -> bool {
    self.active().head != self.active().checkpoint
  }
  fn displayed(&self, preview: Option<u64>) -> DisplayedRevision {
    let branch = self.active();
    let revision = preview.unwrap_or(branch.head);
    DisplayedRevision {
      revision,
      // version() follows parents to find a save. This label must only
      // claim a version for the exact revision that owns it.
      version: self.info(revision).ok().and_then(|r| r.version),
      edit_starts_branch: branch.fork_from(preview).is_some(),
    }
  }
  fn summary(&self) -> Value {
    let at = self.active();
    json!({"branch":self.branch,"head":at.head,"checkpoint":at.checkpoint,"draft":self.dirty(),
      "version":self.version(at.checkpoint),"count":self.revisions.len(),"verification":self.verification})
  }
  fn source_names(db: &Connection) -> Result<std::collections::HashSet<String>> {
    Ok(
      db.prepare("SELECT name FROM sources")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?,
    )
  }

  fn load(db: &Connection, path: &Path, root: &Path, numbers: Numbers) -> Result<Self> {
    let branch: String = db.query_row("SELECT current_branch FROM document", [], |r| r.get(0))?;
    let branches = db
      .prepare("SELECT name,head,checkpoint FROM branches")?
      .query_map([], |r| {
        Ok((
          r.get::<_, String>(0)?,
          Ref {
            head: r.get(1)?,
            checkpoint: r.get(2)?,
          },
        ))
      })?
      .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
    let active = branches.get(&branch).context("Missing current branch")?;
    let revisions = db
      .prepare(
        "SELECT id,parent,copied_from,branch,actor,operation,created_ms,version
       FROM revisions ORDER BY id",
      )?
      .query_map([], |r| {
        Ok(Revision {
          revision: r.get(0)?,
          parent: r.get(1)?,
          copied_from: r.get(2)?,
          branch: r.get(3)?,
          actor: r.get(4)?,
          operation: r.get(5)?,
          created_ms: r.get(6)?,
          version: r.get(7)?,
        })
      })?
      .collect::<rusqlite::Result<Vec<_>>>()?;
    ensure!(
      revisions
        .iter()
        .all(|r| r.parent.is_none_or(|p| p < r.revision)),
      "Invalid revision ancestry"
    );
    let mut current = resources::thaw(db, root, active.head)?;
    current.parent_version = current.parent_version.map(|n| numbers.display(n));
    let mut revisions = revisions;
    for r in &mut revisions {
      r.version = r.version.map(|n| numbers.display(n));
    }
    Ok(Self {
      path: path.to_owned(),
      branch,
      branches,
      revisions,
      current,
      source_names: Self::source_names(db)?,
      verification: Value::Null,
      labels: Default::default(),
      details: None,
      outputs: None,
      numbers,
    })
  }
  fn check(&self, db: &Connection) -> Result<()> {
    let same: bool = db.query_row(
      "SELECT EXISTS(
        SELECT 1 FROM document d JOIN branches b ON d.current_branch=b.name
        WHERE b.name=? AND b.head=? AND b.checkpoint=?
      )",
      (&self.branch, self.active().head, self.active().checkpoint),
      |r| r.get(0),
    )?;
    ensure!(same, "Sequence changed on disk. Reload before editing");
    Ok(())
  }
}

// Keep the revision beside the edit. Playback, watch and History rows
// can all ask for a save's origin without scanning the revision log.
struct SavedEdit {
  revision: u64,
  edit: Edit,
}

#[derive(Default)]
pub(in crate::review) struct Book {
  files: BTreeMap<String, History>,
  // Rechecks compare the real files in use, including sources that were
  // offline on open. These bindings never enter a revision.
  linked: std::sync::Arc<resources::Matches>,
  saved: BTreeMap<u64, SavedEdit>,
  pub(in crate::review) panel: bool,
  pub(in crate::review) agent: bool,
  pending: HashMap<String, String>,
}

impl Book {
  pub(in crate::review) fn load(project: &Project, library: &mut Library) -> Result<Self> {
    Self::read(project, library, Check::Open)
  }
  fn read(project: &Project, library: &mut Library, mode: Check) -> Result<Self> {
    let verify = mode != Check::Open;
    let mut book = Self::default();
    let root = &project.clips_dir;
    let mut matched = HashMap::new();
    let mut numbers = Numbers::project(project)?;
    for sequence in &project.sequences {
      let id = &sequence.sequence_id;
      let db = open(&sequence.file, false)?;
      if verify {
        let check: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        ensure!(
          check == "ok" && !db.prepare("PRAGMA foreign_key_check")?.exists([])?,
          "Failed document integrity check"
        );
      }
      resources::extract(&db, root)?;
      let (files, bytes, full) =
        resources::match_sources(&db, root, &project.source_dir, mode, &mut matched)?;
      resources::merge(&db, root, library, &matched)?;
      let mut history = History::load(
        &db,
        &sequence.file,
        root,
        numbers.remove(id).unwrap_or_default(),
      )?;
      let total = history.source_names.len();
      history.verification = json!({
        "mode":if mode==Check::Full{"full"}else{"quick"},
        "matched":files,"total":total,"bytes_read":bytes,"full_hashes":full,
        "status":if files==total{"verified"}else{"offline"}
      });
      for rev in &history.revisions {
        if verify || rev.version.is_some() || rev.revision == history.active().head {
          let mut edit = resources::thaw(&db, root, rev.revision)?;
          edit.parent_version = edit.parent_version.map(|n| history.numbers.display(n));
          ensure!(
            edit.sequence_id.as_ref() == Some(id),
            "Mismatched revision identity"
          );
          edit.resolve(&library.clips).map_err(anyhow::Error::msg)?;
          if let Some(scene) = &edit.effects.scene {
            scene.check_assets(root)?;
          }
          if let Some(version) = rev.version {
            ensure!(
              book
                .saved
                .insert(
                  version,
                  SavedEdit {
                    revision: rev.revision,
                    edit
                  }
                )
                .is_none(),
              "Duplicate saved version number in project"
            );
          }
        }
      }
      book.files.insert(id.clone(), history);
    }
    resources::link_candidates(&mut library.clips, &matched);
    book.linked = std::sync::Arc::new(matched);
    Ok(book)
  }

  pub(in crate::review) fn register_tracks(&self, tracks: &mut Vec<PathBuf>) {
    for edit in self
      .files
      .values()
      .map(|h| &h.current)
      .chain(self.saved.values().map(|saved| &saved.edit))
    {
      if let Some(music) = &edit.music
        && !tracks.contains(&music.path)
      {
        tracks.push(music.path.clone())
      }
    }
  }

  // Each imported mix is synchronized to its own saved cut, even when a
  // previous alternate has become a branch under another sequence.
  pub(in crate::review) fn mix_for(&self, id: &str, track: &Path) -> Option<&Edit> {
    self.saved.values().find_map(|saved| {
      let h = self.files.get(id)?;
      let edit = &saved.edit;
      (edit.sequence_id.as_deref() == Some(id)
        && edit
          .music
          .as_ref()
          .is_some_and(|m| m.solo && m.path == track)
        && h.info(saved.revision).is_ok_and(|r| r.actor == "legacy"))
      .then_some(edit)
    })
  }
  pub(in crate::review) fn displayed(
    &self,
    id: &str,
    preview: Option<u64>,
  ) -> Option<DisplayedRevision> {
    Some(self.files.get(id)?.displayed(preview))
  }

  pub(in crate::review) fn state(&self, id: &str) -> Value {
    self.files.get(id).map_or(Value::Null, History::summary)
  }
  pub(in crate::review) fn contains(&self, id: &str) -> bool {
    self.files.contains_key(id)
  }
  pub(in crate::review) fn dirty(&self, id: &str) -> bool {
    self.files.get(id).is_some_and(History::dirty)
  }
  pub(in crate::review) fn pinned(
    &self,
    root: &Path,
    id: &str,
    revision: Option<u64>,
  ) -> Result<crate::scene::Snapshot, String> {
    let h = self
      .files
      .get(id)
      .ok_or("Choose a sequence with a revision history.")?;
    let revision = revision.unwrap_or(h.active().head);
    let edit = h.read(root, revision).map_err(|e| e.to_string())?;
    let shots = edit
      .retained_shots()
      .map(|(clip_id, shot_id, range)| crate::scene::Shot {
        clip_id: clip_id.into(),
        shot_id: shot_id.into(),
        start_ms: range.start,
        end_ms: range.end,
      })
      .collect();
    let mut pin = crate::scene::Snapshot {
      content_id: String::new(),
      sequence_id: id.into(),
      revision,
      shots,
      effects: edit.effects,
    };
    pin.content_id = pin.fingerprint()?;
    Ok(pin)
  }

  pub(in crate::review) fn head_revision(&self, id: &str) -> Option<u64> {
    Some(self.files.get(id)?.active().head)
  }
  pub(super) fn parent(&self, id: &str, revision: u64) -> Option<u64> {
    self.files.get(id)?.info(revision).ok()?.parent
  }

  pub(super) fn revision_version(&self, id: &str, revision: u64) -> Result<Option<u64>, String> {
    let file = self
      .files
      .get(id)
      .ok_or("Open a timeline with embedded history.")?;
    Ok(file.info(revision).map_err(|e| e.to_string())?.version)
  }

  // Capture only the document identity and numbering on the UI thread.
  // Reading media attachments and the edit body belongs on the A/B worker.
  pub(super) fn comparison_reader(
    &self,
    id: &str,
    revision: u64,
  ) -> Result<impl FnOnce(&Path) -> Result<Edit, String> + use<>, String> {
    let h = self.files.get(id).ok_or("No sequence document.")?;
    h.info(revision).map_err(|e| e.to_string())?;
    let path = h.path.clone();
    let numbers = h.numbers.clone();
    let id = id.to_owned();
    Ok(move |root: &Path| {
      let edit = history::read_edit(&path, root, revision, &numbers)
        .map_err(|err| format!("Could not read r{revision}. {err}"))?;
      if edit.sequence_id.as_deref() != Some(&id) {
        return Err("This revision belongs to another sequence.".into());
      }
      edit.validate()?;
      if let Some(scene) = &edit.effects.scene {
        scene.check_assets(root).map_err(|e| e.to_string())?;
      }
      Ok(edit)
    })
  }

  pub(super) fn preceding_save(&self, id: &str, revision: u64) -> Option<u64> {
    let history = self.files.get(id)?;
    history.version(history.info(revision).ok()?.parent?)
  }
  pub(in crate::review) fn head(&self, id: &str) -> Option<(&Edit, Option<u64>)> {
    let h = self.files.get(id)?;
    Some((&h.current, h.version(h.active().checkpoint)))
  }
  pub(in crate::review) fn actor(&self) -> &'static str {
    if self.agent { "agent" } else { "human" }
  }
  pub(in crate::review) fn location(
    &self,
    id: &str,
    revision: Option<u64>,
  ) -> Option<(PathBuf, u64)> {
    let h = self.files.get(id)?;
    Some((h.path.clone(), revision.unwrap_or(h.active().head)))
  }
  pub(in crate::review) fn document_version(&self, id: Option<&str>, v: u64) -> u64 {
    id.and_then(|id| self.files.get(id))
      .map_or(v, |h| h.numbers.local(v))
  }
  pub(in crate::review) fn by_version(&self, version: u64) -> Option<u64> {
    Some(self.saved.get(&version)?.revision)
  }

  pub(super) fn saved_edit(&self, version: u64) -> Option<&Edit> {
    Some(&self.saved.get(&version)?.edit)
  }
}

impl Drafts {
  pub(in crate::review) fn from_book(book: Book) -> Self {
    let versions: Vec<_> = book.saved.keys().copied().collect();
    let mut drafts = Self::default();
    drafts.selected = versions.len().saturating_sub(1);
    drafts.versions = versions;
    for (&v, saved) in &book.saved {
      drafts.remember(v, &saved.edit);
    }
    drafts.book = book;
    drafts
  }
}
