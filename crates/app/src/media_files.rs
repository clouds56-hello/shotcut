//! A folder scan and its selection live outside both editing documents.
//! Capture the session and token together when a person commits an edit.
use anyhow::{Context, Result, ensure};
use gpui::UniformListScrollHandle;
use review_agent::{ImportItem, Session};
use review_core::{Id, Object, Project};
use review_media::{Link, LinkState, MediaReport, MediaRoot};
use review_store::{Actor, Status};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
  collections::BTreeSet,
  path::Path,
  sync::{
    Arc,
    mpsc::{self, Receiver, Sender, TryRecvError},
  },
  thread,
};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
  #[default]
  Issues,
  New,
  Linked,
}

pub enum Update {
  Panel,
  Checked(Vec<Id>),
}

#[derive(Default)]
pub struct Listing {
  pub report: MediaReport,
  pub issues: Vec<Id>,
  pub linked: Vec<Id>,
}

impl Listing {
  fn new(report: MediaReport, project: &Project) -> Self {
    let mut list = Self {
      report,
      ..Default::default()
    };
    for (id, link) in &list.report.sources {
      let items = if link.state.offline() {
        &mut list.issues
      } else {
        &mut list.linked
      };
      items.push(id.clone());
    }
    for ids in [&mut list.issues, &mut list.linked] {
      ids.sort_by_cached_key(|id| project.get(id).unwrap().name.to_lowercase());
    }
    list
  }

  fn matches_project(&self, p: &Project) -> bool {
    let mut count = 0;
    for (id, entry) in p.entries() {
      if let Object::Media(m) = &entry.object {
        count += 1;
        if !self
          .report
          .sources
          .get(id)
          .is_some_and(|s| s.path == m.path && s.saved == m.identity)
        {
          return false;
        }
      }
    }
    count == self.report.sources.len()
  }

  pub fn len(&self, group: Group) -> usize {
    match group {
      Group::Issues => self.issues.len(),
      Group::New => self.report.available.len(),
      Group::Linked => self.linked.len(),
    }
  }

  pub fn candidates(&self, id: &Id) -> &[String] {
    self
      .report
      .sources
      .get(id)
      .filter(|s| s.state.offline())
      .and_then(|s| s.saved.as_ref())
      .map_or(&[], |saved| self.report.matches(saved))
  }
}

enum Outcome {
  Scanned(Listing),
  Applied(Status, String),
}

struct Job {
  label: &'static str,
  result: Receiver<Result<Outcome>>,
  _alive: Sender<()>,
}

#[derive(Default)]
pub struct MediaFiles {
  pub open: bool,
  pub group: Group,
  pub folder: String,
  pub listing: Listing,
  pub scroll: UniformListScrollHandle,
  pub visible: std::ops::Range<usize>,
  pub selected: BTreeSet<String>,
  pub full: bool,
  pub error: Option<String>,
  pub notice: Option<String>,
  checked: bool,
  choose_group: bool,
  job: Option<Job>,
  waiting: Option<i64>,
}

impl MediaFiles {
  pub fn new(session: &Session) -> Self {
    let folder = session
      .media_root
      .as_deref()
      .and_then(Path::file_name)
      .unwrap_or_default()
      .to_string_lossy()
      .into_owned();
    Self {
      folder,
      ..Default::default()
    }
  }

  pub fn progress(&self) -> Option<&'static str> {
    self
      .job
      .as_ref()
      .map(|j| j.label)
      .or(self.waiting.map(|_| "Updating library…"))
  }

  pub fn link(&self, id: &Id) -> Option<&Link> {
    self.listing.report.sources.get(id)
  }

  pub fn status(&self) -> Value {
    json!({
      "open":self.open, "group": self.group, "progress":self.progress(),
      "checked":self.checked, "error":self.error, "notice":self.notice,
      "issues":self.listing.issues.len(), "linked":self.listing.linked.len(),
      "available":self.listing.report.available.len(), "selected":self.selected.len(),
      "full":self.full
    })
  }

  pub fn show(&mut self, group: Group) {
    self.group = group;
    self.choose_group = false;
    self.scroll = Default::default();
    self.visible = 0..0;
  }

  pub fn visible_files(&self) -> &[review_media::MediaFile] {
    if !self.open || self.group != Group::New {
      return &[];
    }
    let items = &self.listing.report.available;
    &items[self.visible.start.min(items.len())..self.visible.end.min(items.len())]
  }

  pub fn set_open(&mut self, open: bool) {
    if open && !self.open {
      self.choose_group = true;
    }
    self.open = open;
  }

  fn launch(
    &mut self,
    label: &'static str,
    task: impl FnOnce(Receiver<()>) -> Result<Outcome> + Send + 'static,
  ) -> Result<()> {
    ensure!(
      self.progress().is_none(),
      "A media operation is in progress"
    );
    let (send, result) = mpsc::sync_channel(1);
    let (alive, closed) = mpsc::channel();
    thread::Builder::new()
      .name("review-files".into())
      .spawn(move || {
        let _ = send.send(task(closed));
      })?;
    self.job = Some(Job {
      label,
      result,
      _alive: alive,
    });
    self.error = None;
    Ok(())
  }

  pub fn scan(&mut self, root: MediaRoot, project: Arc<Project>) -> Result<()> {
    if self.progress().is_some() {
      return Ok(());
    }
    self.launch("Checking files…", move |closed| {
      let report = root.report_while(&project, || {
        matches!(closed.try_recv(), Err(TryRecvError::Empty))
      })?;
      Ok(Outcome::Scanned(Listing::new(report, &project)))
    })
  }

  pub fn select(&mut self, path: String) {
    if self.progress().is_none() && !self.selected.remove(&path) {
      self.selected.insert(path);
    }
  }

  pub fn import(&mut self, session: Session, token: Uuid) -> Result<()> {
    ensure!(self.checked, "Refresh the file list first");
    ensure!(!self.selected.is_empty(), "Select files to import");
    let mut items = vec![];
    for path in &self.selected {
      let name = Path::new(path)
        .file_stem()
        .and_then(|n| n.to_str())
        .context("Invalid name")?;
      let id = format!("media-{}", Uuid::new_v4())
        .parse()
        .expect("valid media id");
      items.push(ImportItem {
        id,
        name: name.to_owned(),
        path: path.clone(),
      });
    }
    let full = self.full;
    self.notice = None;
    self.launch("Importing files…", move |_| {
      let status = session.import_media(Actor::Human, token, &items, full)?;
      let count = items.len();
      let msg = if count == 1 {
        "Imported one file".to_owned()
      } else {
        format!("Imported {count} files")
      };
      Ok(Outcome::Applied(status, msg))
    })
  }

  pub fn relink(&mut self, session: Session, token: Uuid, id: Id, path: String) -> Result<()> {
    ensure!(
      self.checked && self.listing.candidates(&id).contains(&path),
      "Choose a matching file before relinking"
    );
    let saved = self
      .link(&id)
      .and_then(|l| l.saved.as_ref())
      .context("No saved identity")?;
    let full = saved.sha256.is_some();
    self.notice = None;
    let (label, message) = if full {
      ("Checking full SHA-256…", "Relinked · Full SHA-256 matched")
    } else {
      ("Checking sample…", "Relinked · Sample matched")
    };
    self.launch(label, move |_| {
      let status = session.relink_media(Actor::Human, token, &id, path, full)?;
      Ok(Outcome::Applied(status, message.to_owned()))
    })
  }

  pub fn changed(&mut self, project: &Project, generation: i64) {
    if self.waiting != Some(generation) {
      self.notice = None;
    }
    if self.listing.matches_project(project) {
      return;
    }
    self.checked = false;
    self.listing = Default::default();
  }

  /// Wait for the same watcher that follows external edits. A completed
  /// worker must never install its own state over a newer transaction.
  pub fn poll(
    &mut self,
    project: &Arc<Project>,
    generation: i64,
    root: &MediaRoot,
  ) -> Option<Update> {
    let mut redraw = false;
    if let Some(job) = &self.job {
      let result = match job.result.try_recv() {
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("Media operation interrupted")),
        Ok(result) => result,
      };
      self.job = None;
      redraw = true;
      match result {
        Ok(Outcome::Scanned(list)) if list.matches_project(project) => {
          let mut affected = vec![];
          affected.extend(self.listing.issues.iter().cloned());
          affected.extend(list.issues.iter().cloned());
          self.selected.retain(|path| {
            list
              .report
              .available
              .binary_search_by(|f| f.path.cmp(path))
              .is_ok()
          });
          if self.choose_group {
            let group = [Group::Issues, Group::New, Group::Linked]
              .into_iter()
              .find(|&g| list.len(g) > 0)
              .unwrap_or(Group::New);
            self.show(group);
          }
          self.listing = list;
          self.checked = true;
          return Some(Update::Checked(affected));
        }
        Ok(Outcome::Scanned(_)) => self.checked = false,
        Ok(Outcome::Applied(status, notice)) => {
          self.waiting = Some(status.generation);
          self.selected.clear();
          self.notice = (generation <= status.generation).then_some(notice);
          self.checked = false;
        }
        Err(e) => self.error = Some(e.to_string()),
      }
    }
    if self.waiting.is_some_and(|target| generation >= target) {
      self.waiting = None;
      redraw = true;
    }
    if self.open && !self.checked && self.error.is_none() && self.progress().is_none() {
      if let Err(e) = self.scan(root.clone(), project.clone()) {
        self.error = Some(e.to_string());
      }
      redraw = true;
    }
    redraw.then_some(Update::Panel)
  }
}

pub fn state_name(state: LinkState) -> &'static str {
  match state {
    LinkState::Missing => "Missing",
    LinkState::Different => "Different content",
    LinkState::Unreadable => "Unreadable",
    LinkState::Unverified => "No saved digest",
    LinkState::Sample => "Sample matched",
  }
}
