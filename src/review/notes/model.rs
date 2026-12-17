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
pub(super) struct Origin {
  pub revision: Option<u64>,
  pub actor: String,
  pub attachment: Attachment,
}

#[derive(Clone)]
pub(super) enum Attachment {
  Frame,
  Point(scene::NotePoint),
  Unreadable,
}

#[derive(Clone)]
pub(super) struct Record {
  // The creation event and its optional point stay outside the legacy body.
  pub origin: Option<Origin>,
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
  pub point: Option<scene::ProjectedPoint>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum OffCut {
  ShotRemoved,
  SourceReplaced,
  FrameTrimmed,
  Ambiguous,
  Unmapped,
  UnreadablePoint,
  #[serde(untagged)]
  Layer(scene::PointLoss),
}

impl OffCut {
  pub(super) fn label(self) -> &'static str {
    match self {
      Self::ShotRemoved => "Shot removed",
      Self::SourceReplaced => "Source replaced",
      Self::FrameTrimmed => "Frame trimmed",
      Self::Ambiguous => "Multiple matches",
      Self::Unmapped => "Frame unavailable",
      Self::UnreadablePoint => "Unreadable point",
      Self::Layer(reason) => reason.label(),
    }
  }
}

impl Record {
  pub(super) fn point(&self) -> Option<&scene::NotePoint> {
    match &self.origin.as_ref()?.attachment {
      Attachment::Point(point) => Some(point),
      _ => None,
    }
  }

  pub(super) fn revision(&self) -> String {
    match self.point() {
      Some(p) => control::fingerprint(&(&self.note, p)),
      None => control::fingerprint(&self.note),
    }
  }

  pub(super) fn original_revision(&self) -> Option<u64> {
    self.origin.as_ref()?.revision
  }

  // Only a note owned by this sequence can be off its cut. In particular,
  // an ambiguous source note and another timeline's notes stay in their library.
  fn off_cut(&self, tape: &tape::SourceTape) -> Option<OffCut> {
    let anchor = &self.note.anchor;
    if tape.sequence_id.is_none() || tape.sequence_id != anchor.sequence_id {
      return None;
    }
    let mut reason = OffCut::ShotRemoved;
    let mut found = false;
    for (key, range) in tape.shots() {
      if let Some(id) = anchor.shot_id.as_deref() {
        if tape.placements.shot_id(key) != Some(id) {
          continue;
        }
        if tape.placements.source(key) != self.index {
          return Some(OffCut::SourceReplaced);
        }
      } else if tape.placements.source(key) != self.index {
        continue;
      }
      if range.contains(&anchor.source_ms) {
        if found {
          return Some(OffCut::Ambiguous);
        }
        found = true;
        reason = OffCut::Unmapped;
      } else if !found {
        reason = OffCut::FrameTrimmed;
      }
    }
    Some(reason)
  }

  pub(super) fn in_scope(&self, tape: &tape::SourceTape, scope: Scope) -> bool {
    self.note.anchor.scope == scope && self.note.anchor.sequence_id == tape.sequence_id
  }

  pub(super) fn locate(
    &self,
    record: usize,
    tape: &tape::SourceTape,
    scope: Scope,
  ) -> (Option<Position>, Option<OffCut>) {
    if self
      .origin
      .as_ref()
      .is_some_and(|o| matches!(o.attachment, Attachment::Unreadable))
    {
      let reason =
        (self.note.anchor.sequence_id == tape.sequence_id).then_some(OffCut::UnreadablePoint);
      return (None, reason);
    }
    if self.point().is_some() && self.note.anchor.sequence_id != tape.sequence_id {
      return (None, None);
    }
    let Some(mut at) = self.frame_position(record, tape, scope) else {
      return (None, self.off_cut(tape));
    };
    if let Some(point) = self.point() {
      match point.project(tape, at.tape_ms) {
        Ok(p) => at.point = Some(p),
        Err(reason) => return (None, Some(OffCut::Layer(reason))),
      }
    }
    (Some(at), None)
  }

  pub(super) fn position(
    &self,
    record: usize,
    tape: &tape::SourceTape,
    scope: Scope,
  ) -> Option<Position> {
    self.locate(record, tape, scope).0
  }

  // Never move a note to another use of the same clip when its original
  // placement was trimmed or removed. Legacy anchors and source notes can
  // follow a frame only if exactly one visible placement contains it.
  fn frame_position(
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
        point: None,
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
    let files = files
      .into_iter()
      .map(|(key, item)| (key, item, None))
      .chain(embedded.into_iter().map(|(key, row)| {
        // Corruption in optional geometry must never hide the actual
        // comment or silently downgrade it into a different kind of note.
        let attachment = match row.point {
          None => Attachment::Frame,
          Some(body) => match serde_json::from_str::<scene::NotePoint>(&body) {
            Ok(point) if point.valid() => Attachment::Point(point),
            _ => Attachment::Unreadable,
          },
        };
        let item = serde_json::from_str::<Note>(&row.body)
          .map_err(std::io::Error::other)
          .and_then(|note| {
            if note.anchor.sequence_id.as_deref() == Some(&row.sequence_id) {
              Ok(note)
            } else {
              Err(std::io::Error::other("Note belongs to another sequence"))
            }
          });
        (
          key,
          item,
          Some(Origin {
            revision: row.revision,
            actor: row.actor,
            attachment,
          }),
        )
      }));
    let indices: HashMap<_, _> = clips
      .iter()
      .enumerate()
      .map(|(index, clip)| (clip.segment_id.as_str(), index))
      .collect();
    let mut count = 0;
    for (id, entry, origin) in files {
      count += 1;
      if let Ok(note) = entry
        && let Some(&index) = indices.get(note.anchor.segment_id.as_str())
        && note.valid(&id, &clips[index])
      {
        notes.records.push(Record {
          index,
          note,
          origin,
        });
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

  // The timeline, transport and panel all draw the same notes on each
  // playback frame. Rebuild once per edit or filter change, never per widget.
  pub(super) fn rows(&self, tape: &tape::SourceTape, scope: Scope) -> std::sync::Arc<Rows> {
    let mut cache = self.cached.borrow_mut();
    if let Some(rows) = &*cache
      && rows.clock.same_instance(tape.timing())
      && rows.sequence_id == tape.sequence_id
      && rows.scope == scope
      && rows.all == self.all
    {
      return rows.clone();
    }

    let mut rows = Rows {
      clock: tape.timing().clone(),
      sequence_id: tape.sequence_id.clone(),
      scope,
      all: self.all,
      open: Group::default(),
      done: Group::default(),
    };
    for (index, item) in self.records.iter().enumerate() {
      let group = if item.note.resolved {
        &mut rows.done
      } else {
        &mut rows.open
      };
      let (at, off) = item.locate(index, tape, scope);
      if let Some(at) = at {
        if self.all || item.in_scope(tape, scope) {
          group.on.push(at);
        } else {
          group.hidden += 1;
        }
      } else if let Some(reason) = off {
        group.off.push((index, reason));
      }
    }
    for group in [&mut rows.open, &mut rows.done] {
      group.on.sort_unstable_by_key(|at| (at.tape_ms, at.record));
      group.off.sort_unstable_by_key(|&(index, _)| {
        let record = &self.records[index];
        (
          std::cmp::Reverse(record.original_revision()),
          record.note.anchor.timeline_ms,
          index,
        )
      });
    }
    let rows = std::sync::Arc::new(rows);
    *cache = Some(rows.clone());
    rows
  }
}

pub(super) struct Rows {
  clock: crate::timing::Timeline,
  sequence_id: Option<String>,
  scope: Scope,
  all: bool,
  pub open: Group,
  pub done: Group,
}

impl Rows {
  pub(super) fn group(&self, resolved: bool) -> &Group {
    if resolved { &self.done } else { &self.open }
  }
}

#[derive(Default)]
pub(super) struct Group {
  pub on: Vec<Position>,
  pub off: Vec<(usize, OffCut)>,
  pub hidden: usize,
}

impl Group {
  pub(super) fn visible(&self) -> usize {
    self.on.len() + self.off.len()
  }

  pub(super) fn row(&self, index: usize) -> Option<usize> {
    self.on.iter().position(|p| p.record == index).or_else(|| {
      // One section heading between the two sets of notes.
      self
        .off
        .iter()
        .position(|&(i, _)| i == index)
        .map(|row| self.on.len() + 1 + row)
    })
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
  #[serde(skip_serializing_if = "Option::is_none")]
  placement_id: Option<&'a str>,
  #[serde(skip_serializing_if = "Option::is_none")]
  program_point: Option<[f32; 2]>,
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
          placement_id: self.records[at.record]
            .point()
            .map(|p| p.placement_id.as_str()),
          program_point: at.point.map(|p| p.point),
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
