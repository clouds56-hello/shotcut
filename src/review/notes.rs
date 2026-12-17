mod agent;
mod inspection;
mod model;
pub(super) mod store;
mod view;

use super::*;
use gpui::Focusable;
pub(super) use inspection::NoteInspection;
pub(super) use model::Edge;
use model::{Anchor, Attachment, Note, OffCut, Origin, Position, Record, Rows, Scope};
use std::thread::{self, JoinHandle};

struct Change {
  record: Record,
  prior: Option<usize>,
}

#[derive(Default)]
pub(super) struct Notes {
  records: Vec<Record>,
  cached: std::cell::RefCell<Option<std::sync::Arc<Rows>>>,
  selected: Option<usize>,
  reveal_after_save: bool,
  pub(super) open: bool,
  all: bool,
  resolved: bool,
  editor: Option<Change>,
  pending: Option<JoinHandle<Result<Change, String>>>,
  feedback: reference::CopyFeedback,
  error: Option<String>,
}

impl Drop for Notes {
  fn drop(&mut self) {
    if let Some(job) = self.pending.take() {
      let _ = job.join();
    }
  }
}

impl Notes {
  pub(super) fn composing(&self) -> bool {
    self.editor.is_some()
  }

  pub(super) fn saving(&self) -> bool {
    self.pending.is_some()
  }

  fn publish(
    &mut self,
    directory: PathBuf,
    change: Change,
    location: Option<(PathBuf, u64)>,
    actor: &'static str,
  ) {
    let before = change.prior.map(|index| self.records[index].note.clone());
    self.error = None;
    self.feedback.clear();
    self.pending = Some(thread::spawn(move || {
      let note = &change.record.note;
      if let Some((path, revision)) = location {
        cut::save_note(
          &path,
          revision,
          actor,
          &note.id,
          before.as_ref(),
          note,
          change.record.point(),
        )
        .map_err(std::io::Error::other)
      } else {
        store::save(&directory, &note.id, before.as_ref(), note)
      }
      .map(|()| change)
      .map_err(|error| format!("Could not save note. {error}"))
    }));
  }
}

impl Review {
  fn publish_note(&mut self, change: Change) {
    let anchor = &change.record.note.anchor;
    let location = anchor.sequence_id.as_deref().and_then(|id| {
      let preview = if self.tape.sequence_id.as_deref() == Some(id) {
        self.tape.historical.or_else(|| self.comparison_revision())
      } else {
        None
      };
      let creation = change
        .prior
        .is_none()
        .then(|| change.record.original_revision())
        .flatten();
      self.drafts.book.location(id, creation.or(preview))
    });
    self.notes.publish(
      self.clips_dir.clone(),
      change,
      location,
      self.drafts.book.actor(),
    );
  }
  fn note_scope(&self) -> Scope {
    match &self.preview {
      None => Scope::Source,
      Some(preview) => match preview.version {
        Some(version) => Scope::Edit {
          version: self
            .drafts
            .book
            .document_version(self.tape.sequence_id.as_deref(), version),
        },
        None if self.tape.sequence_id.is_some() => Scope::Sequence,
        None => Scope::Picks,
      },
    }
  }

  fn note_draft(&self) -> bool {
    self.sequence_changed() || self.comparison.adjusted()
  }

  fn note_rows(&self) -> std::sync::Arc<Rows> {
    self.notes.rows(&self.tape, self.note_scope())
  }

  fn note_available(&self) -> bool {
    !self.loading
      && !self.drafts.busy()
      && !self.notes.saving()
      && !self.notes.composing()
      && !self.tape.dragging()
      && self.scrub.is_none()
      && !self.comparison.playing()
  }

  fn pause_for_note(&mut self, cx: &mut Context<Self>) {
    self.clear_skim(cx);
    if !self.comparison.active() {
      self.pause_monitor(cx);
      self.tape.stop_autoplay();
      if let Ok(player) = &mut self.player {
        player.pause();
      }
      self.music.pause();
      self.refresh_player(cx);
    }
  }

  fn note_frame(&self) -> Result<(usize, u64, Option<Edge>), &'static str> {
    let unavailable = "Wait for the frame to load before adding a note.";
    let (row, time, edge) = if self.comparison.active() {
      let (row, time, edge) = self.comparison.note_frame().ok_or(unavailable)?;
      (row, time, Some(edge))
    } else {
      if !self.snapshot.ready || self.snapshot.seeking || self.snapshot.error.is_some() {
        return Err(unavailable);
      }
      let time = if self.monitor_position().is_some() {
        // The effects monitor unloads the native player. Its snapshot already
        // follows the selected side of a transition and the speed curve.
        self
          .snapshot
          .source_ms
          .min(self.snapshot.end_ms.saturating_sub(1))
      } else {
        self
          .player
          .as_ref()
          .ok()
          .and_then(Player::frame_bounds)
          .ok_or(unavailable)?
          .start
      };
      (self.current_row().ok_or(unavailable)?, time, None)
    };
    let index = *self.visible.get(row).ok_or(unavailable)?;
    Ok((index, time, edge))
  }

  fn note_playhead(&self, edge: Option<Edge>) -> Option<u64> {
    self
      .monitor_position()
      .filter(|_| edge.is_none())
      .map(|t| t.min(self.tape_duration().saturating_sub(1)))
  }

  fn capture_note(&self, pick: Option<([f32; 2], Option<&str>)>) -> Result<Record, String> {
    let (key, time, edge) = self.note_frame()?;
    let index = self.tape.placements.source(key);
    let clip = &self.library.clips[index];
    let (row, timeline_ms) = self
      .tape
      .note_position(key, time, self.note_playhead(edge))
      .ok_or("Save the extended cut before annotating this frame.")?;
    let mut anchor = Anchor::new(clip, time, self.note_scope());
    if self.preview.is_some() {
      anchor.sequence_id = self.tape.sequence_id.clone();
      anchor.shot_id = self.tape.placements.shot_id(key).map(str::to_owned);
      anchor.shot = Some(row + 1);
      anchor.timeline_ms = Some(if edge == Some(Edge::Incoming) {
        self
          .comparison_join()
          .ok_or("Wait for the cut to load before adding a note.")?
      } else {
        timeline_ms
      });
      anchor.edge = edge;
      anchor.draft = self.note_draft();
    }
    // The working head can advance while a human is typing a note.
    let mut origin = anchor.sequence_id.as_deref().and_then(|id| {
      self.drafts.book.head_revision(id).map(|head| Origin {
        revision: Some(
          self
            .tape
            .historical
            .or_else(|| self.comparison_revision())
            .unwrap_or(head),
        ),
        actor: self.drafts.book.actor().to_owned(),
        attachment: Attachment::Frame,
      })
    });
    if let Some((point, id)) = pick {
      let origin = origin
        .as_mut()
        .ok_or("Open a sequence with embedded history to attach a point.")?;
      if anchor.timeline_ms != Some(self.scene_time()) {
        return Err("Wait for the selected Program frame.".into());
      }
      origin.attachment = Attachment::Point(self.capture_point(point, id)?);
    }
    Ok(Record {
      index,
      origin,
      note: Note::new(anchor),
    })
  }

  fn compose_note(&mut self, prior: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.note_available() {
      return;
    }
    self.pause_for_note(cx);
    let record = match prior {
      Some(index) => self.notes.records[index].clone(),
      None => match self.capture_note(self.note_pick().map(|(point, id)| (point, Some(id)))) {
        Ok(record) => record,
        Err(error) => {
          self.notes.error = Some(error);
          cx.notify();
          return;
        }
      },
    };
    self
      .note_input
      .update(cx, |input, cx| input.set_text(record.note.text.clone(), cx));
    self.notes.editor = Some(Change { record, prior });
    self.notes.error = None;
    self.notes.feedback.clear();
    cx.focus_view(&self.note_input, window);
    cx.notify();
  }

  fn submit_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.notes.saving() || self.note_input.read(cx).is_composing() {
      return;
    }
    let Some(editor) = &self.notes.editor else {
      return;
    };
    let Ok(text) = agent::clean_line(self.note_input.read(cx).text()) else {
      self.notes.error = Some("Write a single line before saving.".into());
      cx.focus_view(&self.note_input, window);
      cx.notify();
      return;
    };
    let mut record = editor.record.clone();
    record.note.text = text;
    let change = Change {
      record,
      prior: editor.prior,
    };
    self.publish_note(change);
    self.focus_player(window, cx);
    cx.notify();
  }

  fn cancel_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if !self.notes.saving() {
      self.notes.editor = None;
      self.notes.error = None;
      self.note_input.update(cx, |input, cx| input.clear(cx));
      self.focus_player(window, cx);
      cx.notify();
    }
  }

  fn resolve_note(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    if !self.note_available() {
      return;
    }
    let mut record = self.notes.records[index].clone();
    record.note.resolved = !record.note.resolved;
    self.publish_note(Change {
      record,
      prior: Some(index),
    });
    self.focus_player(window, cx);
    cx.notify();
  }

  pub(super) fn poll_notes(&mut self, cx: &mut Context<Self>) {
    if self.notes.feedback.expire() {
      cx.notify();
    }
    let Some(job) = self.notes.pending.take_if(|job| job.is_finished()) else {
      return;
    };
    match job
      .join()
      .unwrap_or_else(|_| Err("Saving the note stopped unexpectedly.".into()))
    {
      Err(error) => {
        self.notes.error = Some(error);
      }
      Ok(Change { record, prior }) => {
        self.notes.cached.take();
        let index = if let Some(index) = prior {
          self.notes.records[index] = record;
          index
        } else {
          self.notes.records.push(record);
          self.notes.records.len() - 1
        };
        if self.notes.editor.take().is_some() || self.notes.reveal_after_save {
          self.note_input.update(cx, |input, cx| input.clear(cx));
          self.notes.open = true;
          if self.preview.is_none() {
            self.panels.cinema = false;
          }
          self.notes.resolved = self.notes.records[index].note.resolved;
          self.notes.selected = Some(index);
          self.reveal_note(index);
        } else if self.notes.selected == Some(index)
          && self.notes.records[index].note.resolved != self.notes.resolved
        {
          // A background text edit must not dismiss a selected point.
          self.notes.selected = None;
        }
      }
    }
    self.notes.reveal_after_save = false;
    cx.notify();
  }

  fn toggle_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.tape.layers.inspected_note = None;
    self.notes.open = !self.notes.open;
    if self.notes.open && self.preview.is_none() {
      self.panels.cinema = false;
    }
    self.focus_player(window, cx);
    cx.notify();
  }

  fn reveal_note(&self, index: usize) {
    let rows = self.note_rows();
    if let Some(row) = rows.group(self.notes.resolved).row(index) {
      self.note_scroll.scroll_to_item(row);
    }
  }

  fn preview_original_note(
    &mut self,
    index: usize,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Position, String> {
    if !self.note_available() {
      return Err("Finish the pending operation first.".into());
    }
    if self.versions.is_some() {
      return Err("Return from A/B before previewing the original revision.".into());
    }
    let record = self
      .notes
      .records
      .get(index)
      .ok_or("Unknown note.")?
      .clone();
    let revision = record
      .original_revision()
      .ok_or("No original revision was recorded for this note.")?;
    let anchor = &record.note.anchor;
    let id = anchor
      .sequence_id
      .as_deref()
      .ok_or("This note has no sequence.")?;
    if self.tape.sequence_id.as_deref() != Some(id) {
      return Err(format!("Open sequence {id} before previewing this note."));
    }
    let mut position = None;
    self.preview_checked(id, revision, cx, |tape| {
      let at = record
        .position(index, tape, anchor.scope)
        .filter(|at| anchor.shot == Some(at.row + 1))
        .filter(|at| anchor.edge.is_some() || anchor.timeline_ms == Some(at.tape_ms))
        .filter(|at| match (record.point(), at.point) {
          (Some(target), Some(hit)) => {
            target.number == hit.number
              && (target.point[0] - hit.point[0]).hypot(target.point[1] - hit.point[1]) < 0.0001
          }
          (None, None) => true,
          _ => false,
        })
        .ok_or("The recorded revision does not contain this note at its original frame.")?;
      position = Some(at);
      Ok(())
    })?;
    let at = position.ok_or("Could not verify this note on the original revision.")?;
    self.select_timeline(cx);
    self.notes.all |= !record.in_scope(&self.tape, self.note_scope());
    self.jump_note(at, window, cx);
    Ok(at)
  }

  fn jump_note(&mut self, at: Position, window: &mut Window, cx: &mut Context<Self>) {
    if !self.note_available() {
      return;
    }
    if self.comparison.adjusted() {
      self.notes.error = Some("Apply or reset the cut before jumping to another frame.".into());
      cx.notify();
      return;
    }
    self.notes.error = None;
    if self.preview.is_none() {
      self.panels.cinema = false;
    }
    self.tape.layers.inspected_note = None;
    self.notes.selected = Some(at.record);
    self.notes.open = true;
    self.notes.resolved = self.notes.records[at.record].note.resolved;
    if let Some(target) = self.notes.records[at.record].point() {
      let id = target.placement_id.clone();
      self.focus_note_point(id, cx);
    }
    self.focus_player(window, cx);
    if self.use_monitor() {
      self.follow_note_side(at.row, at.tape_ms);
      self.seek_tape(at.tape_ms, 0., cx);
    } else {
      self.seek_row(at.row, at.source_ms, 0., cx);
    }
    self.reveal_note(at.record);
  }

  // The marker only belongs on the reviewed still. Never paint it onto
  // a playing, stale, skimmed or comparison picture.
  pub(super) fn note_marker(&self) -> Option<scene::ProjectedPoint> {
    if self.snapshot.playing || self.snapshot.seeking {
      return None;
    }
    let at = self.scene_time();
    let mask = self.pick_coverage(at)?;
    let (record, hit) = if let Some(edit) = &self.notes.editor {
      let record = &edit.record;
      let hit = record.position(0, &self.tape, self.note_scope())?;
      (record, hit)
    } else {
      if !self.notes.open {
        return None;
      }
      let index = self.notes.selected?;
      let rows = self.note_rows();
      let pos = rows
        .group(self.notes.resolved)
        .on
        .iter()
        .find(|p| p.record == index)?;
      (&self.notes.records[index], *pos)
    };
    let point = record.point()?;
    if hit.tape_ms != at || !mask.covers(&point.placement_id, point.uv) {
      return None;
    }
    hit.point
  }

  fn note_neighbors(&self, entries: &[Position]) -> (Option<Position>, Option<Position>) {
    if entries.is_empty() {
      return (None, None);
    }
    // Avoid opening a sample cursor on every native playback frame just
    // to update the two arrow buttons. A paused comparison uses its pane.
    let position = if self.snapshot.playing && !self.comparison.active() {
      self.tape_position()
    } else {
      self
        .note_frame()
        .ok()
        .and_then(|(index, ms, edge)| self.tape.note_position(index, ms, self.note_playhead(edge)))
        .map_or_else(|| self.tape_position(), |(_, time)| time)
    };
    let current = entries
      .iter()
      .position(|at| Some(at.record) == self.notes.selected && at.tape_ms == position);
    let start = current.unwrap_or_else(|| entries.partition_point(|at| at.tape_ms < position));
    let end = current.map_or_else(
      || entries.partition_point(|at| at.tape_ms <= position),
      |i| i + 1,
    );
    let previous = start.checked_sub(1).and_then(|i| entries.get(i));
    (previous.copied(), entries.get(end).copied())
  }

  fn step_note(
    &mut self,
    forward: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Option<usize> {
    let rows = self.note_rows();
    let group = rows.group(self.notes.open && self.notes.resolved);
    let (back, next) = self.note_neighbors(&group.on);
    let at = if forward { next } else { back }?;
    self.jump_note(at, window, cx);
    Some(at.record)
  }

  fn copy_notes(&mut self, cx: &mut Context<Self>) {
    if self.comparison.adjusted() {
      self.notes.error = Some("Apply or reset the cut before copying notes.".into());
      cx.notify();
      return;
    }
    if !self.notes.saving()
      && let Some(json) = self.notes.handoff(
        &self.tape,
        self.note_scope(),
        self.note_draft(),
        &self.note_rows().open.on,
      )
    {
      self.notes.feedback.copy(json, cx);
    }
  }

  pub(super) fn note_key(
    &mut self,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> bool {
    let key = &event.keystroke;
    if self.notes.composing() {
      if self.note_input.read(cx).is_composing() {
        return true;
      }
      match key.key.as_str() {
        "enter" if !event.is_held => self.submit_note(window, cx),
        "escape" if !event.is_held => self.cancel_note(window, cx),
        _ => return true,
      }
      cx.stop_propagation();
      return true;
    }
    if self.search.read(cx).focus_handle(cx).is_focused(window)
      || key.modifiers.platform
      || key.modifiers.control
      || key.modifiers.alt
    {
      return false;
    }
    if key.key == "n" && !event.is_held {
      if key.modifiers.shift {
        self.toggle_notes(window, cx);
      } else {
        self.compose_note(None, window, cx);
      }
    } else if !key.modifiers.shift && matches!(key.key.as_str(), "[" | "]") {
      self.step_note(key.key == "]", window, cx);
    } else {
      return false;
    }
    cx.stop_propagation();
    true
  }
}
