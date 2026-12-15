//! One event per placement and one per overlap. Events are built alongside
//! the tape map so a trim, a changed speed or a branch switch replaces both.
use super::{Context, Review, SourceTape, studio};
use crate::timing::{Timeline, TransitionKind};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::review) struct EditEvent {
  // Transitions belong to the outgoing placement.
  pub(in crate::review) row: usize,
  pub(in crate::review) transition: Option<TransitionKind>,
  // First instant at which this event owns the highlight. The record range
  // includes overlaps, so it cannot also serve as the selection interval.
  pub(super) first_ms: u64,
}

impl EditEvent {
  pub(in crate::review) fn record(self, timing: &Timeline) -> Range<u64> {
    let start_row = self.row + usize::from(self.transition.is_some());
    timing.start_ms(start_row)..timing.end_ms(self.row)
  }

  pub(in crate::review) fn seek_ms(self, timing: &Timeline) -> u64 {
    if self.transition.is_some() {
      timing.transition_midpoint(self.row)
    } else {
      self.first_ms
    }
  }
}

impl SourceTape {
  pub(in crate::review) fn events(&self) -> &[EditEvent] {
    &self.map.events
  }

  pub(in crate::review) fn event_at(&self, position: u64) -> Option<usize> {
    self
      .events()
      .partition_point(|e| e.first_ms <= position)
      .checked_sub(1)
  }

  pub(in crate::review) fn shot_key(&self, row: usize) -> usize {
    self.map.entries()[row].index
  }
}

impl Review {
  pub(in crate::review) fn require_sequence_seek(&self) -> Result<(), String> {
    if self.preview.is_none()
      || self.comparison.active()
      || self.tape.dragging()
      || self.scrub.is_some()
      || self.notes.composing()
      || self.notes.saving()
    {
      return Err("Finish the current interaction and use a single sequence viewer.".into());
    }
    Ok(())
  }

  pub(in crate::review) fn seek_event(
    &mut self,
    event: EditEvent,
    inspect: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    if inspect {
      self.set_panels(None, Some(true));
      self.studio.section = if event.transition.is_some() {
        studio::Section::Transition
      } else {
        studio::Section::Overview
      };
    }
    self.seek_tape(event.seek_ms(self.tape.timing()), 0., cx);
    self.clear_skim(cx);
    Ok(())
  }
}
