use super::*;
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent};
use std::cell::Cell;

impl Review {
  fn scrub_viewer(
    &mut self,
    side: Pane,
    span: timeline::Span,
    bounds: Bounds<Pixels>,
    x: Pixels,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Some(time) = span.scrub_time(bounds, x) else {
      return;
    };
    match side {
      Pane::Source => self.source_viewer_click(Request::seek(time), window, cx),
      Pane::Timeline => {
        self.select_timeline(cx);
        self.clear_skim(cx);
        self.seek_tape(time, 0., cx);
        self.focus_player(window, cx);
      }
    }
  }

  pub(super) fn monitor_ruler(
    &self,
    side: Pane,
    width: Pixels,
    hits: &[matching::Hit],
    cx: &Context<Self>,
  ) -> Div {
    let marks = side == Pane::Source && transport::TransportBar::marks_on_ruler(width);
    let edge = transport::TransportBar::side_width(width);
    let span = if marks { width - edge * 2. } else { width };
    div()
      .h(px(20.))
      .flex_none()
      .flex()
      .items_center()
      .bg(rgb(PANEL))
      .when(marks, |ruler| {
        ruler.child(self.source_mark_button(false, cx).w(edge).h(px(20.)))
      })
      .child(self.scrub_ruler(side, span, hits, cx).flex_1())
      .when(marks, |ruler| {
        ruler.child(self.source_mark_button(true, cx).w(edge).h(px(20.)))
      })
  }

  fn scrub_ruler(
    &self,
    side: Pane,
    width: Pixels,
    hits: &[matching::Hit],
    cx: &Context<Self>,
  ) -> Div {
    let s = self.source_viewer.as_ref().expect("visible source viewer");
    let frame = &s.snapshot;
    let (id, name, span, position, range, color) = match side {
      Pane::Source => (
        "source-ruler",
        "Scrub source",
        timeline::Span {
          start: frame.start_ms,
          end: frame.end_ms,
        },
        frame.source_ms,
        self.source_play_range(),
        SOURCE,
      ),
      Pane::Timeline => (
        "record-ruler",
        "Scrub timeline",
        timeline::Span {
          start: 0,
          end: self.tape_duration(),
        },
        self.tape_position(),
        self.timeline_play_range(),
        ACCENT,
      ),
    };
    const INSET: f32 = 8.;
    let base = div().flex_none().h(px(15.)).bg(rgb(PANEL)).px(px(INSET));
    if span.start >= span.end {
      return base;
    }
    let measured = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let down = measured.clone();
    let drag = measured.clone();
    let release =
      move |v: &mut Review, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Review>| {
        if let Some(s) = &mut v.source_viewer
          && s.drag == Some(side)
        {
          s.drag = None;
          cx.notify();
        }
      };
    let tip = if let Some(r) = &range {
      format!(
        "{name}    In {}    Out {}    Duration {}",
        format_time(r.start),
        format_time(r.end),
        format_time(r.end - r.start)
      )
    } else {
      format!(
        "{name}    {} – {}",
        format_time(span.start),
        format_time(span.end)
      )
    };
    let usage = self.match_indicators(side, span, width, hits);
    let tip = if usage.is_some() {
      let label = match side {
        Pane::Source => "Blue bars show parts used in the open timeline",
        Pane::Timeline => "Teal ticks mark the paused source frame in this edit",
      };
      format!("{tip}\n{label}")
    } else {
      tip
    };
    let ruler = div()
      .id(id)
      .role(gpui::Role::Slider)
      .aria_label(name)
      .tooltip(hint(tip))
      .relative()
      .size_full()
      .cursor_pointer()
      .child(
        canvas(move |b, _, _| measured.set(Some(b)), |_, (), _, _| {})
          .absolute()
          .inset_0()
          .size_full(),
      )
      .child(
        div()
          .absolute()
          .top(px(6.))
          .w_full()
          .h(px(3.))
          .bg(rgb(BORDER)),
      )
      .children(usage)
      .when_some(range, |d, r| {
        d.child(
          div()
            .absolute()
            .top(px(4.))
            .h(px(7.))
            .bg(rgb(0x415b72))
            .border_l_1()
            .border_r_1()
            .border_color(rgb(color))
            .left(relative(span.fraction(r.start)))
            .right(relative(1. - span.fraction(r.end))),
        )
      })
      .child(
        div()
          .absolute()
          .left(relative(span.fraction(position)))
          .ml(px(-1.))
          .w(px(2.))
          .top(px(2.))
          .bottom(px(1.))
          .bg(rgb(if side == Pane::Source {
            color
          } else {
            PLAYHEAD
          })),
      )
      .when_some(self.visible_mark(side), |d, mark| {
        let id = match side {
          Pane::Source => "preview-source",
          Pane::Timeline => "preview-timeline",
        };
        let track = (f32::from(width) - 2. * INSET).max(12.);
        let at = (span.fraction(mark.at()) * track - 6.).clamp(0., track - 12.);
        d.child(
          self
            .preview_grip(
              mark,
              id,
              viewport::Viewport::fit(span.end - span.start),
              track,
              cx,
            )
            .left(px(at)),
        )
      })
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
          if v.require_sequence_seek().is_ok()
            && let Some(b) = down.get()
            && let Some(s) = &mut v.source_viewer
          {
            s.drag = Some(side);
            v.scrub_viewer(side, span, b, e.position.x, w, cx);
            cx.stop_propagation();
          }
        }),
      )
      .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, w, cx| {
        if v
          .source_viewer
          .as_ref()
          .is_some_and(|s| s.drag == Some(side))
          && e.pressed_button == Some(MouseButton::Left)
          && let Some(b) = drag.get()
        {
          v.scrub_viewer(side, span, b, e.position.x, w, cx);
        }
      }))
      .on_mouse_up(MouseButton::Left, cx.listener(release))
      .on_mouse_up_out(MouseButton::Left, cx.listener(release));
    #[cfg(feature = "visual-tests")]
    let ruler = ruler.child(self.measure_monitor(id));
    base.child(ruler)
  }
}
