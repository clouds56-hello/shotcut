//! One import owns an immutable session and one write permit. Keep the
//! decision to stop, the last pre-write check and the result on one lock.
use crate::{Error, ImportItem, ImportStep, MediaWrite, Response, Result, Session};
use review_store::{Actor, Status};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
  sync::{Arc, Mutex},
  thread::{self, JoinHandle},
};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportPhase {
  Checking,
  Stopping,
  Writing,
  Completed,
  Cancelled,
  Failed,
}

impl ImportPhase {
  pub fn finished(self) -> bool {
    matches!(self, Self::Completed | Self::Cancelled | Self::Failed)
  }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportReport {
  pub job: Uuid,
  pub actor: Actor,
  /// The requested base. On success result.token is the new working token.
  pub token: Uuid,
  pub items: usize,
  pub total: usize,
  pub checked: usize,
  pub phase: ImportPhase,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub result: Option<Status>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub error: Option<Value>,
}

impl ImportReport {
  fn new(job: Uuid, options: MediaWrite, items: usize, total: usize) -> Self {
    Self {
      job,
      actor: options.actor,
      token: options.token,
      items,
      total,
      checked: 0,
      phase: ImportPhase::Checking,
      result: None,
      error: None,
    }
  }

  fn accept(&mut self, step: ImportStep) -> bool {
    if self.phase != ImportPhase::Checking {
      return false;
    }
    match step {
      ImportStep::Checking(n) if (self.checked..=self.total).contains(&n) => self.checked = n,
      ImportStep::Checking(_) => return false,
      ImportStep::Commit => {
        self.phase = ImportPhase::Writing;
        self.checked = self.total;
      }
    }
    true
  }

  fn cancel(&mut self) -> bool {
    if self.phase == ImportPhase::Checking {
      self.phase = ImportPhase::Stopping;
    }
    matches!(self.phase, ImportPhase::Stopping | ImportPhase::Cancelled)
  }

  fn finish(&mut self, outcome: Result<Status>) {
    if self.phase.finished() {
      return;
    }
    match outcome {
      Ok(status) => {
        debug_assert_eq!(self.phase, ImportPhase::Writing);
        self.phase = ImportPhase::Completed;
        self.result = Some(status);
      }
      Err(_) if self.phase == ImportPhase::Stopping => self.phase = ImportPhase::Cancelled,
      Err(err) => {
        self.phase = ImportPhase::Failed;
        self.error = Response::from(Err(err)).error;
      }
    }
  }

  pub fn response(&self) -> Response {
    match (&self.result, &self.error, self.phase) {
      (Some(status), _, ImportPhase::Completed) => Response::from(Ok(json!(status))),
      (_, Some(error), ImportPhase::Failed) => Response {
        ok: false,
        data: None,
        error: Some(error.clone()),
      },
      (_, _, ImportPhase::Cancelled) => Response {
        ok: false,
        data: None,
        error: Some(json!({"code":"import_cancelled","message":"Import cancelled","job":self.job})),
      },
      _ => Response {
        ok: false,
        data: None,
        error: Some(
          json!({"code":"import_pending","message":"Import is still in progress","job":self.job}),
        ),
      },
    }
  }
}

#[must_use = "retain the import while it is running"]
pub struct ImportTask {
  report: Arc<Mutex<ImportReport>>,
  worker: JoinHandle<()>,
}

impl ImportTask {
  fn lock(&self) -> std::sync::MutexGuard<'_, ImportReport> {
    let mut report = self.report.lock().unwrap_or_else(|e| e.into_inner());
    if !report.phase.finished() && self.worker.is_finished() {
      report.finish(Err(Error::Invalid("Import worker interrupted")));
    }
    report
  }

  pub fn status(&self) -> ImportReport {
    self.lock().clone()
  }

  /// True guarantees that writing cannot begin. If false, check the
  /// terminal result to find out if the write actually succeeded.
  pub fn cancel(&self) -> bool {
    self.lock().cancel()
  }
}

impl Drop for ImportTask {
  fn drop(&mut self) {
    self.cancel();
  }
}

impl Session {
  pub fn start_import(
    &self,
    job: Uuid,
    options: MediaWrite,
    items: Vec<ImportItem>,
  ) -> Result<ImportTask> {
    let total = ImportItem::file_count(&items)?;
    let report = Arc::new(Mutex::new(ImportReport::new(
      job,
      options,
      items.len(),
      total,
    )));
    let worker = {
      let progress = report.clone();
      let session = self.clone();
      thread::Builder::new()
        .name("review-import".into())
        .spawn(move || {
          let result = session.import_media_while(options, &items, |step| {
            progress.lock().unwrap().accept(step)
          });
          progress.lock().unwrap().finish(result);
        })?
    };
    Ok(ImportTask { report, worker })
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::Barrier;
  fn report() -> ImportReport {
    let options = MediaWrite {
      token: Uuid::new_v4(),
      actor: Actor::Agent,
      folder_generation: None,
      full: false,
    };
    ImportReport::new(Uuid::new_v4(), options, 1, 800)
  }
  fn saved() -> Status {
    Status {
      id: Uuid::new_v4(),
      project: Uuid::new_v4(),
      base: Uuid::new_v4(),
      token: Uuid::new_v4(),
      generation: 2,
      dirty: true,
      can_undo: true,
      can_redo: false,
    }
  }
  #[test]
  fn the_final_stamp_checks_are_still_cancellable() {
    let mut r = report();
    assert!(r.accept(ImportStep::Checking(70)));
    assert!(!r.accept(ImportStep::Checking(69)));
    assert!(!r.accept(ImportStep::Checking(801)));
    assert!(r.accept(ImportStep::Checking(800)));
    assert!(r.accept(ImportStep::Checking(800)));
    assert!(r.cancel());
    assert!(r.cancel());
    assert!(!r.accept(ImportStep::Checking(800)));
    assert!(!r.accept(ImportStep::Commit));
    assert_eq!(r.phase, ImportPhase::Stopping);
    r.finish(Err(Error::Invalid("Interrupted")));
    assert_eq!(r.phase, ImportPhase::Cancelled);
    assert!(r.cancel());
    assert_eq!(r.checked, 800);
    assert_eq!(r.response().error.unwrap()["code"], "import_cancelled");
  }
  #[test]
  fn completed_and_failed_writes_keep_their_actual_outcome() {
    for committed in [false, true] {
      let mut r = report();
      assert!(r.accept(ImportStep::Commit));
      assert!(!r.cancel());
      assert_eq!(r.phase, ImportPhase::Writing);
      assert_eq!(r.checked, 800);
      let state = saved();
      r.finish(if committed {
        Ok(state.clone())
      } else {
        Err(Error::Store(review_store::Error::Stale {
          current: state.token,
        }))
      });
      if committed {
        assert_eq!(r.phase, ImportPhase::Completed);
        assert_eq!(r.response().data.unwrap()["token"], json!(state.token));
      } else {
        assert_eq!(r.phase, ImportPhase::Failed);
        assert_eq!(r.response().error.unwrap()["code"], "stale_working_copy");
      }
      let recorded = r.clone();
      r.finish(Err(Error::Invalid("Late failure")));
      assert_eq!(r, recorded);
      assert!(!r.cancel());
      assert!(!r.accept(ImportStep::Commit));
    }
  }
  #[test]
  fn cancellation_and_commit_cannot_both_succeed() {
    let start = Barrier::new(2);
    thread::scope(|scope| {
      for _ in 0..64 {
        let shared = Arc::new(Mutex::new(report()));
        let worker = shared.clone();
        let gate = &start;
        let writer = scope.spawn(move || {
          gate.wait();
          let writing = worker.lock().unwrap().accept(ImportStep::Commit);
          let outcome = if writing {
            Ok(saved())
          } else {
            Err(Error::Invalid("Interrupted"))
          };
          worker.lock().unwrap().finish(outcome);
          writing
        });
        start.wait();
        let cancelled = shared.lock().unwrap().cancel();
        let committed = writer.join().unwrap();
        assert_ne!(cancelled, committed);
        let phase = if cancelled {
          ImportPhase::Cancelled
        } else {
          ImportPhase::Completed
        };
        let mut r = shared.lock().unwrap();
        assert_eq!(r.phase, phase);
        assert!(!r.accept(ImportStep::Commit));
      }
    });
  }
}
