//! Trim an existing source selection without moving its opposite edge.
use super::*;
use gpui::{MouseMoveEvent, MouseUpEvent};

#[derive(Clone, Copy)]
pub(in crate::review) struct Drag {
  pub edge: Mark,
  pub original: Marks,
  pub position: u64,
  pub point: Option<usize>,
  pub edge_ms: u64,
  pub boundary: u64,
  pub origin: Pixels,
  pub width: f32,
}

impl Drag {
  // The user grabs the handle outside the selection. Keep that offset
  // constant instead of jumping to the pixel under the pointer.
  pub fn probe(self, span: timeline::Span, x: Pixels) -> Option<u64> {
    let delta = f32::from(x - self.origin);
    if delta.abs() < 1. {
      return None;
    }
    let dt = (f64::from(delta) / f64::from(self.width) * (span.end - span.start) as f64).round();
    let boundary = self
      .boundary
      .saturating_add_signed(dt as i64)
      .clamp(span.start, span.end);
    if boundary == self.boundary {
      return None;
    }
    // Out denotes the first excluded instant. Probe on the inside.
    Some(match self.edge {
      Mark::In => boundary.min(span.end - 1),
      Mark::Out => boundary.saturating_sub(1).max(span.start),
    })
  }
}

impl Marks {
  pub(in crate::review) fn adjusted(
    mut self,
    edge: Mark,
    at: u64,
    bounds: Range<u64>,
    sample: impl FnOnce(u64) -> Option<Range<u64>>,
  ) -> Result<(Self, u64), String> {
    if !bounds.contains(&at) {
      return Err("Choose a frame within the playable interval.".into());
    }
    let selected = self.range(bounds).ok_or("Mark a range first.")?;
    let probe = match edge {
      Mark::In => at.min(selected.end - 1),
      Mark::Out => at.max(selected.start),
    };
    let frame = sample(probe)
      .filter(|frame| frame.contains(&probe))
      .ok_or("No video sample at this position.")?;
    let preview = match edge {
      Mark::In => {
        self.start = Some(frame.start);
        frame.start
      }
      Mark::Out => {
        self.end = Some(frame.end);
        frame.start.max(selected.start)
      }
    };
    Ok((self, preview))
  }
}

impl Review {
  pub(super) fn monitor_sample(&self, at: u64) -> Range<u64> {
    let s = &self.snapshot;
    let ms = at.min(s.end_ms - 1);
    let end = studio::frame_edge(ms, false).min(s.end_ms);
    let start = studio::frame_edge(ms.saturating_add(1), true).max(s.start_ms);
    start..end
  }

  fn adjusted_marks(&self, marks: Marks, edge: Mark, at: u64) -> Result<(Marks, u64), String> {
    marks.adjusted(
      edge,
      at,
      self.snapshot.start_ms..self.snapshot.end_ms,
      |t| {
        if self.monitor_position().is_some() {
          Some(self.monitor_sample(t))
        } else {
          self.player.as_ref().ok()?.frame_at_ms(t)
        }
      },
    )
  }

  pub(in crate::review) fn adjust_mark(
    &mut self,
    edge: Mark,
    source_ms: u64,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let (marks, preview) = self.adjusted_marks(self.source_marks(), edge, source_ms)?;
    self.seek_mark(preview, window, cx)?;
    self.set_source_marks(marks, cx);
    cx.notify();
    Ok(())
  }

  pub(in crate::review) fn dragged_mark(&self) -> Option<Mark> {
    self
      .timeline_drag_edge()
      .or_else(|| self.source_viewer_edge())
      .or_else(|| self.scrub.as_ref()?.mark.map(|drag| drag.edge))
  }

  pub(in crate::review) fn begin_mark_drag(
    &mut self,
    edge: Mark,
    span: timeline::Span,
    width: f32,
    origin: Pixels,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.scrub.is_some()
      || !self.snapshot.ready
      || self.preview.is_some()
      || self.loading
      || width <= 0.
    {
      return;
    }
    let Some(range) = self.selection() else {
      return;
    };
    let Ok(source_ms) = self.mark_time(edge) else {
      return;
    };
    let drag = Drag {
      edge,
      original: self.source_marks(),
      position: self.snapshot.source_ms,
      point: self.point_index,
      edge_ms: source_ms,
      boundary: match edge {
        Mark::In => range.start,
        Mark::Out => range.end,
      },
      origin,
      width,
    };
    self.begin_scrub(
      Scrub {
        span,
        source_ms,
        resume_rate: 0.,
        mark: Some(drag),
      },
      window,
      cx,
    );
  }

  fn move_mark(&mut self, x: Pixels, free: bool, finish: bool, cx: &mut Context<Self>) {
    if self.source_viewer_edge().is_some() {
      self.move_source_edge(x, cx);
      return;
    }
    if self.timeline_drag_edge().is_some() {
      self.move_timeline_mark(x, free, finish, cx);
      return;
    }
    let Some(scrub) = &self.scrub else { return };
    let Some(drag) = scrub.mark else { return };
    let (marks, at) = match drag.probe(scrub.span, x) {
      Some(probe) => {
        let Ok(next) = self.adjusted_marks(drag.original, drag.edge, probe) else {
          return;
        };
        next
      }
      None => (drag.original, drag.edge_ms),
    };
    if self.source_marks() != marks {
      self.set_source_marks(marks, cx);
      cx.notify();
    }
    self.scrub_to(at, cx);
  }

  fn release_mark(&mut self, cancel: bool, cx: &mut Context<Self>) {
    if self.source_viewer_edge().is_some() {
      self.finish_source_edge(cancel, cx);
      return;
    }
    if self.timeline_drag_edge().is_some() {
      self.end_timeline_mark(cancel, cx);
      return;
    }
    let Some(drag) = self.scrub.as_ref().and_then(|s| s.mark) else {
      return;
    };
    if cancel {
      self.set_source_marks(drag.original, cx);
      self.scrub_to(drag.position, cx);
      self.point_index = drag.point;
    }
    self.scrub = None;
    self.refresh_player(cx);
    cx.notify();
  }

  pub(in crate::review) fn cancel_mark_drag(&mut self, cx: &mut Context<Self>) {
    self.release_mark(true, cx);
  }

  pub(in crate::review) fn finish_mark_drag(
    &mut self,
    event: &MouseUpEvent,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if event.button != MouseButton::Left || self.dragged_mark().is_none() {
      return;
    }
    self.move_mark(event.position.x, event.modifiers.alt, true, cx);
    self.release_mark(false, cx);
    cx.stop_propagation();
  }

  pub(in crate::review) fn mark_drag_layer(&self, cx: &Context<Self>) -> Stateful<Div> {
    div()
      .id("adjusting-mark")
      .absolute()
      .inset_0()
      .occlude()
      .cursor_col_resize()
      .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
        if e.pressed_button == Some(MouseButton::Left) {
          v.move_mark(e.position.x, e.modifiers.alt, false, cx);
        } else {
          v.release_mark(false, cx);
        }
        cx.stop_propagation();
      }))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn grabbing_next_to_an_edge_uses_the_zoomed_scale_and_the_inside_of_out() {
    let span = timeline::Span {
      start: 25_300,
      end: 26_300,
    };
    let mut drag = Drag {
      edge: Mark::Out,
      original: Marks {
        start: None,
        end: Some(26_101),
      },
      position: 25_801,
      point: None,
      edge_ms: 26_080,
      boundary: 26_101,
      origin: px(780.),
      width: 500.,
    };
    assert_eq!(drag.probe(span, px(780.5)), None);
    assert_eq!(drag.probe(span, px(760.)), Some(26_060));
    assert_eq!(drag.probe(span, px(1500.)), Some(26_299));
    drag.edge = Mark::In;
    assert_eq!(drag.probe(span, px(760.)), Some(26_061));
    assert_eq!(drag.probe(span, px(0.)), Some(25_300));
  }

  #[test]
  fn collisions_respect_partial_frames_and_missing_samples_are_rejected() {
    let marks = Marks {
      start: Some(125),
      end: Some(237),
    };
    let sample = |t| match t {
      100..170 => Some(100..170),
      170..200 => Some(170..200),
      200..250 => Some(200..250),
      _ => None,
    };
    let (left, at) = marks.adjusted(Mark::In, 350, 100..400, sample).unwrap();
    assert_eq!(left.range(100..400), Some(200..237));
    assert_eq!(at, 200);
    let (right, at) = marks.adjusted(Mark::Out, 100, 100..400, sample).unwrap();
    assert_eq!(right.range(100..400), Some(125..170));
    assert_eq!(at, 125);
    assert!(marks.adjusted(Mark::Out, 301, 100..400, sample).is_err());
    assert!(
      marks
        .adjusted(Mark::Out, 301, 100..400, |_| Some(100..120))
        .is_err()
    );
  }
}
