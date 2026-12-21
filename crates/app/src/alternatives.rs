//! A comparison reads one checked snapshot. It never opens an editing
//! session or follows another file's clock, media root or future changes.
use crate::model::{Reference, ReferenceSource};
use anyhow::{Context, Result, ensure};
use review_store::{Status, WorkingCopy};
use serde::Serialize;
use std::{
  fs,
  path::{Path, PathBuf},
  sync::mpsc::{self, Receiver, TryRecvError},
  thread,
};
use uuid::Uuid;

#[derive(Clone, Serialize)]
pub struct Alternative {
  pub name: String,
  pub status: Status,
}

pub struct Alternatives {
  active: PathBuf,
  project: Uuid,
  pub files: Vec<Alternative>,
  pub error: Option<String>,
  pending: Option<Receiver<Result<Loaded>>>,
}

enum Loaded {
  List(Vec<Alternative>),
  Snapshot(Reference),
}

pub enum Update {
  Files,
  Compare(Reference),
}

fn list(active: &Path, project: Uuid) -> Result<Vec<Alternative>> {
  let dir = active.parent().context("Missing working directory")?;
  let mut files = fs::read_dir(dir)?
    .flatten()
    .filter_map(|entry| {
      let path = entry.path();
      if path == active
        || !path.extension()?.eq_ignore_ascii_case("changes")
        || !entry.file_type().ok()?.is_file()
      {
        return None;
      }
      let name = entry.file_name().into_string().ok()?;
      let status = WorkingCopy::open(path).ok()?.status().ok()?;
      (status.project == project).then_some(Alternative { name, status })
    })
    .collect::<Vec<_>>();
  files.sort_by(|a, b| a.name.cmp(&b.name));
  Ok(files)
}

pub(crate) fn open_snapshot(active: &Path, name: String, status: Status) -> Result<Reference> {
  let file = Path::new(&name);
  ensure!(
    file.file_name().is_some_and(|n| n == file.as_os_str())
      && file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("changes")),
    "Expected a sibling working file"
  );
  let path = active.with_file_name(&name);
  ensure!(
    path != active && path.symlink_metadata()?.is_file(),
    "Choose a regular working file"
  );
  let snapshot = WorkingCopy::open(&path)?.state()?;
  ensure!(
    snapshot.status == status,
    "This working file changed. Refresh the list to compare its latest edits."
  );
  Ok(Reference {
    source: ReferenceSource::Working { name, status },
    project: snapshot.project.into(),
  })
}

impl Alternatives {
  pub fn new(active: PathBuf, project: Uuid) -> Self {
    Self {
      active,
      project,
      files: vec![],
      error: None,
      pending: None,
    }
  }

  pub fn active_name(&self) -> String {
    self
      .active
      .file_name()
      .unwrap_or_default()
      .to_string_lossy()
      .into_owned()
  }

  pub fn busy(&self) -> bool {
    self.pending.is_some()
  }

  fn run(&mut self, task: impl FnOnce() -> Result<Loaded> + Send + 'static) {
    self.error = None;
    let (tx, rx) = mpsc::sync_channel(1);
    match thread::Builder::new()
      .name("review-alternatives".into())
      .spawn(move || {
        let _ = tx.send(task());
      }) {
      Ok(_) => self.pending = Some(rx),
      Err(e) => self.error = Some(e.to_string()),
    }
  }

  pub fn scan(&mut self) {
    if self.busy() {
      return;
    }
    let active = self.active.clone();
    let project = self.project;
    self.run(move || list(&active, project).map(Loaded::List));
  }

  pub fn select(&mut self, token: Uuid) -> Result<()> {
    ensure!(!self.busy(), "Working files are still loading");
    let file = self
      .files
      .iter()
      .find(|f| f.status.token == token)
      .context("Refresh the working file list before comparing")?
      .clone();
    let active = self.active.clone();
    self.run(move || open_snapshot(&active, file.name, file.status).map(Loaded::Snapshot));
    Ok(())
  }

  pub fn cancel(&mut self) {
    self.pending = None;
    self.error = None;
  }

  /// Dropping or replacing the receiver retires requests from a previous
  /// document or comparison without blocking the presentation thread.
  pub fn poll(&mut self) -> Option<Update> {
    let response = match self.pending.as_ref()?.try_recv() {
      Err(TryRecvError::Empty) => return None,
      Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("Could not read working files")),
      Ok(result) => result,
    };
    self.pending = None;
    match response {
      Ok(Loaded::List(files)) => self.files = files,
      Ok(Loaded::Snapshot(reference)) => return Some(Update::Compare(reference)),
      Err(error) => self.error = Some(format!("{error:#}")),
    }
    Some(Update::Files)
  }
}
