//! Publish working changes to the viewer in the same order as their
//! prerequisites. A new base and its revision list form one message.
use anyhow::Result;
use review_store::{History, HistoryInfo, Snapshot, Status, WorkingCopy};
use std::{
  sync::mpsc,
  thread,
  time::{Duration, Instant, SystemTime},
};
use uuid::Uuid;

pub enum Arrival {
  Locations(Result<review_agent::Folders>),
  Working(Result<Snapshot>),
  History {
    info: Option<HistoryInfo>,
    working: Option<Box<Snapshot>>,
  },
}
pub struct Watcher {
  pub arrivals: mpsc::Receiver<Arrival>,
  _stop: mpsc::Sender<()>,
}

/// Poll metadata as well as the working file. Other working copies can
/// publish or add checkpoints without changing the local working token.
struct Revisions {
  last: Option<Option<HistoryInfo>>,
  stamp: Option<SystemTime>,
  checked: Instant,
  read: Instant,
}

impl Revisions {
  fn new() -> Self {
    let now = Instant::now();
    Self {
      last: None,
      stamp: None,
      checked: now,
      read: now,
    }
  }

  fn poll(&mut self, h: &History, force: bool, working: Option<Box<Snapshot>>) -> Option<Arrival> {
    let required = force || self.last.is_none() || working.is_some();
    if !required && self.checked.elapsed() < Duration::from_millis(600) {
      return None;
    }
    self.checked = Instant::now();
    let modified = h.modified().ok();
    if !required && self.stamp == modified && self.read.elapsed() < Duration::from_secs(15) {
      return None;
    }
    self.read = self.checked;
    let info = h.info().ok();
    self.stamp = if info.is_some() { modified } else { None };
    if working.is_none() && self.last.as_ref() == Some(&info) {
      return None;
    }
    self.last = Some(info.clone());
    Some(Arrival::History { info, working })
  }
}

pub fn watch(
  work: WorkingCopy,
  history: Option<History>,
  initial: &Status,
  store: review_agent::FolderStore,
  mut locations: Uuid,
) -> Result<Watcher> {
  let (stop, quit) = mpsc::channel();
  let (tx, rx) = mpsc::sync_channel(1);
  let (mut token, mut base) = (initial.token, initial.base);
  thread::Builder::new()
    .name("working file changes".into())
    .spawn(move || {
      let mut previous_error = false;
      let mut revisions = Revisions::new();
      let mut folder_check = Instant::now();
      let mut folder_failed = false;
      while let Err(mpsc::RecvTimeoutError::Timeout) = quit.recv_timeout(Duration::from_millis(120))
      {
        let mut new_base = None;
        let mut refresh = false;
        let status = work.status();
        if previous_error || !status.as_ref().is_ok_and(|s| s.token == token) {
          match status.and_then(|_| work.state()) {
            Ok(state) => {
              previous_error = false;
              refresh = true;
              token = state.status.token;
              // One poll may have skipped a publication and several edits.
              // The loaded base accounts for every write through this token.
              if history.is_some() && base != state.status.base {
                base = state.status.base;
                new_base = Some(Box::new(state));
              } else if tx.send(Arrival::Working(Ok(state))).is_err() {
                break;
              }
            }
            Err(error) => {
              if !previous_error && tx.send(Arrival::Working(Err(error.into()))).is_err() {
                break;
              }
              previous_error = true;
            }
          }
        }
        if let Some(h) = &history
          && let Some(change) = revisions.poll(h, refresh, new_base)
          && tx.send(change).is_err()
        {
          break;
        }
        if folder_check.elapsed() >= Duration::from_millis(480) {
          folder_check = Instant::now();
          let update = store.load();
          let changed = match &update {
            Ok(new) => new.generation != locations || folder_failed,
            Err(_) => !folder_failed,
          };
          if changed {
            folder_failed = update.is_err();
            if let Ok(new) = &update {
              locations = new.generation;
            }
            if tx.send(Arrival::Locations(update)).is_err() {
              break;
            }
          }
        }
      }
    })?;
  Ok(Watcher {
    arrivals: rx,
    _stop: stop,
  })
}

#[cfg(test)]
mod tests;
