//! A three-point edit supplies two fixed anchors and one duration. The
//! remaining edge is derived, never stored on either player until adopted.
mod controls;
pub(in crate::review) use controls::PreviewDrag;

use super::*;
use marks::{Mark, Marks};

#[derive(Clone, Copy, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::review) enum PreviewAction {
  State {},
  Go {},
  Adopt {},
  Fit {},
  Adjust { duration_ms: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::review) struct PreviewMark {
  viewer: Pane,
  pub(in crate::review) edge: Mark,
  anchor: u64,
  opposite_anchor: u64,
  required: u64,
  available: u64,
  limit: u64,
}

impl PreviewMark {
  fn between(source: Marks, bounds: Range<u64>, tape: Marks, duration: u64) -> Option<Self> {
    let timeline = 0..duration;
    let full = |m: Marks| m.start.is_some() && m.end.is_some();
    let (viewer, single, here, pair, there) = match (full(source), full(tape)) {
      (true, false) => (Pane::Timeline, tape, timeline, source, bounds),
      (false, true) => (Pane::Source, source, bounds, tape, timeline),
      _ => return None,
    };
    let paired = pair.start?..pair.end?;
    if paired.is_empty() || paired.start < there.start || paired.end > there.end {
      return None;
    }
    let (edge, anchor, opposite_anchor, available, other) = match (single.start, single.end) {
      (Some(at), None) if here.contains(&at) => (
        Mark::Out,
        at,
        paired.start,
        here.end - at,
        there.end - paired.start,
      ),
      (None, Some(at)) if at > here.start && at <= here.end => (
        Mark::In,
        at,
        paired.end,
        at - here.start,
        paired.end - there.start,
      ),
      _ => return None,
    };
    Some(Self {
      viewer,
      edge,
      anchor,
      opposite_anchor,
      required: paired.end - paired.start,
      available,
      limit: available.min(other),
    })
  }

  fn duration(self) -> u64 {
    self.required.min(self.available)
  }

  fn shortfall(self) -> u64 {
    self.required - self.duration()
  }

  fn range(self, viewer: Pane) -> Range<u64> {
    let (at, length) = if viewer == self.viewer {
      (self.anchor, self.duration())
    } else {
      (self.opposite_anchor, self.required)
    };
    match self.edge {
      Mark::In => at - length..at,
      Mark::Out => at..at + length,
    }
  }

  pub(in crate::review) fn at(self) -> u64 {
    let range = self.range(self.viewer);
    match self.edge {
      Mark::In => range.start,
      Mark::Out => range.end,
    }
  }

  fn adjusted(self, duration: u64) -> Result<Self, String> {
    if duration == 0 || duration > self.limit {
      return Err(format!(
        "Choose a duration from 1 to {} ms that fits both viewers.",
        self.limit
      ));
    }
    Ok(Self {
      required: duration,
      ..self
    })
  }
}

impl Review {
  fn three_points(&self) -> Option<PreviewMark> {
    if !self.source_viewer_visible() || self.source_viewer_skim().is_some() {
      return None;
    }
    let s = self.source_viewer.as_ref()?;
    if !s.snapshot.ready || s.snapshot.error.is_some() {
      return None;
    }
    let (start, end) = self.tape.mark_edges();
    PreviewMark::between(
      s.marks,
      s.snapshot.start_ms..s.snapshot.end_ms,
      Marks { start, end },
      self.tape_duration(),
    )
  }

  fn preview_mark(&self) -> Option<PreviewMark> {
    let mark = self.three_points()?;
    Some(
      self
        .preview_drag
        .as_ref()
        .filter(|drag| drag.original == mark)
        .map_or(mark, |drag| drag.preview),
    )
  }

  pub(in crate::review) fn visible_mark(&self, viewer: Pane) -> Option<PreviewMark> {
    if self.studio.hide_preview_marks {
      return None;
    }
    self.preview_mark().filter(|m| m.viewer == viewer)
  }

  pub(in crate::review) fn implied_range(&self, viewer: Pane, jump: bool) -> Option<Range<u64>> {
    // Shift-I and Shift-O can still find the implied point with the overlay hidden.
    if !jump && self.studio.hide_preview_marks {
      return None;
    }
    let mark = self.preview_mark()?;
    (mark.viewer == viewer || self.preview_drag.is_some()).then(|| mark.range(viewer))
  }

  pub(super) fn source_play_range(&self) -> Option<Range<u64>> {
    self
      .implied_range(Pane::Source, false)
      .or_else(|| self.source_viewer.as_ref()?.range())
  }

  pub(in crate::review) fn timeline_play_range(&self) -> Option<Range<u64>> {
    self
      .implied_range(Pane::Timeline, false)
      .or_else(|| self.tape.marked_range())
  }

  // Changing the other viewer can invalidate an already running loop.
  // Preserve the pass through a tentative drag, including Escape.
  pub(in crate::review) fn check_marked_playback(&mut self, cx: &mut Context<Self>) {
    if self.preview.is_none()
      || self.preview_drag.is_some()
      || self.tape.dragging()
      || self.source_viewer_edge().is_some()
    {
      return;
    }
    if let Some(pass) = self.marked_playback_range()
      && self.source_viewer_skim().is_none()
      && self.timeline_play_range().as_ref() != Some(pass)
    {
      self.pause_monitor(cx);
    }
    if self
      .source_viewer
      .as_ref()
      .and_then(|s| s.player.marked_preview())
      .is_some_and(|pass| self.source_play_range().as_ref() != Some(pass))
      && let Some(s) = &mut self.source_viewer
    {
      s.player.cancel_preview();
      self.poll_source_viewer(cx);
    }
  }

  pub(in crate::review) fn preview_marks_state(&self) -> Value {
    let Some(mark) = self.preview_mark() else {
      return Value::Null;
    };
    let range = mark.range(mark.viewer);
    json!({
      "viewer":mark.viewer, "edge":mark.edge, "at_ms":mark.at(),
      "start_ms":range.start, "end_ms":range.end, "duration_ms":mark.duration(),
      "required_ms":mark.required, "shortfall_ms":mark.shortfall(),
      "max_duration_ms":mark.limit, "visible":!self.studio.hide_preview_marks,
      "dragging":self.preview_drag.is_some(),
    })
  }

  pub(in crate::review) fn apply_preview_mark(
    &mut self,
    action: PreviewAction,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    use PreviewAction::*;
    if matches!(action, State {}) {
      return Ok(());
    }
    self.require_sequence_seek()?;
    let mark = self
      .three_points()
      .ok_or("Mark both ends in one viewer and just one in the other.")?;
    let source = mark.viewer == Pane::Source;
    let (viewer, range) = match action {
      State {} => unreachable!(),
      Go {} => {
        let start = mark.edge == Mark::In;
        return if source {
          let request = if start {
            Request::GoIn {}
          } else {
            Request::GoOut {}
          };
          self.source_viewer_action(request, window, cx)
        } else {
          use tape::TimelineMarks;
          let request = if start {
            TimelineMarks::GoIn {}
          } else {
            TimelineMarks::GoOut {}
          };
          self.apply_timeline_marks(None, request, cx)
        };
      }
      Adopt {} => {
        if mark.shortfall() > 0 {
          return Err("The range is too short. Fit the other viewer first.".into());
        }
        (mark.viewer, mark.range(mark.viewer))
      }
      Fit {} | Adjust { .. } => {
        let other = if source { Pane::Timeline } else { Pane::Source };
        let length = match action {
          Adjust { duration_ms } => duration_ms,
          _ if mark.shortfall() > 0 => mark.duration(),
          _ => return Err("Both ranges already fit.".into()),
        };
        (other, mark.adjusted(length)?.range(other))
      }
    };
    self.set_viewer_range(viewer, range, cx)
  }

  pub(super) fn set_viewer_range(
    &mut self,
    viewer: Pane,
    range: Range<u64>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if viewer == Pane::Timeline {
      self.apply_timeline_marks(
        None,
        tape::TimelineMarks::Set {
          start_ms: range.start,
          end_ms: range.end,
        },
        cx,
      )?;
    } else {
      let s = self
        .source_viewer
        .as_mut()
        .expect("derived from loaded source");
      s.player.cancel_preview();
      s.marks = Marks {
        start: Some(range.start),
        end: Some(range.end),
      };
      self.poll_source_viewer(cx);
    }
    if let Some(s) = &mut self.source_viewer {
      s.copied.clear();
    }
    cx.notify();
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn pair(start: u64, end: u64) -> Marks {
    Marks {
      start: Some(start),
      end: Some(end),
    }
  }

  #[test]
  fn only_three_valid_points_can_supply_a_duration() {
    let empty = Marks::default();
    let single = Marks {
      start: Some(1123),
      end: None,
    };
    let explicit = pair(1123, 1227);
    for (source, tape) in [
      (empty, pair(17, 50)),
      (explicit, empty),
      (single, empty),
      (explicit, pair(17, 50)),
      (single, pair(73, 73)),
      (single, pair(17, 81)),
      (
        pair(998, 1003),
        Marks {
          start: None,
          end: Some(25),
        },
      ),
    ] {
      assert_eq!(PreviewMark::between(source, 1000..1500, tape, 80), None);
    }
  }

  #[test]
  fn a_short_handle_at_either_boundary_keeps_the_requested_duration() {
    let last = u64::MAX;
    for (single, at, edge) in [
      (
        Marks {
          start: Some(last - 1),
          end: None,
        },
        last,
        Mark::Out,
      ),
      (
        Marks {
          start: None,
          end: Some(last - 99),
        },
        last - 100,
        Mark::In,
      ),
    ] {
      let mark = PreviewMark::between(single, last - 100..last, pair(0, last), last).unwrap();
      assert_eq!((mark.at(), mark.edge), (at, edge));
      assert_eq!(mark.range(Pane::Timeline), 0..last);
      assert_eq!((mark.duration(), mark.shortfall()), (1, last - 1));
      assert!(mark.adjusted(2).is_err());
      let fit = mark.adjusted(1).unwrap();
      assert_eq!(fit.range(Pane::Source), mark.range(Pane::Source));
      assert_eq!(fit.shortfall(), 0);
    }
  }
}
