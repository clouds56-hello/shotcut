use super::*;
use crate::{
  model::{Reference, ReferenceSource},
  versions::{Loaded, Proposal, Write},
};
use review_core::Resolution;
use review_store::{Actor, RebaseTarget, Snapshot};
use uuid::Uuid;

impl Review {
  /// The watcher may have seen a newer write while a local command was
  /// returning. Never replace it with the command's older snapshot.
  pub(super) fn incoming(&mut self, update: Result<Snapshot>) {
    let state = match update {
      Ok(s) => s,
      Err(e) => {
        self.document_error = Some(format!("Cannot follow edits · {e:#}"));
        return;
      }
    };
    if state.status.id == self.model.status.id && state.status.project == self.model.status.project
    {
      if state.status.generation <= self.model.status.generation {
        if state.status.token == self.model.status.token {
          self.document_error = None;
        } else if state.status.generation == self.model.status.generation {
          self.document_error =
            Some("This working file was replaced. Reopen it to see the new contents.".to_owned());
        }
        return;
      }
      if self.versions.proposal.is_some() {
        if self
          .versions
          .deferred
          .as_ref()
          .is_none_or(|pending| pending.status.generation < state.status.generation)
        {
          self.versions.deferred = Some(state);
        }
        return;
      }
    }
    self.cancel_grade_drag();
    // Follow a visible part through reparenting and reorder. A reviewer
    // reading another section must be able to scroll away from it.
    let following = self.following_inspected_layer();
    let following_lane = self.following_lane();
    let before_subject = self.model.subject();
    let before_mode = self.model.view_mode();
    let paired = self.model.audio_pair();
    let was_a = self.audition == model::Audition::A;
    let before = self.preview.before_edit(&self.model);
    match self.model.refresh(state) {
      Ok(effect) => {
        self.document_error = None;
        if before_subject != self.model.subject() || before_mode != self.model.view_mode() {
          self.drag = None;
          self.image_zoom = Default::default();
        } else if effect.remapped {
          self.cancel_scrub();
        }
        if effect.remapped {
          self.model.follow_playhead();
          self.layout.view = self.model.viewport;
        }
        if let Some(notice) = self.model.lane_notice.take() {
          self.error = Some(notice);
        }
        if following && !effect.affected.is_empty() && self.model.selected_part().is_some() {
          self.model.reveal_part();
          self.requested_detail_scroll().reveal();
        }
        if following_lane && !effect.affected.is_empty() {
          self.reveal_selected_lane();
        }
        self.folders.refresh(&self.model.project);
        if self.folders.proposal.is_some() || self.folders.forget.is_some() {
          self.folders.reset();
          self.folders.error = Some("The project changed. Check the folder again.".into());
        }
        self
          .files
          .changed(&self.model.project, self.model.status.generation);
        self
          .library
          .refresh(&self.model.project, &self.root, !effect.affected.is_empty());
        self.library.reconcile(&mut self.model);
        if effect.picture {
          self.pending_steps = 0;
        }
        self.preview.follow_edit(
          &self.model,
          before,
          &effect,
          &mut self.trails,
          self.transport.playing(),
        );
        self.thumbnails(Some(&effect.affected));
        let same_pair = paired
          && self.model.audio_pair()
          && before_subject == self.model.subject()
          && self.model.candidate().is_none();
        if same_pair {
          self.update_live_waveforms(effect.waveform, effect.source_wave);
        } else {
          self.update_waveforms(effect.waveform, effect.source_wave);
        }
        let changed_mix = self.sync_sounds();
        if changed_mix
          || (self.transport.playing() && self.transport.end != self.model.playback_end())
          || (effect.clock && (effect.remapped || !was_a || !same_pair))
        {
          self.transport.warning = None;
          if self.transport.playing() {
            self.play();
          }
        }
      }
      Err(e) => self.document_error = Some(format!("Cannot follow edits · {e:#}")),
    }
  }

  fn resume_live(&mut self) {
    if let Some(u) = self.versions.proposal.take() {
      self.model.reference = u.prior;
      self.versions.reset_pair();
      if let Some(s) = self.versions.deferred.take() {
        self.incoming(Ok(s));
      }
      self.comparison_changed();
    }
  }

  pub(super) fn stop_update(&mut self) -> Result<()> {
    self.versions.cancel_read()?;
    self.resume_live();
    Ok(())
  }

  pub(super) fn compare_version(&mut self, revision: Option<Uuid>) -> Result<()> {
    self.alternatives.cancel();
    let Some(revision) = revision else {
      self.versions.cancel_read()?;
      if self.versions.proposal.is_some() {
        self.resume_live();
      } else {
        self.model.reference = None;
        self.versions.reset_pair();
        self.comparison_changed();
      }
      return Ok(());
    };
    let m = &self.model;
    ensure!(
      m.info
        .as_ref()
        .is_some_and(|info| info.revisions.iter().any(|r| r.id == revision)),
      "revision unavailable in the attached history"
    );
    let history = m.history.clone().context("no project history attached")?;
    let project_id = m.status.project;
    self.stop_update()?;
    self.versions.start(None, move || {
      let (project, body) = history.snapshot(revision)?;
      ensure!(project == project_id, "The attached history changed");
      Ok(Loaded::Reference(Reference {
        source: ReferenceSource::Revision { revision },
        project: body.into(),
      }))
    })
  }

  pub(super) fn compare_delivery(&mut self, id: Uuid) -> Result<()> {
    let m = &self.model;
    let history = m
      .history
      .clone()
      .context("Reconnect the project to compare its exports")?;
    let project = m.status.project;
    self.stop_update()?;
    self.alternatives.cancel();
    self.versions.start(None, move || {
      let snapshot = history.delivery(id)?;
      let d = snapshot.delivery;
      ensure!(d.project == project, "The attached history changed");
      Ok(Loaded::Reference(Reference {
        source: ReferenceSource::Delivery {
          id,
          sequence: d.sequence,
          base: d.base,
          created_ms: d.created_ms,
        },
        project: snapshot.project.into(),
      }))
    })
  }

  pub(super) fn compare_thread(&mut self, id: Uuid) -> Result<()> {
    let m = &self.model;
    let history = m
      .history
      .clone()
      .context("Reconnect the project to compare a comment")?;
    let project = m.status.project;
    self.stop_update()?;
    self.alternatives.cancel();
    self.versions.start(None, move || {
      let snapshot = history.thread_source(id)?;
      let head = history.thread(id, None, 1)?.head;
      ensure!(
        snapshot.project_id == project
          && head.subject.project == project
          && head.base == snapshot.base,
        "The attached history changed"
      );
      let point = head.subject.point;
      ensure!(
        snapshot.project.review_point(&point.request())? == point,
        "The comment target changed"
      );
      Ok(Loaded::Reference(Reference {
        source: ReferenceSource::Thread {
          id,
          base: snapshot.base,
          point: Box::new(point),
        },
        project: snapshot.project.into(),
      }))
    })
  }

  fn view_archive(&mut self, sequence: review_core::Id) -> Result<()> {
    let m = &mut self.model;
    let pinned = match &m.reference.as_ref().context("Missing snapshot")?.source {
      ReferenceSource::Thread { point, .. } => Some(point.clone()),
      _ => None,
    };
    let at = if let Some(point) = &pinned {
      point.at
    } else if m.sequence.as_ref() == Some(&sequence)
      && m
        .reference
        .as_ref()
        .is_some_and(|r| r.project.cut_at(&sequence, m.at).is_ok())
    {
      m.at
    } else {
      Time::ZERO
    };
    m.visit_reference(sequence, at)?;
    if let Some(point) = pinned {
      self.transport.stop();
      if let Ok(live) = point.locate(&m.project) {
        m.alignment = model::Alignment::Placement;
        m.seek(live.at);
        if live.side == review_core::ShotSide::Outgoing {
          m.inspect_outgoing = Some(live.placement);
        }
      }
    }
    self.library.reconcile(m);
    m.mode = model::Mode::Camera;
    self.sequence_menu = false;
    self.audition = if m.audio_pair() {
      model::Audition::A
    } else {
      model::Audition::B
    };
    self.update_live_waveforms(true, true);
    self.graph_scroll.set_offset(Default::default());
    self.sync_scopes();
    Ok(())
  }

  pub(super) fn compare_base(&mut self) -> Result<()> {
    self.stop_update()?;
    self.alternatives.cancel();
    let token = self.model.status.token;
    let work = self.work.clone();
    self.versions.start(None, move || {
      let (status, project) = work.recorded_base(token)?;
      Ok(Loaded::Reference(Reference {
        source: ReferenceSource::Base {
          revision: status.base,
        },
        project: project.into(),
      }))
    })
  }

  pub(super) fn review_update(
    &mut self,
    target: RebaseTarget,
    choices: Vec<Resolution>,
  ) -> Result<()> {
    ensure!(!self.versions.busy(), "Waiting for the current review");
    ensure!(
      target.token == self.model.status.token,
      "The working file changed. Check its latest edits."
    );
    if let Some(u) = &self.versions.proposal {
      ensure!(
        u.target == target,
        "Return to the live file before switching updates"
      );
    }
    let history = self
      .model
      .history
      .clone()
      .context("Reconnect the project to review this update")?;
    let work = self.work.clone();
    self.alternatives.cancel();
    self.versions.start(None, move || {
      Ok(Loaded::Proposal(Box::new(
        work.plan_rebase(&history, &target, &choices)?,
      )))
    })?;
    self.show_inspector = true;
    self.panel = Panel::History;
    Ok(())
  }

  pub(super) fn reload_update(&mut self) -> Result<()> {
    let branch = self
      .versions
      .proposal
      .as_ref()
      .context("Open an update first")?
      .target
      .branch
      .clone();
    self.stop_update()?;
    let head = *self
      .model
      .info
      .as_ref()
      .and_then(|h| h.branches.get(&branch))
      .context("Reconnect the selected branch")?;
    if self.model.status.base == head {
      self.versions.notice = Some("The working file is already up to date.".to_owned());
      return Ok(());
    }
    self.review_update(
      RebaseTarget {
        token: self.model.status.token,
        branch,
        head,
      },
      vec![],
    )
  }

  pub(super) fn toggle_combined(&mut self, enabled: bool) -> Result<()> {
    let u = self
      .versions
      .proposal
      .as_mut()
      .context("Open an update first")?;
    ensure!(
      !enabled || u.combined.is_some(),
      "Resolve every conflict before viewing the combined film"
    );
    u.show_combined = enabled;
    self.model.reference = Some(u.reference());
    self.versions.load_destinations(&self.model);
    self.comparison_changed();
    Ok(())
  }

  /// Invoked only by a native control. Socket writes go through the
  /// headless session with agent attribution and the same store checks.
  pub fn working_action(&mut self, op: Write, token: Uuid, cx: &mut Context<Self>) {
    if let Err(e) = self.begin_working_action(op, token) {
      self.versions.error = Some(e.to_string());
    }
    cx.notify();
  }

  fn begin_working_action(&mut self, op: Write, token: Uuid) -> Result<()> {
    ensure!(
      !self.versions.busy(),
      "Wait for the current operation to finish"
    );
    ensure!(
      self.model.status.token == token,
      "The working file changed. Check the latest version."
    );
    let work = self.work.clone();
    if op == Write::Update {
      let u = self
        .versions
        .proposal
        .as_ref()
        .context("Review an update first")?;
      ensure!(
        self.versions.stale(&self.model).is_none(),
        "The update changed. Review it again."
      );
      ensure!(
        u.combined.is_some() && u.show_combined,
        "Preview the combined version before updating"
      );
      let target = u.target.clone();
      let choices = u.resolutions();
      let history = self
        .model
        .history
        .clone()
        .context("Reconnect the project before updating")?;
      self.versions.start(Some(op), move || {
        let snapshot = work.rebase(&history, Actor::Human, &target, &choices)?;
        Ok(Loaded::Written(Box::new(snapshot), op))
      })
    } else {
      ensure!(
        matches!(op, Write::Undo | Write::Redo),
        "Expected a history step"
      );
      ensure!(
        self.versions.proposal.is_none(),
        "Finish reviewing the update before changing the working file"
      );
      self.versions.start(Some(op), move || {
        let s = if op == Write::Undo {
          work.undo(token, Actor::Human)
        } else {
          work.redo(token, Actor::Human)
        }?;
        Ok(Loaded::Written(Box::new(s), op))
      })
    }
  }

  fn loaded(&mut self, output: Loaded) -> Result<()> {
    match output {
      Loaded::Reference(reference) => {
        self.versions.reset_pair();
        let prior = self.model.reference.replace(reference);
        if let Some(sequence) = self.model.archived_sequence().cloned()
          && let Err(err) = self.view_archive(sequence)
        {
          self.model.reference = prior;
          return Err(err);
        }
        self.model.choose_alignment();
        self.comparison_changed();
      }
      Loaded::Proposal(plan) => {
        ensure!(
          plan.working.status == self.model.status && plan.working.project == *self.model.project,
          "Working file changed during review. Open the current update again."
        );
        let prior = if let Some(prev) = self.versions.proposal.take() {
          prev.prior
        } else {
          self.versions.reset_pair();
          self
            .model
            .reference
            .take()
            .filter(|r| !r.source.is_preview())
        };
        let proposal = Proposal::new(*plan, prior);
        self.model.reference = Some(proposal.reference());
        self.versions.proposal = Some(proposal);
        self.versions.load_destinations(&self.model);
        self.comparison_changed();
      }
      Loaded::Written(s, op) => {
        self.resume_live();
        self.incoming(Ok(*s));
        self.versions.notice = Some(
          match op {
            Write::Undo => "Undid one working change.",
            Write::Redo => "Reapplied one working change.",
            Write::Update => "Updated the working file. Publication remains separate.",
            Write::Color => "Color updated in the working file.",
          }
          .to_owned(),
        );
        self.alternatives.scan();
      }
    }
    Ok(())
  }
  pub(super) fn poll_versions(&mut self) -> bool {
    let result = self.versions.arrival();
    let changed = result.is_some();
    if let Some(outcome) = result
      && let Err(e) = outcome.and_then(|item| self.loaded(item))
    {
      self.versions.error = Some(format!("{e:#}"));
    }
    self
      .versions
      .follow(&self.model, self.history_open() && self.show_inspector)
      || changed
  }
}
