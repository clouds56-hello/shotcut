//! A folder scan and its selection live outside both editing documents.
//! Capture the session and token together when a person commits an edit.
use anyhow::{Context, Result, ensure};
use gpui::UniformListScrollHandle;
use review_agent::{ImportItem, MediaWrite, Session};
use review_core::{Id, Object, Project, SearchTerms, SearchText};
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
mod progress;
mod renders;
use progress::ImportWatch;
pub use progress::{Phase, Progress};
pub use renders::RenderChoice;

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
  paths: Vec<SearchText>,
  folders: std::collections::BTreeMap<Id, String>,
  available: Vec<usize>,
}

impl Listing {
  fn new(report: MediaReport, project: &Project, root: &MediaRoot) -> Self {
    let folders = report
      .sources
      .values()
      .filter_map(|link| {
        let id = link.folder.as_ref()?;
        Some((id.clone(), root.folder_label(id)?.to_owned()))
      })
      .collect();
    let paths = report
      .available
      .iter()
      .map(|file| match root.folder_id() {
        Some(id) => SearchText::new(&format!(
          "{id}/{}\n{}/{}",
          file.path,
          root.folder_label(id).unwrap_or_default(),
          file.path
        )),
        None => SearchText::new(&file.path),
      })
      .collect();
    let mut list = Self {
      report,
      paths,
      folders,
      ..Default::default()
    };
    list.filter(project, "");
    list
  }

  fn filter(&mut self, project: &Project, query: &str) {
    let terms = SearchTerms::new(query);
    self.available.clear();
    self.available.extend(
      self
        .paths
        .iter()
        .enumerate()
        .filter_map(|(i, p)| terms.matches(p).then_some(i)),
    );
    self.issues.clear();
    self.linked.clear();
    for (id, link) in &self.report.sources {
      let Ok(entry) = project.get(id) else { continue };
      if !terms.is_empty() {
        let path = &link.path;
        let name = &entry.name;
        let origin = link
          .folder
          .as_ref()
          .map(|folder| {
            let label = self.folders.get(folder).map_or("", String::as_str);
            format!("{folder}/{path}\n{label}/{path}")
          })
          .unwrap_or_default();
        let failed = link.failed_member.as_deref().unwrap_or_default();
        if !terms.matches(&SearchText::new(&format!(
          "{id}\n{name}\n{path}\n{origin}\n{failed}"
        ))) {
          continue;
        }
      }
      let items = if link.state.offline() {
        &mut self.issues
      } else {
        &mut self.linked
      };
      items.push(id.clone());
    }
    for ids in [&mut self.issues, &mut self.linked] {
      ids.sort_by_cached_key(|id| {
        (
          project.get(id).unwrap().name.to_lowercase(),
          self.report.sources[id]
            .folder
            .as_ref()
            .and_then(|id| self.folders.get(id))
            .cloned(),
          self.report.sources[id].path.clone(),
        )
      });
    }
  }

  pub fn file(&self, index: usize) -> &review_media::MediaFile {
    &self.report.available[self.available[index]]
  }

  fn offline(&self) -> impl Iterator<Item = Id> + '_ {
    self
      .report
      .sources
      .iter()
      .filter(|(_, link)| link.state.offline())
      .map(|(id, _)| id.clone())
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
          .is_some_and(|s| s.path == m.path && s.folder == m.folder && s.saved == m.identity)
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
      Group::New => self.available.len(),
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
  scanning: bool,
  import: Option<ImportWatch>,
}

#[derive(Default)]
pub struct MediaFiles {
  pub open: bool,
  pub group: Group,
  pub folder: String,
  pub folder_id: Option<Id>,
  pub query: String,
  bookmark: Option<(Group, UniformListScrollHandle)>,
  pub listing: Listing,
  pub scroll: UniformListScrollHandle,
  pub visible: std::ops::Range<usize>,
  pub selected: BTreeSet<(Option<Id>, String)>,
  pub full: bool,
  pub render: Option<RenderChoice>,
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

  pub fn editing(&self) -> bool {
    self.waiting.is_some() || self.job.as_ref().is_some_and(|j| !j.scanning)
  }

  pub fn progress(&self) -> Option<&'static str> {
    self
      .job
      .as_ref()
      .map(|j| j.label)
      .or(self.waiting.map(|_| "Updating library…"))
  }

  pub fn import_progress(&self) -> Option<Progress> {
    Some(self.job.as_ref()?.import.as_ref()?.status())
  }

  pub fn stop_import(&self) {
    if let Some(meter) = self.job.as_ref().and_then(|job| job.import.as_ref()) {
      meter.cancel();
    }
  }

  pub fn link(&self, id: &Id) -> Option<&Link> {
    self.listing.report.sources.get(id)
  }

  pub fn status(&self) -> Value {
    json!({
      "open":self.open, "folder":self.folder_id,"group": self.group, "progress":self.progress(),
      "checked":self.checked, "error":self.error, "notice":self.notice,
      "folder_problem":self.listing.report.folder_problem, "issues":self.listing.issues.len(), "linked":self.listing.linked.len(),
      "available":self.listing.len(Group::New), "selected":self.selected.len(),
      "query":self.query, "matches":self.listing.len(self.group), "outside_filter":self.outside_filter(),
      "import_progress":self.import_progress(),
      "full":self.full,"png_runs":self.listing.report.frame_runs.len(),"render":self.render
    })
  }

  pub fn show(&mut self, group: Group) {
    self.group = group;
    self.choose_group = false;
    self.scroll = Default::default();
    self.visible = 0..0;
  }

  pub fn search(&mut self, project: &Project, query: String) {
    if self.query == query {
      return;
    }
    if self.query.is_empty() {
      self.bookmark = Some((self.group, std::mem::take(&mut self.scroll)));
    }
    self.query = query;
    self.visible = 0..0;
    self.scroll = Default::default();
    if self.query.is_empty()
      && let Some((group, scroll)) = self.bookmark.take()
      && group == self.group
    {
      self.scroll = scroll;
    }
    self.listing.filter(project, &self.query);
  }

  pub fn visible_files(&self, show: bool) -> impl Iterator<Item = &str> + Clone {
    let items = &self.listing.available;
    let range = if show && self.open && self.group == Group::New {
      self.visible.start.min(items.len())..self.visible.end.min(items.len())
    } else {
      0..0
    };
    items[range]
      .iter()
      .map(|&i| self.listing.report.available[i].path.as_str())
  }

  pub fn outside_filter(&self) -> usize {
    self
      .selected
      .iter()
      .filter(|(folder, path)| {
        if folder != &self.folder_id {
          return true;
        }
        if self.query.is_empty() {
          return false;
        }
        self
          .listing
          .available
          .binary_search_by(|&i| self.listing.report.available[i].path.cmp(path))
          .is_err()
      })
      .count()
  }

  pub fn toggle_matches(&mut self) {
    if self.progress().is_some() {
      return;
    }
    let paths = self.listing.available.iter().map(|&i| {
      (
        self.folder_id.clone(),
        self.listing.report.available[i].path.clone(),
      )
    });
    if paths.clone().all(|p| self.selected.contains(&p)) {
      for path in paths {
        self.selected.remove(&path);
      }
    } else {
      self.selected.extend(paths);
    }
    self.changed_selection();
  }

  pub fn folders_changed(
    &mut self,
    previous: &review_agent::Folders,
    updated: &review_agent::Folders,
  ) {
    self.selected.retain(|(folder, _)| {
      folder
        .as_ref()
        .is_none_or(|id| previous.directory(id) == updated.directory(id))
    });
    self.invalidate();
    self.refreshed_selection();
    if self
      .folder_id
      .as_ref()
      .is_some_and(|id| updated.directory(id).is_none())
    {
      self.folder_id = None;
      self.choose_group = true;
    }
  }

  fn invalidate(&mut self) {
    if self.job.as_ref().is_some_and(|job| job.scanning) {
      self.job = None;
    }
    self.checked = false;
    self.listing = Listing::default();
    self.error = None;
    self.notice = None;
    self.visible = 0..0;
  }

  pub fn browse(&mut self, folder: Option<Id>, paths: Vec<String>) {
    self.invalidate();
    self.open = true;
    self.folder_id = folder.clone();
    self.query.clear();
    self.bookmark = None;
    self.show(Group::New);
    self
      .selected
      .extend(paths.into_iter().map(|path| (folder.clone(), path)));
    self.changed_selection();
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
    scanning: bool,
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
      scanning,
      import: None,
    });
    self.error = None;
    Ok(())
  }

  pub fn scan(&mut self, root: MediaRoot, project: Arc<Project>) -> Result<()> {
    if self.progress().is_some() {
      return Ok(());
    }
    let root = root.select(self.folder_id.as_ref());
    self.launch("Checking files…", true, move |closed| {
      let report = root.report_while(&project, || {
        matches!(closed.try_recv(), Err(TryRecvError::Empty))
      })?;
      Ok(Outcome::Scanned(Listing::new(report, &project, &root)))
    })
  }

  pub fn select(&mut self, path: String) {
    let path = (self.folder_id.clone(), path);
    if self.progress().is_some() {
      return;
    }
    if !self.selected.remove(&path) {
      self.selected.insert(path);
    }
    self.changed_selection();
  }

  pub fn import(&mut self, session: Session, token: Uuid, generation: Uuid) -> Result<()> {
    ensure!(self.checked, "Refresh the file list first");
    ensure!(!self.selected.is_empty(), "Select files to import");
    let mut items = vec![];
    if let Some(render) = self.selected_render()? {
      items.push(render);
    } else {
      for (folder, path) in &self.selected {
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
          folder: folder.clone(),
          frames: None,
        });
      }
    }
    let full = self.full;
    self.notice = None;
    let progress = ImportWatch::new(ImportItem::file_count(&items)?);
    let watch = progress.clone();
    self.launch("Importing files…", false, move |closed| {
      let status = session.import_media_while(
        MediaWrite {
          actor: Actor::Human,
          token,
          folder_generation: Some(generation),
          full,
        },
        &items,
        |event| matches!(closed.try_recv(), Err(TryRecvError::Empty)) && watch.accept(event),
      )?;
      let count = items.len();
      let msg = if let Some(range) = items.first().and_then(|item| item.frames) {
        format!("Imported one render · {} frames", range.count)
      } else if count == 1 {
        "Imported one file".to_owned()
      } else {
        format!("Imported {count} files")
      };
      Ok(Outcome::Applied(status, msg))
    })?;
    self.job.as_mut().expect("launched import").import = Some(progress);
    Ok(())
  }

  pub fn relink(
    &mut self,
    session: Session,
    token: Uuid,
    generation: Uuid,
    id: Id,
    path: String,
  ) -> Result<()> {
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
    let folder = self.folder_id.clone();
    self.launch(label, false, move |_| {
      let status = session.relink_media(
        MediaWrite {
          actor: Actor::Human,
          token,
          folder_generation: Some(generation),
          full,
        },
        &id,
        folder,
        path,
      )?;
      Ok(Outcome::Applied(status, message.to_owned()))
    })
  }

  pub fn changed(&mut self, project: &Project, generation: i64) {
    if self.waiting != Some(generation) {
      self.notice = None;
    }
    if self.listing.matches_project(project) {
      self.listing.filter(project, &self.query);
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
    if let Some(job) = self.job.as_mut() {
      let result = match job.result.try_recv() {
        Err(TryRecvError::Empty) => {
          return job
            .import
            .as_mut()
            .is_some_and(ImportWatch::changed)
            .then_some(Update::Panel);
        }
        Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("Media operation interrupted")),
        Ok(result) => result,
      };
      let stopped = job
        .import
        .as_ref()
        .is_some_and(|watch| watch.status().phase == Phase::Stopping);
      self.job = None;
      redraw = true;
      match result {
        Ok(Outcome::Scanned(mut list)) if list.matches_project(project) => {
          list.filter(project, &self.query);
          let mut affected = vec![];
          affected.extend(self.listing.offline());
          affected.extend(list.offline());
          self.selected.retain(|(folder, path)| {
            if *folder != self.folder_id {
              return true;
            }
            list
              .report
              .available
              .binary_search_by(|f| f.path.cmp(path))
              .is_ok()
          });
          self.refreshed_selection();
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
          self.clear_selection();
          self.notice = (generation <= status.generation).then_some(notice);
          self.checked = false;
        }
        Err(_) if stopped => self.notice = Some("Import cancelled. Selection kept.".into()),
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
    LinkState::Full => "Full digest matched",
  }
}
