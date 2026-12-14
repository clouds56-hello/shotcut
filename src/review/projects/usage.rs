//! Project usage follows each working cut, including tabs parked in the background.
//! A detached history preview must not change the library's usage filters.
use super::*;
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(in crate::review) struct Placement {
  pub sequence_id: String,
  pub shot_id: String,
  pub shot: usize,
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

  pub(in crate::review) fn description(&self, clip: &Clip) -> String {
    if !self.used(clip) {
      return "Unused".into();
    }
    match self.placements(clip) {
      Some(uses) => uses
        .iter()
        .map(|p| {
          format!(
            "Used in {}  ·  {:02}   {}",
            p.sequence_id, p.shot, p.shot_id
          )
        })
        .collect::<Vec<_>>()
        .join("\n"),
      None => clip
        .used_in
        .iter()
        .map(|name| name.replace('_', " "))
        .collect::<Vec<_>>()
        .join(" · "),
    }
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
      let add = |(row, (clip_id, shot_id)): (usize, (&str, &str))| {
        map.entry(clip_id.to_owned()).or_default().push(Placement {
          sequence_id: id.clone(),
          shot_id: shot_id.to_owned(),
          shot: row + 1,
        });
      };
      if let Some(tape) = self.working_tape(id) {
        let clips = &self.library.clips;
        tape
          .keys()
          .map(|key| {
            let clip = &clips[tape.placements.source(key)];
            (clip.segment_id.as_str(), tape.shot_name(clips, key))
          })
          .enumerate()
          .for_each(add);
      } else if let Some((edit, _)) = self.latest_edit(id) {
        edit.shot_ids().enumerate().for_each(add);
      } else {
        sequence
          .shots
          .iter()
          .map(|s| (s.clip_id.as_str(), s.shot_id.as_str()))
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
