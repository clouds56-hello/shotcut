//! A video transition is a function of elapsed time. Each tangent moves
//! vertically, so dragging cannot shift the cut or reverse the effect.
use super::resize::Handle;
use super::*;
use std::{cell::Cell, rc::Rc};

fn handle_xy(curve: TransitionCurve, start: bool) -> (f32, f32) {
  let value = f32::from(curve.slope(start)) / f32::from(TransitionCurve::MAX);
  if start {
    (1. / 3., 1. - value)
  } else {
    (2. / 3., value)
  }
}

fn paint_graph(bounds: Bounds<Pixels>, curve: TransitionCurve, w: &mut Window) {
  let p = |x: f32, y: f32| {
    point(
      bounds.left() + bounds.size.width * x,
      bounds.top() + bounds.size.height * y,
    )
  };
  let mut strokes = |segments: &[(f32, f32, f32, f32)], color, width| {
    let mut line = PathBuilder::stroke(px(width));
    for &(x1, y1, x2, y2) in segments {
      line.move_to(p(x1, y1));
      line.line_to(p(x2, y2));
    }
    if let Ok(path) = line.build() {
      w.paint_path(path, rgb(color));
    }
  };
  for fraction in [0., 0.25, 0.5, 0.75, 1.] {
    strokes(
      &[(fraction, 0., fraction, 1.), (0., fraction, 1., fraction)],
      0x2c3036,
      1.,
    );
  }
  if !curve.is_linear() {
    strokes(&[(0., 1., 1., 0.)], 0x424850, 1.);
  }
  let (x1, y1) = handle_xy(curve, true);
  let (x2, y2) = handle_xy(curve, false);
  strokes(&[(0., 1., x1, y1), (x2, y2, 1., 0.)], 0x99a4ab, 1.);
  let mut path = PathBuilder::stroke(px(2.));
  path.move_to(p(0., 1.));
  for i in 1..=64 {
    let t = f64::from(i) / 64.;
    path.line_to(p(t as f32, 1. - curve.at(t) as f32));
  }
  if let Ok(path) = path.build() {
    w.paint_path(path, rgb(ACCENT));
  }
}

impl Review {
  pub(in crate::review) fn show_transition_curve(&self, edit: EditPoint) -> bool {
    self.studio.transition_curve
      && self.studio.section == studio::Section::Transition
      && self.transition_trim.is_none()
      && edit.transition.kind != TransitionKind::Cut
  }

  pub(super) fn curve_toggle(&self, point: EditPoint, cx: &Context<Self>) -> Stateful<Div> {
    let open = self.show_transition_curve(point);
    let cut = point.transition.kind == TransitionKind::Cut;
    let tip = if cut {
      "Add a transition to edit its curve".into()
    } else if open {
      "Show transition timing".into()
    } else {
      format!(
        "Edit transition curve    {}",
        point.transition.curve.description()
      )
    };
    let id = "transition-curve";
    let button = icon_button(id, Icon::Curves, open, tip)
      .relative()
      .h(px(23.))
      .w(px(29.))
      .when(!open && !point.transition.curve.is_linear(), |d| {
        d.child(
          div()
            .absolute()
            .right(px(1.))
            .top(px(1.))
            .size(px(4.))
            .rounded_full()
            .bg(rgb(ACCENT)),
        )
      });
    if cut || self.tape.dragging() {
      return button.cursor_default().opacity(if open { 1. } else { 0.4 });
    }
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
    button.on_click(cx.listener(move |v, _, w, cx| {
      if v.current_edit() == Some(point) {
        v.studio.transition_curve = !open;
        v.focus_player(w, cx);
        cx.notify();
      }
    }))
  }

  fn curve_presets(&self, point: EditPoint, curve: TransitionCurve, cx: &Context<Self>) -> Div {
    use TransitionCurve as C;
    let presets = [
      ("transition-linear", Icon::Linear, C::LINEAR),
      ("transition-ease-in", Icon::EaseIn, C::IN),
      ("transition-ease-out", Icon::EaseOut, C::OUT),
      ("transition-ease-in-out", Icon::EaseInOut, C::IN_OUT),
    ];
    div()
      .flex()
      .items_center()
      .gap_1()
      .h(px(26.))
      .child(div().text_color(rgb(TEXT)).flex_1().child(curve.label()))
      .children(presets.map(|(id, icon, value)| {
        let button = icon_button(
          id,
          icon,
          curve == value,
          format!("Set {}    Video transition", value.label()),
        )
        .w(px(25.))
        .h(px(22.));
        if !self.can_edit_transition() {
          return button
            .cursor_default()
            .opacity(if curve == value { 1. } else { 0.45 });
        }
        #[cfg(feature = "visual-tests")]
        let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
        button.on_click(cx.listener(move |v, _, w, cx| {
          v.focus_player(w, cx);
          // Compare the same frame unless the two curves coincide on it.
          let time = v.tape_position();
          let fraction = point.fraction(time);
          let coincident = (curve.at(fraction) - value.at(fraction)).abs() < 0.001;
          let at = (coincident && value != curve || fraction == 0. || fraction == 1.)
            .then_some(TransitionPosition::FirstThird);
          v.commit_transition_curve(point, value, at, cx);
        }))
      }))
      .child(div().w(px(1.)).h(px(17.)).bg(rgb(BORDER)))
      .child(self.curve_toggle(point, cx))
  }

  fn curve_handle(
    &self,
    point: EditPoint,
    curve: TransitionCurve,
    handle: Handle,
    height: f32,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let start = handle == Handle::CurveStart;
    let (x, y) = handle_xy(curve, start);
    let held = self
      .tape
      .transition_drag
      .is_some_and(|d| d.handle == handle);
    let id = handle.control();
    let label = format!(
      "{} slope {}%    Drag vertically · 0–300% · Esc cancels",
      if start { "Start" } else { "End" },
      curve.slope(start)
    );
    let knob = div()
      .id(id)
      .absolute()
      .role(gpui::Role::Slider)
      .aria_label(label.clone())
      .left(relative(x))
      .top(relative(y))
      .ml(px(-9.))
      .mt(px(-9.))
      .size(px(18.))
      .flex()
      .items_center()
      .justify_center()
      .rounded_full()
      .child(
        div()
          .size(px(9.))
          .border_2()
          .rounded_full()
          .border_color(rgb(if held { TRANSITION } else { TEXT }))
          .bg(rgb(if held { ACCENT } else { BASE })),
      );
    if !self.can_edit_transition() {
      return knob;
    }
    #[cfg(feature = "visual-tests")]
    let knob = knob.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
    knob
      .cursor_row_resize()
      .hover(|s| s.bg(rgba(0x69ded34a)))
      .tooltip(hint(label))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
          cx.stop_propagation();
          let scale = f64::from(TransitionCurve::MAX) / f64::from(height);
          v.start_transition_drag(point, handle, (e.position.y, scale), e, w, cx);
        }),
      )
  }

  fn curve_graph(
    &self,
    point: EditPoint,
    curve: TransitionCurve,
    t: f64,
    height: f32,
    cx: &Context<Self>,
  ) -> Div {
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let area = bounds.clone();
    let id = "transition-graph";
    let graph = div()
      .id(id)
      .relative()
      .h(px(height))
      .w_full()
      .role(gpui::Role::Slider)
      .aria_label("Seek within the transition curve")
      .child(
        canvas(
          move |b, _, _| bounds.set(Some(b)),
          move |b, (), w, _| paint_graph(b, curve, w),
        )
        .absolute()
        .size_full(),
      )
      .child(
        div()
          .absolute()
          .left(relative(t as f32))
          .w(px(1.))
          .h_full()
          .bg(rgb(TRANSITION))
          .child(
            div()
              .absolute()
              .left(px(-3.))
              .mt(px(-3.5))
              .top(relative(1. - curve.at(t) as f32))
              .size(px(7.))
              .bg(rgb(TRANSITION))
              .rounded_full(),
          ),
      )
      .children(
        [Handle::CurveStart, Handle::CurveEnd]
          .map(|h| self.curve_handle(point, curve, h, height, cx)),
      );
    #[cfg(feature = "visual-tests")]
    let graph = graph.when(self.offscreen, |d| d.child(self.measure_monitor(id)));
    let graph = graph.when(self.require_sequence_seek().is_ok(), |g| {
      g.cursor_pointer().on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
          let Some(b) = area.get() else { return };
          cx.stop_propagation();
          let fraction = f64::from((e.position.x - b.left()) / b.size.width).clamp(0., 1.);
          let offset = (point.transition.duration_ms as f64 * fraction).round() as u64;
          let time = point.start() + offset.min(point.transition.duration_ms);
          if v.current_edit() == Some(point)
            && v
              .jump_to_key(point.row, studio::Section::Transition, time, false, cx)
              .is_ok()
          {
            v.focus_player(w, cx);
          }
        }),
      )
    });
    div().p(px(9.)).rounded(px(3.)).bg(rgb(BASE)).child(graph)
  }

  pub(super) fn transition_curve_panel(
    &self,
    point: EditPoint,
    shown: EditPoint,
    available: Pixels,
    play: Stateful<Div>,
    cx: &Context<Self>,
  ) -> Div {
    let curve = shown.transition.curve;
    let time = if self.tape.transition_drag.is_some() {
      self.transition_preview_time(shown)
    } else {
      self.tape_position()
    };
    let t = shown.fraction(time);
    // Reserve the section header, pair, presets, readout, position buttons
    // and the graph padding. Track height changes can resize the viewport.
    let height = (f32::from(available) - 159.).clamp(48., 128.);
    let slopes = format!("Slopes  {}", curve.slopes());
    let progress = format!("{:.0}%  →  {:.0}% video", 100. * t, 100. * curve.at(t));
    div()
      .child(self.curve_presets(point, curve, cx))
      .child(self.curve_graph(point, curve, t, height, cx))
      .child(
        div()
          .flex()
          .items_center()
          .gap_1()
          .h(px(23.))
          .text_size(px(10.))
          .child(
            div()
              .id("transition-slopes")
              .text_color(rgb(MUTED))
              .tooltip(hint("Start and end slopes    100% matches linear speed"))
              .child(slopes),
          )
          .child(
            div()
              .id("transition-progress")
              .flex_1()
              .text_right()
              .text_color(rgb(TRANSITION))
              .tooltip(hint("Elapsed time → Video progress    Audio stays linear"))
              .child(progress),
          )
          .child(play),
      )
  }
}
