//! Project usage follows each working cut, including tabs parked in the background.
//! A detached history preview must not change the library's usage filters.
use super::*;
use serde::Serialize;
use std::{collections::HashMap, ops::Range};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(in crate::review) struct Placement {
  pub sequence_id: String,
  pub shot_id: String,
  pub shot: usize,
  pub retained: Range<u64>,
}

#[derive(Default, PartialEq, Eq)]
pub(in crate::review) enum ClipUses {
  #[default]
  Folder,
  Project(HashMap<String, Vec<Placement>>),
}

impl ClipUses {
  pub(in crate::review) fn placements(&self, clip: &Clip) -> Option<&[Placement]> {
    match self {
      Self::Folder => None,
      Self::Project(map) => Some(map.get(&clip.segment_id).map_or(&[], Vec::as_slice)),
    }
  }

  pub(in crate::review) fn used(&self, clip: &Clip) -> bool {
    self
      .placements(clip)
      .map_or_else(|| !clip.used_in.is_empty(), |uses| !uses.is_empty())
  }
}
impl Review {
  pub(super) fn working_tape(&self, id: &str) -> Option<&tape::SourceTape> {
    let tape = if self.tape.sequence_id.as_deref() == Some(id) && !self.comparing_versions() {
      &self.tape
    } else {
      &self.tabs.get(id)?.tape
    };
    if tape.historical.is_some() {
      return tape.preview_return.as_ref().map(|saved| &saved.tape);
    }
    Some(tape)
  }

  pub(in crate::review) fn clip_uses(&self) -> ClipUses {
    let Some(project) = &self.project else {
      return ClipUses::Folder;
    };
    let mut map: HashMap<String, Vec<Placement>> = HashMap::new();
    for sequence in &project.sequences {
      let id = &sequence.sequence_id;
      let add = |(row, (clip_id, shot_id, retained)): (usize, (&str, &str, Range<u64>))| {
        map.entry(clip_id.to_owned()).or_default().push(Placement {
          sequence_id: id.clone(),
          shot_id: shot_id.to_owned(),
          shot: row + 1,
          retained,
        });
      };
      if let Some(tape) = self.working_tape(id) {
        let clips = &self.library.clips;
        tape
          .shots()
          .map(|(key, retained)| {
            let clip = &clips[tape.placements.source(key)];
            (
              clip.segment_id.as_str(),
              tape.shot_name(clips, key),
              retained,
            )
          })
          .enumerate()
          .for_each(add);
      } else if let Some((edit, _)) = self.latest_edit(id) {
        edit.retained_shots().enumerate().for_each(add);
      } else {
        sequence
          .shots
          .iter()
          .map(|s| (s.clip_id.as_str(), s.shot_id.as_str(), s.start_ms..s.end_ms))
          .enumerate()
          .for_each(add);
      }
    }
    ClipUses::Project(map)
  }

  // While the library is visible, retain the index between playback frames.
  // An agent can still change the contents of parked timelines.
  pub(in crate::review) fn refresh_library_uses(&mut self, cx: &mut Context<Self>) {
    if self.preview.is_some() || self.project.is_none() || self.loading {
      return;
    }
    // The parked clip list still owns its filters. Refresh its usage on
    // return and update only the displayed recording while Files is open.
    if self.files.active() {
      self.refresh_file_shots(cx);
      return;
    }
    let next = self.clip_uses();
    if next == self.library_uses {
      return;
    }
    self.library_uses = next;
    if self.usage != Usage::All {
      self.filter_near(cx, false, self.selected);
    }
    cx.notify();
  }
}
