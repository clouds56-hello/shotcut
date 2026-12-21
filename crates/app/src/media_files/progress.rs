//! One shared decision at the boundary between checking and writing.
//! Once the writer has permission to commit, cancellation is unavailable.
use review_agent::ImportStep;
use serde::Serialize;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
  Checking,
  Stopping,
  Writing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Progress {
  pub phase: Phase,
  pub checked: usize,
  pub total: usize,
}

#[derive(Clone)]
pub(super) struct ImportWatch {
  state: Arc<Mutex<Progress>>,
  shown: Progress,
}

impl ImportWatch {
  pub(super) fn new(total: usize) -> Self {
    let shown = Progress {
      phase: Phase::Checking,
      checked: 0,
      total,
    };
    Self {
      state: Arc::new(Mutex::new(shown)),
      shown,
    }
  }

  pub(super) fn status(&self) -> Progress {
    *self.state.lock().unwrap()
  }

  pub(super) fn changed(&mut self) -> bool {
    let updated = self.status();
    let changed = updated != self.shown;
    self.shown = updated;
    changed
  }

  pub(super) fn accept(&self, step: ImportStep) -> bool {
    let mut state = self.state.lock().unwrap();
    if state.phase != Phase::Checking {
      return false;
    }
    match step {
      ImportStep::Checking(n) => state.checked = n,
      ImportStep::Commit => {
        state.phase = Phase::Writing;
        state.checked = state.total;
      }
    }
    true
  }

  pub(super) fn cancel(&self) {
    let mut state = self.state.lock().unwrap();
    if state.phase == Phase::Checking {
      state.phase = Phase::Stopping;
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn cancellation_and_commit_are_mutually_exclusive() {
    let mut monitor = ImportWatch::new(800);
    let worker = monitor.clone();
    assert!(worker.accept(ImportStep::Checking(70)));
    assert!(monitor.changed());
    assert!(!monitor.changed());
    monitor.cancel();
    assert!(!worker.accept(ImportStep::Checking(71)));
    assert!(!worker.accept(ImportStep::Commit));
    assert_eq!(monitor.status().phase, Phase::Stopping);
    let monitor = ImportWatch::new(20);
    let worker = monitor.clone();
    assert!(worker.accept(ImportStep::Commit));
    monitor.cancel();
    assert_eq!(monitor.status().phase, Phase::Writing);
    assert_eq!(monitor.status().checked, 20);
  }
}
