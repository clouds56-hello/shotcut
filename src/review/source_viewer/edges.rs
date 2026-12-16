//! Both mini rulers span their whole player, independent of V1 zoom.
//! Solid grips move real marks. Hollow grips edit a three-point preview.
use super::*;
use gpui::MouseDownEvent;
use marks::Mark;
use std::cell::Cell;

#[derive(Clone, Copy)]
pub(super) enum RulerDrag {
  Scrub(Pane),
  SourceEdge(marks::Drag),
}

impl Review {
  pub(in crate::review) fn source_viewer_edge(&self) -> Option<Mark> {
    match self.source_viewer.as_ref()?.drag? {
      RulerDrag::SourceEdge(drag) => Some(drag.edge),
      RulerDrag::Scrub(_) => None,
    }
  }

  fn begin_source_edge(&mut self, edge: Mark, origin: Pixels, width: f32, cx: &mut Context<Self>) {
    let Some(range) = self.source_play_range() else {
      return;
    };
    let Some(s) = &mut self.source_viewer else {
      return;
    };
    if s.pending() || s.snapshot.error.is_some() || s.drag.is_some() {
      return;
    }
    let (boundary, edge_ms) = match edge {
      Mark::In => (range.start, range.start),
      Mark::Out => {
        let Some(at) = s.player.last_frame_start(&range) else {
          return;
        };
        (range.end, at)
      }
    };
    s.drag = Some(RulerDrag::SourceEdge(marks::Drag {
      edge,
      original: s.marks,
      position: s.snapshot.source_ms,
      point: None,
      edge_ms,
      boundary,
      origin,
      width,
    }));
    s.player.pause();
    s.player.seek(edge_ms);
    self.poll_source_viewer(cx);
    cx.notify();
  }

  pub(in crate::review) fn move_source_edge(&mut self, x: Pixels, cx: &mut Context<Self>) {
    let Some(s) = &mut self.source_viewer else {
      return;
    };
    let Some(RulerDrag::SourceEdge(drag)) = s.drag else {
      return;
    };
    let span = timeline::Span {
      start: s.snapshot.start_ms,
      end: s.snapshot.end_ms,
    };
    let (marks, at) = match drag.probe(span, x) {
      None => (drag.original, drag.edge_ms),
      Some(t) => {
        let Ok(pair) = drag
          .original
          .adjusted(drag.edge, t, span.start..span.end, |p| {
            s.player.frame_at_ms(p)
          })
        else {
          return;
        };
        pair
      }
    };
    if marks != s.marks {
      s.marks = marks;
      s.copied.clear();
      s.player.seek(at);
      self.poll_source_viewer(cx);
      cx.notify();
    }
  }

  pub(in crate::review) fn finish_source_edge(&mut self, cancel: bool, cx: &mut Context<Self>) {
    let Some(s) = &mut self.source_viewer else {
      return;
    };
    let Some(RulerDrag::SourceEdge(drag)) = s.drag else {
      return;
    };
    s.drag = None;
    if cancel {
      s.marks = drag.original;
      s.player.seek(drag.position);
    }
    self.poll_source_viewer(cx);
    cx.notify();
  }

  pub(super) fn viewer_grips(
    &self,
    side: Pane,
    span: timeline::Span,
    range: &Range<u64>,
    width: f32,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    cx: &Context<Self>,
  ) -> Vec<Stateful<Div>> {
    let Some(s) = self.source_viewer.as_ref() else {
      return vec![];
    };
    let (marks, active, color) = match side {
      Pane::Source => (s.marks, self.source_viewer_edge(), SOURCE),
      Pane::Timeline => {
        let (start, end) = self.tape.mark_edges();
        (marks::Marks { start, end }, self.timeline_drag_edge(), GOLD)
      }
    };
    let view = viewport::Viewport::fit(span.end - span.start);
    let [left, right] = tape::grips(
      span.fraction(range.start) * width,
      span.fraction(range.end) * width,
      width,
    );
    let preview = self.visible_mark(side);
    let mut result = Vec::with_capacity(2);
    for (edge, explicit, x) in [(Mark::In, marks.start, left), (Mark::Out, marks.end, right)] {
      if let Some(mark) = preview.filter(|m| m.edge == edge) {
        let id = if side == Pane::Source {
          "preview-source"
        } else {
          "preview-timeline"
        };
        result.push(self.preview_grip(mark, id, view, width, cx).left(px(x)));
        continue;
      }
      let Some(at) = explicit else { continue };
      let (id, name) = match (side, edge) {
        (Pane::Source, Mark::In) => ("source-grip-in", "Source In"),
        (Pane::Source, Mark::Out) => ("source-grip-out", "Source Out"),
        (Pane::Timeline, Mark::In) => ("record-grip-in", "Timeline In"),
        (Pane::Timeline, Mark::Out) => ("record-grip-out", "Timeline Out"),
      };
      let tip = format!(
        "Adjust {name}    {}    Drag to move, Esc to cancel",
        format_time(at)
      );
      let bounds = bounds.clone();
      let control = div()
        .id(id)
        .role(gpui::Role::Slider)
        .aria_label(format!("Adjust {name}"))
        .aria_description(tip.clone())
        .tooltip(hint(tip))
        .absolute()
        .occlude()
        .cursor_col_resize()
        .left(px(x))
        .w(px(tape::GRIP))
        .top(px(1.))
        .bottom(px(1.))
        .rounded(px(2.))
        .bg(rgb(if active == Some(edge) { TEXT } else { color }))
        .hover(|d| d.bg(rgb(TEXT)))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(2.))
        .children((0..2).map(|_| div().w(px(1.)).h(px(7.)).bg(rgb(BASE))))
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(move |v, e: &MouseDownEvent, w, cx| {
            cx.stop_propagation();
            if let Some(rect) = bounds.get()
              && v.require_sequence_seek().is_ok()
            {
              v.select_pane(side, cx);
              v.focus_player(w, cx);
              match side {
                Pane::Source => {
                  v.begin_source_edge(edge, e.position.x, f32::from(rect.size.width).max(1.), cx)
                }
                Pane::Timeline => v.begin_timeline_mark(edge, rect, e.position, view, w, cx),
              }
            }
          }),
        );
      #[cfg(feature = "visual-tests")]
      let control = control.child(self.measure_monitor(id));
      result.push(control);
    }
    result
  }
}
