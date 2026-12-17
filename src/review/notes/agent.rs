use super::*;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
  Notes(Action),
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
  List {},
  Export {},
  Add {
    text: String,
    point: Option<[f32; 2]>,
    placement_id: Option<String>,
  },
  Update {
    id: String,
    #[serde(default, deserialize_with = "revision")]
    if_note: Option<String>,
    text: String,
  },
  Resolve {
    id: String,
    #[serde(default, deserialize_with = "revision")]
    if_note: Option<String>,
    resolved: bool,
  },
  Jump {
    id: String,
  },
  Original {
    id: String,
  },
  Inspect {
    id: String,
  },
  Previous {},
  Next {},
  Panel {
    open: bool,
    all_versions: Option<bool>,
    resolved: Option<bool>,
  },
}

// An explicit null must not silently disable a requested revision check.
fn revision<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
  String::deserialize(input).map(Some)
}

pub(super) fn clean_line(text: &str) -> Result<String, String> {
  let text = text.trim();
  if text.is_empty() || text.contains(['\n', '\r', '\0']) {
    return Err("Provide one nonempty line of note text.".into());
  }
  Ok(text.to_owned())
}

impl Notes {
  fn for_update(&self, id: &str, expected: Option<String>) -> Result<Change, String> {
    let index = self.find(id)?;
    let record = &self.records[index];
    if expected.is_some_and(|value| value != record.revision()) {
      return Err("This note changed. Read the notes list before retrying.".into());
    }
    Ok(Change {
      record: record.clone(),
      prior: Some(index),
    })
  }

  fn find(&self, id: &str) -> Result<usize, String> {
    self
      .records
      .iter()
      .position(|record| record.note.id == id)
      .ok_or_else(|| "Unknown note ID.".into())
  }
}

impl Review {
  pub(in crate::review) fn notes_fingerprint(&self, state: &Value) -> String {
    let notes: Vec<_> = self
      .notes
      .records
      .iter()
      .map(|record| (&record.note, record.point()))
      .collect();
    control::fingerprint(&(state, notes))
  }

  pub(in crate::review) fn agent_notes_state(&self) -> Value {
    let rows = self.note_rows();
    let selected = self
      .notes
      .selected
      .filter(|&i| rows.group(self.notes.resolved).row(i).is_some());
    json!({
      "panel": self.notes.open,
      "selected_id": selected.and_then(|i| self.notes.records.get(i)).map(|r| &r.note.id),
      "all_versions": self.notes.all,
      "resolved": self.notes.resolved,
      "open_count": rows.open.on.len(),
      "done_count": rows.done.on.len(),
      "off_cut_open_count": rows.open.off.len(),
      "off_cut_done_count": rows.done.off.len(),
      "filtered_open_count": rows.open.hidden,
      "filtered_done_count": rows.done.hidden,
      "writing": self.notes.composing(),
      "writing_point": self.notes.editor.as_ref().and_then(|edit|edit.record.point()).map(scene::NotePoint::identity),
      "marker": self.note_marker(),
      "inspecting_id": self.inspected_note().map(|(r,_)|&r.note.id),
      "pending": self.notes.saving(),
      "error": self.notes.error,
    })
  }

  pub(in crate::review) fn agent_notes(
    &mut self,
    args: Value,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    let Request::Notes(action) =
      serde_json::from_value(args).map_err(|_| "Invalid notes action or fields.")?;
    let change = match action {
      Action::List {} => {
        let notes: Vec<_> = self.notes.records.iter().enumerate().map(|(record, item)| {
          let n = &item.note;
          let a = &n.anchor;
          let (position, off) = item.locate(record, &self.tape, self.note_scope());
          json!({
            "id":n.id, "note_revision":item.revision(), "text":n.text, "resolved":n.resolved,
            "segment_id":a.segment_id, "source_ms":a.source_ms, "source_file":a.source_file,
            "original_revision":item.original_revision(),
            "original_actor":item.origin.as_ref().map(|origin| &origin.actor),
            "off_cut_reason":off,
            "original_point":item.point().map(scene::NotePoint::identity),
            "current_point":position.and_then(|p|p.point),
            "filtered_out":position.is_some() && !self.notes.all && !item.in_scope(&self.tape, self.note_scope()),
            "original_scope":a.scope, "original_shot":a.shot, "original_timeline_ms":a.timeline_ms,
            "original_sequence_id":a.sequence_id, "original_shot_id":a.shot_id,
            "original_draft":a.draft, "edge":a.edge, "on_tape":position.is_some(),
            "current_sequence_id":position.and(self.tape.sequence_id.as_deref()),
            "current_shot_id":position.and_then(|at|self.tape.placements.shot_id(at.key)),
            "current_tape_ms":position.map(|at|at.tape_ms),
          })
        }).collect();
        return Ok(Value::Array(notes));
      }
      Action::Export {} => {
        if self.comparison.adjusted() {
          return Err("Apply or reset the cut before exporting notes.".into());
        }
        let rows = self.note_rows();
        let json = self
          .notes
          .handoff(
            &self.tape,
            self.note_scope(),
            self.note_draft(),
            &rows.open.on,
          )
          .ok_or("No open notes in the current filter.")?;
        return serde_json::from_str(&json).map_err(|_| "Could not prepare notes.".into());
      }
      Action::Panel {
        open,
        all_versions,
        resolved,
      } => {
        if self.notes.open != open {
          self.toggle_notes(window, cx);
        }
        if let Some(all) = all_versions {
          self.notes.all = all;
        }
        if let Some(done) = resolved {
          self.notes.resolved = done;
        }
        self.notes.feedback.clear();
        self.note_scroll.scroll_to_item(0);
        return Ok(self.agent_notes_state());
      }
      _ if !self.note_available() => {
        return Err("Cannot change notes during another operation.".into());
      }
      Action::Previous {} | Action::Next {} => {
        if self.comparison.adjusted() {
          return Err("Apply or reset the cut first.".into());
        }
        let record = self
          .step_note(matches!(action, Action::Next {}), window, cx)
          .ok_or("No note in that direction in the current filter.")?;
        return Ok(json!({"id":self.notes.records[record].note.id}));
      }
      Action::Inspect { id } => {
        let index = self.notes.find(&id)?;
        let at = self.inspect_note(index, window, cx)?;
        return Ok(
          json!({"id":id, "tape_ms":at.tape_ms, "placement_id":self.notes.records[index].point().map(|p|&p.placement_id)}),
        );
      }
      Action::Original { id } => {
        let index = self.notes.find(&id)?;
        let at = self.preview_original_note(index, window, cx)?;
        return Ok(json!({"id":id, "revision":self.tape.historical,"tape_ms":at.tape_ms}));
      }
      Action::Jump { id } => {
        if self.comparison.adjusted() {
          return Err("Apply or reset the cut first.".into());
        }
        let record = self.notes.find(&id)?;
        let item = &self.notes.records[record];
        let at = item
          .position(record, &self.tape, self.note_scope())
          .ok_or("This frame is missing or ambiguous in the current sequence.")?;
        self.notes.all |= !item.in_scope(&self.tape, self.note_scope());
        self.jump_note(at, window, cx);
        return Ok(json!({"id":id}));
      }
      Action::Add {
        text,
        point,
        placement_id,
      } => {
        let text = clean_line(&text)?;
        if placement_id.is_some() && point.is_none() {
          return Err("Specify a Program point with placement_id.".into());
        }
        if point.is_some() && self.snapshot.playing {
          return Err("Pause before attaching a Program point.".into());
        }
        self.pause_for_note(cx);
        let mut record = self.capture_note(point.map(|point| (point, placement_id.as_deref())))?;
        record.note.text = text;
        Change {
          record,
          prior: None,
        }
      }
      Action::Update { id, text, if_note } => {
        let mut change = self.notes.for_update(&id, if_note)?;
        change.record.note.text = clean_line(&text)?;
        change
      }
      Action::Resolve {
        id,
        resolved,
        if_note,
      } => {
        let mut change = self.notes.for_update(&id, if_note)?;
        change.record.note.resolved = resolved;
        change
      }
    };
    let result = json!({"id":change.record.note.id, "note_revision":change.record.revision()});
    self.notes.reveal_after_save = change.prior.is_none();
    self.publish_note(change);
    Ok(result)
  }
}
