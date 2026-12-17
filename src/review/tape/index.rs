//! One event per placement and one per overlap. Events are built alongside
//! the tape map so a trim, a changed speed or a branch switch replaces both.
use super::{ClipMarker, Context, Review, SourceTape, studio};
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
  pub(in crate::review) fn clip_markers(&self) -> &[ClipMarker] {
    &self.map.markers
  }

  /// Two inputs can share a record time. Prefer the viewed shot and the
  /// selected source point among simultaneous markers on the same input.
  pub(in crate::review) fn marker_at(
    &self,
    time: u64,
    row: Option<usize>,
    selected: Option<usize>,
  ) -> Option<usize> {
    let markers = self.clip_markers();
    let end = markers.partition_point(|m| m.tape_ms <= time);
    let start = markers[..end].partition_point(|m| m.tape_ms < time);
    (start..end)
      .min_by_key(|&i| {
        let marker = &markers[i];
        (Some(marker.row) != row, Some(marker.point) != selected)
      })
      .or_else(|| {
        let row = row?;
        let from = self.timing().start_ms(row);
        (0..start)
          .rev()
          .take_while(|&i| markers[i].tape_ms >= from)
          .find(|&i| markers[i].row == row && markers[i].tape_end_ms.is_some_and(|end| time < end))
      })
      .or_else(|| {
        // A timecode seek lands at the start of the output frame, while a
        // metadata point can be between frame boundaries. Keep the two in
        // sync without extending a ranged marker beyond its exclusive end.
        let row = row?;
        if time >= self.duration() {
          return None;
        }
        use crate::render::clock::{frame_at, frame_start};
        let frame = frame_at(time);
        let from = markers.partition_point(|m| m.tape_ms < frame_start(frame));
        let until = markers.partition_point(|m| m.tape_ms < frame_start(frame + 1));
        (from..until)
          .filter(|&i| markers[i].row == row && markers[i].tape_end_ms.is_none())
          .min_by_key(|&i| {
            (
              markers[i].tape_ms.abs_diff(time),
              Some(markers[i].point) != selected,
            )
          })
      })
  }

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
  pub(in crate::review) fn current_index_marker(&self) -> Option<usize> {
    self
      .tape
      .marker_at(self.tape_position(), self.current_row(), self.point_index)
  }

  pub(in crate::review) fn seek_index_marker(
    &mut self,
    index: usize,
    inspect: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    let marker = *self
      .tape
      .clip_markers()
      .get(index)
      .ok_or("Unknown clip marker.")?;
    self.follow_shot_side(marker.row, marker.tape_ms);
    self.clear_skim(cx);
    if inspect {
      self.reveal_index(studio::IndexFilter::Markers, index, cx);
    }
    self.seek_tape(marker.tape_ms, 0., cx);
    self.point_index = Some(marker.point);
    self.studio.index_focus.set(None);
    Ok(())
  }

  pub(super) fn reveal_index(
    &mut self,
    filter: studio::IndexFilter,
    index: usize,
    cx: &mut Context<Self>,
  ) {
    self.assets.close_dock();
    self.set_panels(Some(true), None);
    self.studio.set_pool_mode(studio::PoolMode::Index);
    self.studio.index_filter = filter;
    if self
      .index_rows(&self.tape, filter, true, cx)
      .position(index)
      .is_none()
    {
      self.pool_search.update(cx, |search, cx| search.clear(cx));
    }
  }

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
      self.inspect_shot_section(
        if event.transition.is_some() {
          studio::Section::Transition
        } else {
          studio::Section::Overview
        },
        cx,
      );
    }
    self.seek_tape(event.seek_ms(self.tape.timing()), 0., cx);
    self.clear_skim(cx);
    Ok(())
  }
}
