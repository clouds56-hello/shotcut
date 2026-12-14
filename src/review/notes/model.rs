#[cfg(test)]
mod tests;

use super::*;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Scope {
  Source,
  Picks,
  Sequence,
  Edit { version: u64 },
}

impl Scope {
  pub(super) fn label(self) -> String {
    match self {
      Self::Source => "Source".into(),
      Self::Picks => "Picks".into(),
      Self::Sequence => "Sequence".into(),
      Self::Edit { version } => format!("v{version}"),
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Edge {
  Outgoing,
  Incoming,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Anchor {
  pub scope: Scope,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub sequence_id: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub shot_id: Option<String>,
  pub segment_id: String,
  pub source_collection: String,
  pub source_file: String,
  pub start_ms: u64,
  pub end_ms: u64,
  pub source_ms: u64,
  pub timeline_ms: Option<u64>,
  pub shot: Option<usize>,
  pub edge: Option<Edge>,
  pub draft: bool,
}

impl Anchor {
  pub(super) fn new(clip: &Clip, source_ms: u64, scope: Scope) -> Self {
    Self {
      scope,
      sequence_id: None,
      shot_id: None,
      segment_id: clip.segment_id.clone(),
      source_collection: clip.source_collection.clone(),
      source_file: clip.source_file.clone(),
      start_ms: clip.start_ms,
      end_ms: clip.end_ms,
      source_ms,
      timeline_ms: None,
      shot: None,
      edge: None,
      draft: false,
    }
  }

  fn matches(&self, clip: &Clip) -> bool {
    self.segment_id == clip.segment_id
      && self.source_collection == clip.source_collection
      && self.source_file == clip.source_file
      && self.start_ms == clip.start_ms
      && self.end_ms == clip.end_ms
      && (self.start_ms..self.end_ms).contains(&self.source_ms)
      && !matches!(self.scope, Scope::Edit { version: 0 })
      && self.shot_id.as_ref().is_none_or(|id| !id.trim().is_empty())
      && self
        .sequence_id
        .as_ref()
        .is_none_or(|id| !id.trim().is_empty())
      && (self.scope != Scope::Sequence || self.sequence_id.is_some())
      && match self.scope {
        Scope::Source => {
          self.shot.is_none()
            && self.shot_id.is_none()
            && self.sequence_id.is_none()
            && self.timeline_ms.is_none()
            && self.edge.is_none()
        }
        _ => self.shot.is_some_and(|n| n > 0) && self.timeline_ms.is_some(),
      }
  }

  pub(super) fn label(&self) -> String {
    let mut text = self.scope.label();
    if let Some(id) = &self.sequence_id {
      text.push(' ');
      text.push_str(id);
    }
    if self.draft {
      text.push('*');
    }
    if let Some(edge) = self.edge {
      text.push_str(match edge {
        Edge::Outgoing => " · Out",
        Edge::Incoming => " · In",
      });
    }
    text
  }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Note {
  pub schema_version: u32,
  pub id: String,
  pub anchor: Anchor,
  pub text: String,
  pub resolved: bool,
}

impl Note {
  pub(super) fn new(anchor: Anchor) -> Self {
    Self {
      schema_version: 1,
      id: store::new_id(),
      anchor,
      text: String::new(),
      resolved: false,
    }
  }

  fn valid(&self, id: &str, clip: &Clip) -> bool {
    self.schema_version == 1
      && self.id == id
      && self.anchor.matches(clip)
      && !self.text.trim().is_empty()
      && !self.text.contains(['\n', '\r', '\0'])
  }
}

#[derive(Clone)]
pub(super) struct Record {
  pub index: usize,
  pub note: Note,
}

#[derive(Clone, Copy)]
pub(super) struct Position {
  pub record: usize,
  pub key: usize,
  pub row: usize,
  pub source_ms: u64,
  pub tape_ms: u64,
}

impl Record {
  pub(super) fn in_scope(&self, tape: &tape::SourceTape, scope: Scope) -> bool {
    self.note.anchor.scope == scope && self.note.anchor.sequence_id == tape.sequence_id
  }

  // Never move a note to another use of the same clip when its original
  // placement was trimmed or removed. Legacy anchors and source notes can
  // follow a frame only if exactly one visible placement contains it.
  pub(super) fn position(
    &self,
    record: usize,
    tape: &tape::SourceTape,
    scope: Scope,
  ) -> Option<Position> {
    let anchor = &self.note.anchor;
    if anchor.sequence_id.is_some()
      && tape.sequence_id.is_some()
      && anchor.sequence_id != tape.sequence_id
    {
      return None;
    }
    let match_shot = scope != Scope::Source && anchor.sequence_id == tape.sequence_id;
    let source_ms = anchor.source_ms;
    let mut matches = tape.placements.keys_for(self.index).filter_map(|key| {
      if match_shot
        && anchor.shot_id.is_some()
        && anchor.shot_id.as_deref() != tape.placements.shot_id(key)
      {
        return None;
      }
      let (row, tape_ms) = tape.note_position(key, source_ms, anchor.timeline_ms)?;
      Some(Position {
        record,
        key,
        row,
        source_ms,
        tape_ms,
      })
    });
    let at = matches.next()?;
    matches.next().is_none().then_some(at)
  }
}

impl Notes {
  pub(in crate::review) fn load(root: &Path, clips: &[Clip]) -> Self {
    Self::load_with_history(root, clips, &cut::Book::default())
  }

  pub(in crate::review) fn load_with_history(
    root: &Path,
    clips: &[Clip],
    book: &cut::Book,
  ) -> Self {
    let mut notes = Self::default();
    let Ok(mut files) = store::load::<Note>(root) else {
      notes.error = Some("Could not read review notes. Check the folder and refresh.".into());
      return notes;
    };
    let Ok(embedded) = book.notes() else {
      notes.error = Some("Could not read sequence notes.".into());
      return notes;
    };
    files.retain(|(key, entry)| {
      !embedded.contains_key(key)
        && !entry
          .as_ref()
          .ok()
          .and_then(|n| n.anchor.sequence_id.as_deref())
          .is_some_and(|id| book.contains(id))
    });
    for (key, body) in embedded {
      files.push((
        key,
        serde_json::from_str(&body).map_err(std::io::Error::other),
      ));
    }
    let indices: HashMap<_, _> = clips
      .iter()
      .enumerate()
      .map(|(index, clip)| (clip.segment_id.as_str(), index))
      .collect();
    let count = files.len();
    for (id, entry) in files {
      if let Ok(note) = entry
        && let Some(&index) = indices.get(note.anchor.segment_id.as_str())
        && note.valid(&id, &clips[index])
      {
        notes.records.push(Record { index, note });
      }
    }
    let invalid = count - notes.records.len();
    if invalid > 0 {
      notes.error = Some(format!(
        "Skipped {invalid} unreadable or mismatched review notes. Original files kept."
      ));
    }
    notes
  }

  pub(super) fn positions(
    &self,
    tape: &tape::SourceTape,
    scope: Scope,
    resolved: bool,
  ) -> Vec<Position> {
    let mut result: Vec<_> = self
      .records
      .iter()
      .enumerate()
      .filter_map(|(record, item)| {
        if item.note.resolved != resolved || (!self.all && !item.in_scope(tape, scope)) {
          return None;
        }
        item.position(record, tape, scope)
      })
      .collect();
    result.sort_unstable_by_key(|at| (at.tape_ms, at.record));
    result
  }
}

// A shared note reports where the frame is now, and where the reviewer
// first saw it. Internal metadata paths and collection names stay local.
#[derive(Serialize)]
struct SharedNote<'a> {
  id: &'a str,
  text: &'a str,
  segment_id: &'a str,
  source_file: &'a str,
  source_ms: u64,
  shot: Option<usize>,
  #[serde(skip_serializing_if = "Option::is_none")]
  shot_id: Option<&'a str>,
  timeline_ms: Option<u64>,
  original_scope: Scope,
  original_timeline_ms: Option<u64>,
  original_shot: Option<usize>,
  #[serde(skip_serializing_if = "Option::is_none")]
  original_shot_id: Option<&'a str>,
  #[serde(skip_serializing_if = "Option::is_none")]
  original_sequence_id: Option<&'a str>,
  original_draft: bool,
  edge: Option<Edge>,
}

#[derive(Serialize)]
struct Handoff<'a> {
  schema_version: u32,
  scope: Scope,
  #[serde(skip_serializing_if = "Option::is_none")]
  sequence_id: Option<&'a str>,
  draft: bool,
  notes: Vec<SharedNote<'a>>,
}

impl Notes {
  pub(super) fn handoff(
    &self,
    tape: &tape::SourceTape,
    scope: Scope,
    draft: bool,
    positions: &[Position],
  ) -> Option<String> {
    let preview = scope != Scope::Source;
    let notes: Vec<_> = positions
      .iter()
      .filter_map(|at| {
        let note = &self.records[at.record].note;
        let anchor = &note.anchor;
        (!note.resolved).then_some(SharedNote {
          id: &note.id,
          text: &note.text,
          segment_id: &anchor.segment_id,
          source_file: &anchor.source_file,
          source_ms: at.source_ms,
          shot: preview.then_some(at.row + 1),
          shot_id: tape.placements.shot_id(at.key),
          timeline_ms: preview.then_some(at.tape_ms),
          original_scope: anchor.scope,
          original_timeline_ms: anchor.timeline_ms,
          original_shot: anchor.shot,
          original_shot_id: anchor.shot_id.as_deref(),
          original_sequence_id: anchor.sequence_id.as_deref(),
          original_draft: anchor.draft,
          edge: anchor.edge,
        })
      })
      .collect();
    if notes.is_empty() {
      return None;
    }
    serde_json::to_string_pretty(&Handoff {
      schema_version: 1,
      scope,
      sequence_id: tape.sequence_id.as_deref(),
      draft,
      notes,
    })
    .ok()
  }
}
