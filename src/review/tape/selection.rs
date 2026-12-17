//! Transient In and Out points in output time. A range can cross shots,
//! include a hold, or start in the middle of a transition.
use super::*;
use crate::render::clock::Grid;
use marks::{Mark, Marks};
use serde_json::{Value, json};
use std::ops::Range;
mod drag;
mod view;
pub(super) use drag::Handle;
pub(super) use view::RulerMarks;
pub(in crate::review) use view::{GRIP, grips};

pub(super) const MARK_COLOR: u32 = 0xffbe63;

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::review) enum TimelineMarks {
  State {},
  In {},
  Out {},
  GoIn {},
  GoOut {},
  ClearIn {},
  ClearOut {},
  Clear {},
  Set { start_ms: u64, end_ms: u64 },
  Adjust { edge: Mark, tape_ms: u64 },
  Shot {},
  Play {},
  Loop {},
  Zoom {},
}

impl Marks {
  fn adjust_output(
    self,
    edge: Mark,
    at: u64,
    duration: u64,
    grid: Grid,
  ) -> Result<(Self, u64), String> {
    self.adjusted(edge, at, 0..duration, |ms| Some(grid.frame(ms, duration)))
  }

  // Changes to a sequence keep time selections at the same record times.
  // Never turn an interval lost to a ripple into a whole-program selection.
  pub(super) fn on_timeline(self, duration: u64) -> Self {
    if self.range(0..duration).is_none() {
      return Self::default();
    }
    Self {
      start: self.start,
      end: self.end.map(|end| end.min(duration)),
    }
  }
}

// Match Go to In / Out exactly. A range can start between grid ticks
// and its exclusive end can fall on the next shot.
fn opposite_picture(grid: Grid, range: &Range<u64>, at: u64) -> Option<u64> {
  let first = range.start;
  let last = grid.preview(range.clone()).last();
  if first == last {
    None
  } else if at == first {
    Some(last)
  } else if at == last {
    Some(first)
  } else {
    None
  }
}

impl SourceTape {
  pub(in crate::review) fn frame_grid(&self) -> Grid {
    self
      .output_comparison
      .as_ref()
      .map(|output| output.grid())
      .unwrap_or_default()
  }

  pub(in crate::review) fn marked_range(&self) -> Option<Range<u64>> {
    self.timeline_marks.range(0..self.duration())
  }

  pub(in crate::review) fn mark_output(&mut self, span: Range<u64>) {
    debug_assert!(self.historical.is_some() && !span.is_empty() && span.end <= self.duration());
    self.timeline_marks = Marks {
      start: Some(span.start),
      end: Some(span.end),
    };
  }

  pub(in crate::review) fn mark_edges(&self) -> (Option<u64>, Option<u64>) {
    (self.timeline_marks.start, self.timeline_marks.end)
  }

  fn mark_shot(&self, at: u64) -> Result<Marks, String> {
    let row = self
      .map
      .placement_at(at)
      .ok_or("Select a shot on the timeline.")?;
    let span = self.timing().placement_range(row);
    Ok(Marks {
      start: Some(span.start),
      end: Some(span.end),
    })
  }
}

impl Review {
  fn timeline_jump_range(&self) -> Option<Range<u64>> {
    self
      .implied_range(source_viewer::Pane::Timeline, true)
      .or_else(|| self.tape.marked_range())
  }

  pub(in crate::review) fn opposite_mark(&self, at: u64) -> Option<u64> {
    opposite_picture(self.tape.frame_grid(), &self.timeline_jump_range()?, at)
  }

  pub(in crate::review::tape) fn zoom_to_marks(
    &mut self,
    range: Range<u64>,
    cx: &mut Context<Self>,
  ) {
    let mut view = self.projected_viewport();
    view.focus(range.start, range.end);
    self.set_tape_window(view, cx);
  }

  pub(in crate::review) fn has_playable_marks(&self) -> bool {
    if self.preview.is_some() {
      self.tape.marked_range().is_some()
    } else {
      self.selection().is_some()
    }
  }

  pub(in crate::review) fn timeline_marks_state(&self, parked: Option<&str>) -> Value {
    if parked.is_none() && self.preview.is_none() {
      return Value::Null;
    }
    let tape = self.edit_view(parked).tape;
    let Some(range) = tape.marked_range() else {
      return Value::Null;
    };
    let frames = tape.frame_grid().preview(range.clone());
    let playback = match (parked, self.marked_playback()) {
      (None, Some(Audition::Loop)) => Some("loop"),
      (None, Some(Audition::Once)) => Some("once"),
      _ => None,
    };
    json!({
      "sequence_id":tape.sequence_id, "in_ms":tape.timeline_marks.start,
      "out_ms":tape.timeline_marks.end, "range":range,
      "duration_ms":range.end-range.start, "frames":frames.count(),
      "last_frame_ms":frames.last(), "playback":playback,
    })
  }

  pub(in crate::review) fn apply_timeline_marks(
    &mut self,
    parked: Option<&str>,
    action: TimelineMarks,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    use TimelineMarks::*;
    if parked.is_none() && self.preview.is_none() {
      return Err("Open a sequence or specify target_sequence.".into());
    }
    if matches!(action, State {}) {
      return Ok(());
    }
    if parked.is_none() {
      self.require_sequence_seek()?;
    }
    let target = self.edit_view(parked);
    let duration = target.tape.duration();
    if duration == 0 {
      return Err("Choose a nonempty timeline.".into());
    }
    let mut next = target.tape.timeline_marks;
    match action {
      State {} => unreachable!(),
      In {} | Out {} => {
        let edge = if matches!(action, In {}) {
          Mark::In
        } else {
          Mark::Out
        };
        next.set(
          edge,
          target.tape.frame_grid().frame(target.position, duration),
        );
      }
      ClearIn {} => next.start = None,
      ClearOut {} => next.end = None,
      Clear {} => next = Marks::default(),
      Set { start_ms, end_ms } => {
        if start_ms >= end_ms || end_ms > duration {
          return Err("Choose a nonempty range within the timeline.".into());
        }
        next = Marks {
          start: Some(start_ms),
          end: Some(end_ms),
        };
      }
      Adjust { edge, tape_ms } => {
        let (adjusted, at) =
          next.adjust_output(edge, tape_ms, duration, target.tape.frame_grid())?;
        next = adjusted;
        if parked.is_none() {
          self.clear_skim(cx);
          self.seek_tape(at, 0., cx);
        }
      }
      Shot {} => next = target.tape.mark_shot(target.position)?,
      GoIn {} | GoOut {} | Play {} | Loop {} | Zoom {} => {
        if parked.is_some() {
          return Err("Open the target tab to seek, play or zoom.".into());
        }
        let range = if matches!(action, GoIn {} | GoOut {}) {
          self.timeline_jump_range()
        } else {
          self.timeline_play_range()
        }
        .ok_or("Mark a timeline range first.")?;
        match action {
          GoIn {} | GoOut {} => {
            let at = if matches!(action, GoIn {}) {
              range.start
            } else {
              target.tape.frame_grid().preview(range).last()
            };
            self.clear_skim(cx);
            self.seek_tape(at, 0., cx);
          }
          Zoom {} => self.zoom_to_marks(range, cx),
          Play {} | Loop {} => {
            let mode = if matches!(action, Loop {}) {
              Audition::Loop
            } else {
              Audition::Once
            };
            if mode == Audition::Loop && self.marked_playback() == Some(mode) {
              return Ok(());
            }
            if !self.snapshot.ready || self.snapshot.seeking || self.snapshot.error.is_some() {
              return Err("Wait for a playable frame.".into());
            }
            self.clear_skim(cx);
            self.tape.cancel();
            self.audition_monitor(range, mode, studio::MonitorTarget::Marks, cx);
            if self.marked_playback().is_none() {
              return Err(
                self
                  .snapshot
                  .error
                  .clone()
                  .unwrap_or_else(|| "Cannot preview this range.".into()),
              );
            }
          }
          _ => unreachable!(),
        }
        return Ok(());
      }
    }
    if next != self.edit_view(parked).tape.timeline_marks {
      if parked.is_none() && self.marked_playback().is_some() {
        self.pause_monitor(cx);
      }
      self.edit_tape_mut(parked).1.timeline_marks = next;
      cx.notify();
    }
    Ok(())
  }

  pub(in crate::review) fn timeline_mark_action(
    &mut self,
    action: TimelineMarks,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.require_sequence_seek().is_err() {
      return;
    }
    self.focus_player(window, cx);
    if matches!(action, TimelineMarks::Loop {}) && self.marked_playback() == Some(Audition::Loop) {
      self.pause_monitor(cx);
    } else if let Err(message) = self.apply_timeline_marks(None, action, cx) {
      self.status = Some(message);
      cx.notify();
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn out_includes_the_displayed_frame_even_at_an_exclusive_end() {
    let grid = Grid::default();
    assert_eq!(grid.frame(65, 101), 33..66);
    assert_eq!(grid.frame(66, 101), 66..100);
    assert_eq!(grid.frame(101, 101), 100..101);
    assert_eq!(grid.preview(33..66).count(), 1);
    assert_eq!(grid.preview(66..100).count(), 1);
    // The seek at 32 ms, then the frame starts at 33, 66 and 100 ms.
    assert_eq!(grid.preview(32..101).count(), 4);
    assert_eq!(grid.preview(32..100).count(), 3);
    assert_eq!(grid.preview(44..66).last(), 44);
    assert_eq!(grid.preview(0..101).last(), 100);
  }

  #[test]
  fn paired_preloads_only_link_the_two_distinct_included_pictures() {
    assert_eq!(
      opposite_picture(Grid::default(), &(197..900), 197),
      Some(866)
    );
    assert_eq!(
      opposite_picture(Grid::default(), &(197..900), 866),
      Some(197)
    );
    assert_eq!(opposite_picture(Grid::default(), &(197..900), 200), None);
    assert_eq!(opposite_picture(Grid::default(), &(197..900), 900), None);
    assert_eq!(opposite_picture(Grid::default(), &(311..333), 311), None);
    assert_eq!(
      opposite_picture(Grid::default(), &(311..334), 311),
      Some(333)
    );
  }

  #[test]
  fn shortening_the_timeline_cannot_reveal_unmarked_footage() {
    let marks = Marks {
      start: Some(660),
      end: Some(1380),
    };
    assert_eq!(marks.on_timeline(960).range(0..960), Some(660..960));
    assert_eq!(marks.on_timeline(660), Marks::default());
    let only_in = Marks {
      start: Some(400),
      end: None,
    };
    assert_eq!(only_in.on_timeline(800).range(0..920), Some(400..920));
  }
}
