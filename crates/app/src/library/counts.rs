//! At most one graph walk for the project and one for the current sequence.
//! Repeated changes while the worker runs coalesce into one fresh walk.
use crate::{job::Job, model::Model};
use review_core::{Id, SourceUses};

#[derive(Default)]
struct Walk {
  running: Option<Job<SourceUses>>,
  expired: bool,
  last: Option<Result<SourceUses, String>>,
}

impl Walk {
  fn invalidate(&mut self) {
    self.last = None;
    self.expired = self.running.is_some();
  }

  fn poll(&mut self, m: &Model, sequence: Option<&Id>, needed: bool) -> bool {
    let mut changed = false;
    if let Some(result) = Job::take(&mut self.running)
      && !self.expired
    {
      self.last = Some(result.map_err(|e| e.to_string()));
      changed = needed;
    }
    if needed && self.last.is_none() && self.running.is_none() {
      let graph = m.project.clone();
      let selected = sequence.cloned();
      self.expired = false;
      self.running = Some(Job::start(move || {
        Ok(graph.source_uses(selected.as_ref())?)
      }));
    }
    changed
  }
}

#[derive(Default)]
pub(super) struct Counts {
  project: Walk,
  sequence: Walk,
  current: Option<Id>,
}

impl Counts {
  pub fn invalidate(&mut self) {
    self.project.invalidate();
    self.sequence.invalidate();
  }
  /// Report project and sequence changes independently. Optional row
  /// annotations must never cause an unrelated list to be filtered again.
  pub fn poll(&mut self, m: &Model) -> (bool, bool) {
    let changed = self.current != m.sequence;
    if changed {
      self.current.clone_from(&m.sequence);
      self.sequence.invalidate();
    }
    let global = self.project.poll(m, None, true);
    let local = self
      .sequence
      .poll(m, self.current.as_ref(), self.current.is_some());
    (global, local || changed)
  }
  pub fn get(&self, single: bool) -> Result<Option<&SourceUses>, &str> {
    let walk = if single {
      if self.current.is_none() {
        return Err("Choose a sequence to count its uses.");
      }
      &self.sequence
    } else {
      &self.project
    };
    walk
      .last
      .as_ref()
      .map(|r| r.as_ref().map_err(String::as_str))
      .transpose()
  }
}
