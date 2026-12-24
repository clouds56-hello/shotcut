//! One cancellable reader of an immutable project. A stale worker must
//! release its snapshot before another scan can start.
use crate::{job::Job, model::Model};
use review_core::Project;
use std::sync::{
  Arc, Weak,
  atomic::{AtomicBool, Ordering},
};

struct Target<K> {
  project: Weak<Project>,
  key: K,
  cancel: Arc<AtomicBool>,
}

impl<K> Drop for Target<K> {
  fn drop(&mut self) {
    self.cancel.store(true, Ordering::Release);
  }
}

pub(super) struct Scan<K, R> {
  target: Option<Target<K>>,
  worker: Option<Job<R>>,
  result: Option<Result<R, String>>,
}

impl<K, R> Default for Scan<K, R> {
  fn default() -> Self {
    Self {
      target: None,
      worker: None,
      result: None,
    }
  }
}

impl<K: Eq, R: Send + 'static> Scan<K, R> {
  fn selected(&self, m: &Model, key: Option<&K>) -> bool {
    self.target.as_ref().is_some_and(|target| {
      Some(&target.key) == key && target.project.as_ptr() == Arc::as_ptr(&m.project)
    })
  }

  pub(super) fn poll(
    &mut self,
    m: &Model,
    key: Option<K>,
    start: impl FnOnce(&K, Arc<Project>, Arc<AtomicBool>) -> Job<R>,
  ) -> bool {
    if self.target.is_some() && !self.selected(m, key.as_ref()) {
      self.target = None;
      self.result = None;
    }
    if let Some(out) = Job::take(&mut self.worker)
      && self.target.is_some()
    {
      self.result = Some(out.map_err(|e| e.to_string()));
      return true;
    }
    if self.worker.is_none()
      && self.target.is_none()
      && let Some(key) = key
    {
      let cancel = Arc::new(AtomicBool::new(false));
      self.worker = Some(start(&key, m.project.clone(), cancel.clone()));
      self.target = Some(Target {
        project: Arc::downgrade(&m.project),
        key,
        cancel,
      });
    }
    false
  }
  pub(super) fn reading(&self, m: &Model, key: Option<&K>) -> Option<Result<&R, &str>> {
    if !self.selected(m, key) {
      return None;
    }
    Some(self.result.as_ref()?.as_ref().map_err(String::as_str))
  }
}
