mod agent;
mod model;
mod store;
mod versions;
pub(super) use versions::Session as VersionSession;
mod view;

use super::*;
use model::Cursor;
pub(super) use model::Edit;
pub(super) use model::{Sequence, ShotInput};
use std::{
  path::Path,
  thread::{self, JoinHandle},
};

enum Completed {
  Saved {
    version: u64,
    edit: Edit,
    leave: bool,
  },
  Opened(u64, Edit),
}

#[derive(Default)]
pub(super) struct Drafts {
  versions: Vec<u64>,
  pub(super) latest: std::collections::HashMap<String, (u64, Edit)>,
  selected: usize,
  reference: Option<usize>,
  preparing: Option<versions::Request>,
  pending: Option<JoinHandle<Result<Completed, String>>>,
  feedback: reference::CopyFeedback,
  pub(super) error: Option<String>,
}

impl Drafts {
  pub(super) fn load(path: &Path, named: bool) -> Self {
    let mut drafts = Self::default();
    match store::versions(path) {
      Ok(versions) => {
        drafts.selected = versions.len().saturating_sub(1);
        if named {
          for &version in &versions {
            match store::read::<Edit>(path, version) {
              Ok(edit) if edit.validate().is_ok() => drafts.remember(version, &edit),
              _ => {
                drafts.error = Some(format!(
                  "Cannot read saved edit v{version}. Review earlier versions before editing."
                ))
              }
            }
          }
        }
        drafts.versions = versions;
      }
      Err(_) => {
        drafts.error = Some("Could not read saved edits. Check the clip folder and refresh.".into())
      }
    }
    drafts
  }

  fn remember(&mut self, version: u64, edit: &Edit) {
    if let Some(id) = &edit.sequence_id {
      self.latest.insert(id.clone(), (version, edit.clone()));
    }
  }

  pub(super) fn busy(&self) -> bool {
    self.pending.is_some() || self.preparing.is_some()
  }

  pub(super) fn clear_copy(&mut self) {
    self.feedback.clear();
  }

  fn selected(&self) -> Option<u64> {
    self.versions.get(self.selected).copied()
  }
}

impl Drop for Drafts {
  fn drop(&mut self) {
    // Closing immediately after Save must still publish a complete version.
    if let Some(job) = self.pending.take() {
      let _ = job.join();
    }
  }
}

impl Review {
  pub(super) fn can_save_edit(&self) -> bool {
    self.preview.is_some()
      && !self.drafts.busy()
      && !self.loading
      && self.music.ready_to_save()
      && self.scrub.is_none()
      && !self.tape.dragging()
      && (!self.comparison.active() || self.comparison.proposed().is_some())
  }

  pub(super) fn can_apply_cut(&self) -> bool {
    self.preview.is_some()
      && !self.comparing_versions()
      && !self.drafts.busy()
      && !self.loading
      && (self.tape.sequence_id.is_none() || !self.music.loading())
      && !self.tape.order_exit_pending()
      && !self.tape.dragging()
      && self.scrub.is_none()
      && !self.notes.composing()
      && !self.notes.saving()
      && self.comparison.adjusted()
      && !self.comparison.playing()
      && self.comparison.proposed().is_some()
  }

  pub(super) fn apply_cut(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
    if !self.can_apply_cut() {
      return Err("Adjust a cut in an editable sequence and wait for both frames.".into());
    }
    let edit = Edit::capture(
      &self.library.clips,
      &self.tape,
      self.tape_shots(),
      self.comparison.proposed(),
      0,
      None,
      None,
    )?;
    self.apply_saved_intervals(&edit, cx)
  }

  fn apply_saved_intervals(&mut self, edit: &Edit, cx: &mut Context<Self>) -> Result<(), String> {
    let after = edit.retained_on(&self.library.clips, &self.tape, &self.visible)?;
    self.apply_intervals(after, cx)?;
    Ok(())
  }

  fn capture_edit(&self) -> Result<Edit, String> {
    let preview = self
      .preview
      .as_ref()
      .ok_or("Open a sequence before saving.")?;
    let proposal = if self.comparison.active() {
      Some(
        self
          .comparison
          .proposed()
          .ok_or("Wait for both frames to load.")?,
      )
    } else {
      None
    };
    let mut edit = Edit::capture(
      &self.library.clips,
      &self.tape,
      self.tape_shots(),
      proposal,
      self.tape_position(),
      self.music.settings()?,
      preview.version,
    )?;
    if self.comparison.adjusted() && self.tape.sequence_id.is_some() {
      let shots = edit.retained_on(&self.library.clips, &self.tape, &self.visible)?;
      edit.music = self.music_after_change(edit.music, shots.into_iter());
    }
    Ok(edit)
  }

  pub(super) fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.save_version(false, window, cx);
  }

  pub(super) fn save_version(&mut self, leave: bool, window: &mut Window, cx: &mut Context<Self>) {
    if self.comparing_versions() || !self.can_save_edit() {
      return;
    }
    self.focus_player(window, cx);
    self.drafts.feedback.clear();
    self.drafts.error = None;
    let directory = self.clips_dir.clone();
    match self.capture_edit() {
      Ok(edit) => {
        self.drafts.pending = Some(thread::spawn(move || {
          store::append(&directory, &edit)
            .map(|version| Completed::Saved {
              version,
              edit,
              leave,
            })
            .map_err(|error| format!("Could not save this edit. {error}"))
        }));
      }
      Err(message) => self.drafts.error = Some(message),
    }
    cx.notify();
  }

  pub(super) fn copy_edit(&mut self, cx: &mut Context<Self>) {
    if !self.can_save_edit() {
      return;
    }
    match self.capture_edit().and_then(|edit| edit.clipboard_json()) {
      Ok(json) => self.drafts.feedback.copy(json, cx),
      Err(message) => {
        self.drafts.error = Some(message);
        cx.notify();
      }
    }
  }

  fn can_open_edit(&self) -> bool {
    self.preview.is_none()
      && self.source_dir.is_some()
      && self.player.is_ok()
      && !self.flags.saving()
      && !self.drafts.busy()
      && !self.loading
      && !self.music.loading()
      && self.scrub.is_none()
      && !self.tape.dragging()
      && self.drafts.selected().is_some()
  }

  pub(super) fn open_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_open_edit() {
      return;
    }
    let Some(version) = self.drafts.selected() else {
      return;
    };
    self.focus_player(window, cx);
    self.drafts.error = None;
    let directory = self.clips_dir.clone();
    self.drafts.pending = Some(thread::spawn(move || {
      store::read(&directory, version)
        .map(|edit| Completed::Opened(version, edit))
        .map_err(|_| format!("Could not read edit v{version}. Try another version or refresh."))
    }));
    cx.notify();
  }

  pub(super) fn poll_edit(&mut self, cx: &mut Context<Self>) {
    if self.drafts.feedback.expire() {
      cx.notify();
    }
    let Some(job) = self.drafts.pending.take_if(|job| job.is_finished()) else {
      return;
    };
    let result = job
      .join()
      .unwrap_or_else(|_| Err("The edit operation stopped unexpectedly.".into()))
      .and_then(|completed| self.finish_edit(completed, cx));
    self.drafts.error = result.err();
    cx.notify();
  }

  fn finish_edit(&mut self, completed: Completed, cx: &mut Context<Self>) -> Result<(), String> {
    let cursor = match completed {
      Completed::Opened(version, edit) => {
        if !self.can_open_edit() {
          return Ok(());
        }
        let sequence = edit.resolve(&self.library.clips)?;
        self.park_review(sequence.indices, Some(version), cx);
        self.set_edit_tape(&sequence.trims, sequence.placements, sequence.effects);
        self.tape.sequence_id = edit.sequence_id;
        self.tape.baseline_music = edit.music.clone();
        self.restore_music(edit.music, cx);
        edit.resume
      }
      Completed::Saved {
        version,
        edit,
        leave,
      } => {
        self.drafts.remember(version, &edit);
        self.drafts.versions.push(version);
        self.drafts.selected = self.drafts.versions.len() - 1;
        // A completed save must not move a viewer that has since left the
        // preview, selected another join or started trying different frames.
        if self.preview.is_none() {
          return Ok(());
        }
        if leave
          && self.tape.order_exit_pending()
          && self.capture_edit().as_ref().ok() == Some(&edit)
        {
          self.return_to_review(cx);
          return Ok(());
        }
        if matches!(edit.resume, Cursor::Compare { .. }) {
          if self.capture_edit().as_ref().ok() != Some(&edit) {
            return Ok(());
          }
          self.apply_saved_intervals(&edit, cx)?;
        }
        if let Some(preview) = &mut self.preview {
          preview.version = Some(version);
          self.tape.baseline_music = edit.music;
          self.tape.order_saved();
        }
        return Ok(());
      }
    };
    match cursor {
      Cursor::Compare { incoming } => self.resume_join(incoming, cx),
      Cursor::Playhead { tape_ms } => self.seek_tape(tape_ms, 0., cx),
    }
    Ok(())
  }

  fn can_play_edit(&self) -> bool {
    self.preview.is_some()
      && !self.drafts.busy()
      && !self.music.loading()
      && !self.tape.dragging()
      && !self.comparison.playing()
      && !self.comparison.adjusted()
  }

  pub(super) fn play_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.can_play_edit() {
      self.focus_player(window, cx);
      self.seek_tape(0, 1., cx);
    }
  }
}
