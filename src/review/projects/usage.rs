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

// Spatial inputs are referenced by the outer placement, including every
// picture source inside a pinned revision. They have no V1 shot number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct Pin {
  pub sequence_id: String,
  pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(in crate::review) struct LayerUse {
  pub(super) sequence_id: String,
  pub(super) track: String,
  pub(super) placement: String,
  pub(super) start_ms: u64,
  pub(super) end_ms: u64,
  pub(super) hidden: bool,
  pub(super) pin: Option<Pin>,
  pub(in crate::review) usage_id: String,
}

impl LayerUse {
  // One reference per outer placement, even when the same clip supplies
  // several pictures in a pinned child. Do not hash the decoded artwork.
  pub(in crate::review) fn link<'a>(
    sequence: &str,
    track: &crate::scene::Track,
    p: &'a crate::scene::Placement,
  ) -> Option<(Self, Vec<&'a str>)> {
    let mut inputs = p.source.inputs();
    if inputs.is_empty() {
      return None;
    }
    inputs.sort_unstable();
    inputs.dedup();
    let pin = match &p.source {
      crate::scene::Source::Sequence { snapshot } => Some(Pin {
        sequence_id: snapshot.sequence_id.clone(),
        revision: snapshot.revision,
      }),
      _ => None,
    };
    let hidden = track.hidden || p.surface.hidden;
    let usage_id = control::fingerprint(&(
      sequence, &track.id, &p.id, p.start_ms, p.end_ms, &p.time, hidden, &pin, &inputs,
    ));
    Some((
      Self {
        sequence_id: sequence.to_owned(),
        track: track.id.clone(),
        placement: p.id.clone(),
        start_ms: p.start_ms,
        end_ms: p.end_ms,
        hidden,
        pin,
        usage_id,
      },
      inputs,
    ))
  }
}

#[derive(Default, PartialEq, Eq)]
pub(in crate::review) enum ClipUses {
  #[default]
  Folder,
  Project {
    shots: HashMap<String, Vec<Placement>>,
    layers: HashMap<String, Vec<LayerUse>>,
  },
}

impl ClipUses {
  pub(in crate::review) fn placements(&self, clip: &Clip) -> Option<&[Placement]> {
    match self {
      Self::Folder => None,
      Self::Project { shots, .. } => Some(shots.get(&clip.segment_id).map_or(&[], Vec::as_slice)),
    }
  }

  pub(in crate::review) fn layers(&self, clip: &Clip) -> &[LayerUse] {
    match self {
      Self::Folder => &[],
      Self::Project { layers, .. } => layers.get(&clip.segment_id).map_or(&[], Vec::as_slice),
    }
  }

  pub(in crate::review) fn used(&self, clip: &Clip) -> bool {
    self.placements(clip).map_or_else(
      || !clip.used_in.is_empty(),
      |uses| !uses.is_empty() || !self.layers(clip).is_empty(),
    )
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
    let mut layers: HashMap<String, Vec<LayerUse>> = HashMap::new();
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
      let stage = if let Some(tape) = self.working_tape(id) {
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
        tape.recipe.scene.as_deref()
      } else if let Some((edit, _)) = self.latest_edit(id) {
        edit.retained_shots().enumerate().for_each(add);
        edit.effects.scene.as_deref()
      } else {
        sequence
          .shots
          .iter()
          .map(|s| (s.clip_id.as_str(), s.shot_id.as_str(), s.start_ms..s.end_ms))
          .enumerate()
          .for_each(add);
        None
      };
      for track in stage.into_iter().flat_map(|stage| &stage.tracks) {
        for p in &track.placements {
          if let Some((link, inputs)) = LayerUse::link(id, track, p) {
            for clip_id in inputs {
              layers
                .entry(clip_id.to_owned())
                .or_default()
                .push(link.clone());
            }
          }
        }
      }
    }
    ClipUses::Project { shots: map, layers }
  }

  // All three browsers share the working placements. Rebuild on edits,
  // never per playback frame. Return true when Clips was filtered here.
  pub(in crate::review) fn refresh_library_uses(&mut self, cx: &mut Context<Self>) -> bool {
    if self.project.is_none() || self.loading {
      return false;
    }
    let next = self.clip_uses();
    if next == self.library_uses {
      return false;
    }
    self.library_uses = next;
    self.refresh_file_usage(cx);
    cx.notify();
    if self.usage == Usage::All {
      return false;
    }
    // A parked Source Tape must keep its position and its own filter.
    if let Some(saved) = self
      .preview
      .as_mut()
      .or_else(|| self.files.saved_review_mut())
    {
      saved.refilter = true;
      false
    } else {
      self.filter_near(cx, false, self.selected);
      true
    }
  }
}
