//! One event per placement and one per overlap. Events are built alongside
//! the tape map so a trim, a changed speed or a branch switch replaces both.
use super::SourceTape;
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
      let span = self.record(timing);
      span.start + (span.end - span.start) / 2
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
