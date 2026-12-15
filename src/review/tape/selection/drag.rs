use super::*;

// A handle moves relative to its starting edge, even in a pinned viewport.
// Recompute from the original marks so dragging back restores off-grid times.
#[derive(Clone, Copy)]
pub(in crate::review::tape) struct Handle {
  edge: Mark,
  original: Marks,
  playhead: u64,
  x: Pixels,
}

impl Handle {
  fn moved(self, dx: f32, width: f32, view: Viewport) -> (Marks, u64) {
    let duration = view.duration();
    let range = self.original.range(0..duration).expect("visible range");
    let (boundary, at) = match self.edge {
      Mark::In => (range.start, range.start),
      Mark::Out => (range.end, last_picture(&range)),
    };
    let delta = (f64::from(dx / width.max(1.)) * view.span() as f64).round() as i64;
    let moved = boundary.saturating_add_signed(delta).min(duration);
    if dx.abs() < 1. || moved == boundary {
      return (self.original, at);
    }
    let inside = match self.edge {
      Mark::In => moved.min(duration - 1),
      Mark::Out => moved.saturating_sub(1),
    };
    self
      .original
      .adjust_output(self.edge, inside, duration)
      .unwrap_or((self.original, at))
  }
}

impl Review {
  pub(super) fn begin_timeline_mark(
    &mut self,
    edge: Mark,
    bounds: Bounds<Pixels>,
    pointer: gpui::Point<Pixels>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.require_sequence_seek().is_err() || self.tape.marked_range().is_none() {
      return;
    }
    let handle = Handle {
      edge,
      original: self.tape.timeline_marks,
      playhead: self.tape_position(),
      x: pointer.x,
    };
    self.begin_tape_drag(
      bounds,
      pointer,
      self.tape.viewport,
      DragTarget::Mark(handle),
      window,
      cx,
    );
  }

  pub(in crate::review) fn timeline_drag_edge(&self) -> Option<Mark> {
    match self.tape.drag.as_ref()?.target {
      DragTarget::Mark(handle) => Some(handle.edge),
      _ => None,
    }
  }

  pub(in crate::review) fn move_timeline_mark(&mut self, x: Pixels, cx: &mut Context<Self>) {
    let Some(drag) = &mut self.tape.drag else {
      return;
    };
    let DragTarget::Mark(handle) = drag.target else {
      return;
    };
    let (marks, at) = handle.moved(
      f32::from(x - handle.x),
      f32::from(drag.bounds.size.width),
      drag.origin,
    );
    if drag.last_seek.is_some() && self.tape.timeline_marks == marks && at == drag.time_ms {
      return;
    }
    self.tape.timeline_marks = marks;
    drag.time_ms = at;
    if drag
      .last_seek
      .is_none_or(|last| last.elapsed() >= Duration::from_millis(60))
    {
      drag.last_seek = Some(std::time::Instant::now());
      let saved = self.tape.drag.take();
      self.seek_tape(at, 0., cx);
      self.tape.drag = saved;
    }
    cx.notify();
  }

  pub(in crate::review) fn end_timeline_mark(&mut self, cancel: bool, cx: &mut Context<Self>) {
    let Some(drag) = self
      .tape
      .drag
      .take_if(|d| matches!(d.target, DragTarget::Mark(_)))
    else {
      return;
    };
    let DragTarget::Mark(handle) = drag.target else {
      unreachable!()
    };
    let at = if cancel {
      self.tape.timeline_marks = handle.original;
      handle.playhead
    } else {
      drag.time_ms
    };
    self.seek_tape(at, 0., cx);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn handles_keep_the_other_edge_and_respect_the_original_scale() {
    let handle = Handle {
      edge: Mark::In,
      original: Marks {
        start: Some(210),
        end: Some(600),
      },
      playhead: 0,
      x: px(20.),
    };
    let mut view = Viewport::fit(3000);
    assert_eq!(handle.moved(0., 300., view), (handle.original, 210));
    assert_eq!(handle.moved(10., 300., view).1, 300);
    assert_eq!(
      handle.moved(200., 300., view).0.range(0..3000),
      Some(566..600)
    );
    view.zoom(3., 0.);
    view.set_pin(Some(50));
    assert_eq!(handle.moved(10., 300., view).1, 233);
    let out = Handle {
      edge: Mark::Out,
      ..handle
    };
    assert_eq!(
      out.moved(-160., 300., view).0.range(0..3000),
      Some(210..233)
    );
  }
}
