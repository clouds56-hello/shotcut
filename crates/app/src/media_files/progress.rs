//! The viewer owns jobs across document switches. The worker owns the
//! captured session. Only the matching document receives a completion.
use super::*;
use review_agent::ImportTask;
pub use review_agent::{ImportPhase as Phase, ImportReport as Progress};
use std::collections::VecDeque;

const KEEP: usize = 32;

struct Running {
  working: Uuid,
  task: ImportTask,
  shown: Progress,
  notice: Option<String>,
}

#[derive(Default)]
pub(super) struct Imports {
  running: Vec<Running>,
  recent: VecDeque<Progress>,
}

impl Imports {
  fn archive(&mut self, report: Progress) {
    self.recent.push_front(report);
    self.recent.truncate(KEEP);
  }

  fn progress(&self, working: Uuid) -> Option<&Progress> {
    self
      .running
      .iter()
      .find(|r| r.working == working)
      .map(|r| &r.shown)
  }

  fn status(&self, job: Uuid) -> Option<Progress> {
    self
      .running
      .iter()
      .find(|r| r.shown.job == job)
      .map(|r| r.task.status())
      .or_else(|| self.recent.iter().find(|r| r.job == job).cloned())
  }
}

impl MediaFiles {
  pub fn continue_imports(&mut self, previous: &mut Self) {
    self.imports = std::mem::take(&mut previous.imports);
  }

  pub fn has_imports(&self) -> bool {
    !self.imports.running.is_empty()
  }

  pub fn import_progress(&self) -> Option<&Progress> {
    self.imports.progress(self.working)
  }

  pub fn human_import(&self) -> bool {
    self
      .import_progress()
      .is_some_and(|r| r.actor == Actor::Human)
  }

  pub fn import_status(&self, job: Uuid) -> Result<Progress> {
    self.imports.status(job).context("Unknown import job")
  }

  pub fn stop_import(&self, job: Uuid) -> Result<Value> {
    let accepted = if let Some(active) = self.imports.running.iter().find(|r| r.shown.job == job) {
      active.task.cancel()
    } else {
      self.import_status(job)?.phase == Phase::Cancelled
    };
    Ok(json!({"accepted":accepted,"import":self.import_status(job)?}))
  }

  pub fn start_import(
    &mut self,
    session: Session,
    job: Uuid,
    options: MediaWrite,
    items: Vec<ImportItem>,
  ) -> Result<Progress> {
    ensure!(
      self.imports.status(job).is_none(),
      "This job ID is already in use. Check import_status."
    );
    ensure!(
      self.import_progress().is_none(),
      "An import is already in progress"
    );
    let notice = (options.actor == Actor::Human).then(|| {
      if let Some(range) = items.first().and_then(|item| item.frames) {
        format!("Imported one render · {} frames", range.count)
      } else if items.len() == 1 {
        "Imported one file".to_owned()
      } else {
        format!("Imported {} files", items.len())
      }
    });
    let task = session.start_import(job, options, items)?;
    let shown = task.status();
    self.imports.running.push(Running {
      working: self.working,
      task,
      shown: shown.clone(),
      notice,
    });
    Ok(shown)
  }

  pub fn poll_imports(&mut self, generation: i64) -> bool {
    let mut redraw = false;
    for i in (0..self.imports.running.len()).rev() {
      let running = &mut self.imports.running[i];
      let report = running.task.status();
      let active = running.working == self.working;
      if !report.phase.finished() {
        redraw |= active && running.shown != report;
        running.shown = report;
        continue;
      }
      let finished = self.imports.running.swap_remove(i);
      if active {
        redraw = true;
        // A remote import leaves the open browser, query and selection
        // intact. The project watcher alone applies incoming transactions.
        if report.actor == Actor::Human {
          match report.phase {
            Phase::Completed => {
              let status = report.result.as_ref().expect("committed import");
              self.waiting = Some(status.generation);
              self.clear_selection();
              if generation <= status.generation {
                self.notice = finished.notice;
              }
              self.checked = false;
            }
            Phase::Cancelled => self.notice = Some("Import cancelled. Selection kept.".into()),
            Phase::Failed => {
              self.error = Some(
                report
                  .error
                  .as_ref()
                  .and_then(|e| e["message"].as_str())
                  .unwrap_or("Import failed")
                  .to_owned(),
              )
            }
            _ => unreachable!(),
          }
        }
      }
      self.imports.archive(report);
    }
    redraw
  }
}
