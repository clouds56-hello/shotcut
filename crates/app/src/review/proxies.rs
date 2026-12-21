//! Independent preview jobs. Nothing here changes the selection, the
//! current edit or its transport. Only the worker receives host paths.
use super::{Model, Review};
use anyhow::{Result, ensure};
use review_agent::{LocalProxies, ProxyCoverage, ProxyProgress, ProxyStore};
use review_core::Id;
use serde_json::{Value, json};
use std::{
  sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
  },
  thread,
  time::Duration,
};
use uuid::Uuid;

struct Job {
  cancel: Arc<AtomicBool>,
  progress: Arc<Mutex<Option<ProxyProgress>>>,
  clearing: bool,
}

impl Drop for Job {
  fn drop(&mut self) {
    self.cancel.store(true, Ordering::Relaxed);
  }
}

struct Completion {
  id: Uuid,
  result: Result<String, String>,
  cancelled: bool,
}

enum Signal {
  Check,
  Finished(Completion),
}

struct Change {
  state: Result<LocalProxies>,
  done: Option<Completion>,
}

/// Independently watch the small index stamp. A slow or damaged cache
/// must never delay incoming changes to the working file.
fn listen(store: ProxyStore) -> Result<(Sender<Signal>, Receiver<Change>)> {
  let (wake, signals) = mpsc::channel();
  let (tx, rx) = mpsc::sync_channel(1);
  thread::Builder::new()
    .name("local previews".into())
    .spawn(move || {
      let mut prior = None;
      let mut done = None;
      let mut check = false;
      loop {
        let current = store.stamp();
        if check || current != prior || done.is_some() {
          let state = store.load();
          check = false;
          prior = current;
          if tx
            .send(Change {
              state,
              done: done.take(),
            })
            .is_err()
          {
            break;
          }
        }
        match signals.recv_timeout(Duration::from_millis(320)) {
          Ok(Signal::Finished(event)) => done = Some(event),
          Ok(Signal::Check) => check = true,
          Err(mpsc::RecvTimeoutError::Disconnected) => break,
          Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
      }
    })?;
  Ok((wake, rx))
}

pub struct Proxies {
  pub enabled: bool,
  pub local: LocalProxies,
  pub open: bool,
  pub target: Option<Id>,
  pub coverage: ProxyCoverage,
  token: Option<Uuid>,
  pub confirm_all: bool,
  pub browsing: bool,
  pub entries: Vec<Id>,
  pub scroll: gpui::UniformListScrollHandle,
  pub progress: Option<ProxyProgress>,
  pub error: Option<String>,
  pub message: Option<String>,
  pub read_error: Option<String>,
  task: Option<Job>,
  job: Option<Uuid>,
  phase: &'static str,
  ids: Vec<Id>,
  wake: Sender<Signal>,
  events: Receiver<Change>,
}

impl Proxies {
  pub(super) fn new(store: ProxyStore) -> Result<Self> {
    let (wake, events) = listen(store)?;
    Ok(Self {
      enabled: true,
      local: Default::default(),
      open: false,
      target: None,
      coverage: ProxyCoverage::NoVideo,
      token: None,
      confirm_all: false,
      browsing: false,
      entries: vec![],
      scroll: Default::default(),
      progress: None,
      error: None,
      message: None,
      read_error: None,
      task: None,
      job: None,
      phase: "idle",
      ids: vec![],
      wake,
      events,
    })
  }

  pub fn selection(&self, m: &Model) -> Option<Id> {
    match &m.source {
      Some(id) => (m.project.clip(id).is_ok() || m.project.shot(id).is_ok()).then(|| id.clone()),
      None => m.inspected_cut().map(|cut| cut.shot.clone()),
    }
  }

  pub fn browse(&mut self, enabled: bool) {
    self.confirm_all = false;
    self.browsing = enabled;
    self.scroll = Default::default();
    if enabled {
      self.refresh_entries();
      let _ = self.wake.send(Signal::Check);
    } else {
      self.entries.clear();
    }
  }

  fn refresh_entries(&mut self) {
    // Keep the order stable when an agent renames or removes a shot.
    self.entries = self.local.summary.selections.keys().cloned().collect();
  }

  pub fn busy(&self) -> bool {
    self.task.is_some()
  }
  pub fn clearing(&self) -> bool {
    self.task.as_ref().is_some_and(|task| task.clearing)
  }
  pub fn can_cancel(&self) -> bool {
    self
      .task
      .as_ref()
      .is_some_and(|t| !t.clearing && !t.cancel.load(Ordering::Relaxed))
  }

  pub fn job(&self) -> Option<Uuid> {
    self.job
  }
  pub fn show(&mut self, m: &Model) {
    self.open = true;
    self.browse(false);
    self.target = self.selection(m);
    self.coverage(m);
    let _ = self.wake.send(Signal::Check);
  }

  fn coverage(&mut self, m: &Model) {
    self.token = Some(m.status.token);
    self.coverage = match self
      .target
      .as_ref()
      .map(|id| self.local.summary.coverage(&m.project, id))
    {
      Some(Ok(coverage)) => coverage,
      _ => {
        self.target = None;
        ProxyCoverage::NoVideo
      }
    };
  }

  pub fn close(&mut self) {
    self.target = None;
    self.open = false;
    self.browse(false);
  }

  pub fn status(&self, m: &Model) -> Value {
    let summary = &self.local.summary;
    json!({
      "interrupted":summary.interrupted, "interrupted_bytes":summary.interrupted_bytes,
      "enabled": self.enabled, "generation": summary.generation,
      "selection": self.selection(m), "pieces": summary.pieces.len(), "bytes": summary.bytes,
      "job": self.job, "phase": self.phase, "busy": self.busy(), "ids": self.ids,
      "progress": self.progress, "message": self.message, "error": self.error,
      "read_error": self.read_error, "open": self.open, "target": self.target,
      "browsing": self.browsing,"selections":summary.selections.len(), "confirm_all": self.confirm_all, "coverage": self.open.then_some(self.coverage)
    })
  }

  fn start(
    &mut self,
    ids: Vec<Id>,
    clearing: bool,
    run: impl FnOnce(&AtomicBool, &Mutex<Option<ProxyProgress>>) -> Result<String> + Send + 'static,
  ) -> Result<Uuid> {
    ensure!(!self.busy(), "Another local preview job is in progress");
    ensure!(clearing || !ids.is_empty(), "Select a clip or shot");
    let id = Uuid::new_v4();
    let cancel = Arc::new(AtomicBool::new(false));
    let progress = Arc::new(Mutex::new(None));
    let task = Job {
      cancel: cancel.clone(),
      progress: progress.clone(),
      clearing,
    };
    let wake = self.wake.clone();
    thread::Builder::new()
      .name("prepare selected video".into())
      .spawn(move || {
        let result =
          std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&cancel, &progress)))
            .unwrap_or_else(|_| Err(anyhow::anyhow!("Local preview worker stopped")))
            .map_err(|e| format!("{e:#}"));
        let cancelled = result.is_err() && cancel.load(Ordering::Relaxed);
        let _ = wake.send(Signal::Finished(Completion {
          id,
          result,
          cancelled,
        }));
      })?;
    self.phase = if clearing { "clearing" } else { "preparing" };
    self.task = Some(task);
    self.job = Some(id);
    self.ids = ids;
    self.progress = None;
    self.message = None;
    self.error = None;
    self.confirm_all = false;
    Ok(id)
  }

  pub fn cancel(&mut self, id: Uuid) -> Result<()> {
    ensure!(
      self.can_cancel() && self.job == Some(id),
      "This preview job is no longer running"
    );
    if let Some(task) = &self.task {
      task.cancel.store(true, Ordering::Relaxed);
    }
    self.phase = "cancelling";
    Ok(())
  }
}

impl Review {
  fn refresh_proxy_inputs(&mut self) {
    let files = if self.proxies.enabled {
      self.proxies.local.files.clone()
    } else {
      Default::default()
    };
    self
      .preview
      .use_proxies(&self.model, self.transport.playing(), files);
    self.thumbnails(None);
  }

  pub(super) fn set_proxies(&mut self, enabled: bool) {
    if self.proxies.enabled != enabled {
      self.proxies.enabled = enabled;
      self.refresh_proxy_inputs();
    }
  }

  pub(super) fn prepare_selected(&mut self, token: Uuid, ids: Vec<Id>) -> Result<Uuid> {
    ensure!(
      self.model.status.token == token,
      "Selection changed. Choose the clips or shots again."
    );
    for id in &ids {
      ensure!(
        self.model.project.clip(id).is_ok() || self.model.project.shot(id).is_ok(),
        "Select a clip or shot"
      );
    }
    let session = self.active_session()?;
    self
      .proxies
      .start(ids.clone(), false, move |cancel, latest| {
        let result = session.prepare_proxies(token, &ids, |update| {
          if let Ok(mut state) = latest.lock() {
            *state = Some(update);
          }
          !cancel.load(Ordering::Relaxed)
        })?;
        let plan = result.plan;
        if !plan.skipped.is_empty() {
          let skipped = plan.skipped.len();
          let reason = plan.skipped.into_values().next().unwrap();
          return Ok(format!("{skipped} skipped · {reason}"));
        }
        if plan.tasks.is_empty() {
          return Ok("No video in the selected range".into());
        }
        let frames = plan.tasks.iter().filter(|p| !p.reuse).count();
        Ok(if frames == 0 {
          "Reused existing previews".into()
        } else {
          "Previews ready".into()
        })
      })
  }

  pub(super) fn discard_interrupted(&mut self, generation: Uuid, jobs: Vec<Uuid>) -> Result<Uuid> {
    ensure!(!jobs.is_empty(), "Select an interrupted job");
    let store = self
      .active_session()?
      .proxy_store(self.model.status.project);
    self.proxies.start(vec![], true, move |_, _| {
      store.reclaim(generation, &jobs)?;
      Ok("Removed interrupted work".into())
    })
  }
  pub(super) fn clear_selected(&mut self, generation: Uuid, ids: Vec<Id>) -> Result<Uuid> {
    ensure!(!ids.is_empty(), "Select a clip or shot");
    let store = self
      .active_session()?
      .proxy_store(self.model.status.project);
    self.proxies.start(ids.clone(), true, move |_, _| {
      let report = store.clear(generation, &ids)?;
      let retained = report.shared_kept > 0;
      let message = if report.removed_bytes == 0 {
        if retained {
          "Selection removed · Shared video kept".into()
        } else {
          "Removed missing previews".into()
        }
      } else {
        let size = crate::ui::byte_count(report.removed_bytes);
        if retained {
          format!("Released {size} · Shared video kept")
        } else {
          format!("Released {size}")
        }
      };
      Ok(message)
    })
  }

  pub(super) fn poll_proxies(&mut self) -> bool {
    let p = &mut self.proxies;
    let mut changed = false;
    let mut refresh = false;
    if let Some(task) = &p.task
      && let Ok(mut latest) = task.progress.try_lock()
      && let Some(progress) = latest.take()
    {
      p.progress = Some(progress);
      changed = p.open;
    }
    while let Ok(change) = p.events.try_recv() {
      changed = true;
      {
        let previous = p.local.summary.generation;
        let local = match change.state {
          Ok(local) => {
            p.read_error = None;
            local
          }
          Err(e) => {
            p.read_error = Some(format!("Cannot read local previews · {e}"));
            Default::default()
          }
        };
        refresh |= p.enabled && !p.local.same_inputs(&local);
        p.local = local;
        if p.browsing {
          p.refresh_entries();
        }
        if p.open {
          p.coverage(&self.model);
        }
        if previous != p.local.summary.generation {
          p.confirm_all = false;
          p.message = None;
          p.error = None;
        }
      }
      if let Some(done) = change.done
        && p.job == Some(done.id)
      {
        p.task = None;
        p.progress = None;
        match done.result {
          Ok(message) => {
            p.message = Some(message);
            p.phase = "done";
          }
          Err(_) if done.cancelled => {
            p.message = Some("Preparation cancelled".into());
            p.phase = "cancelled";
          }
          Err(e) => {
            p.error = Some(e);
            p.phase = "failed";
          }
        }
      }
    }
    if p.open && p.token != Some(self.model.status.token) {
      p.confirm_all = false;
      p.coverage(&self.model);
      changed = true;
    }
    if refresh {
      self.refresh_proxy_inputs();
    }
    changed
  }
}
