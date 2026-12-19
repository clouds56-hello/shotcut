//! Keep the two scrollable lists aligned on the control in use. Selecting
//! a row only affects the inspector. Clicking the graph also cues a frame.
use super::*;
use gpui::{PathBuilder, point};
use std::{cell::Cell, rc::Rc};

fn curve(samples: Vec<f32>, strength: f32, at: f32, color: u32) -> impl IntoElement {
  canvas(
    |_, _, _| {},
    move |bounds, (), window, _| {
      let w = bounds.size.width;
      let h = bounds.size.height;
      let mid = bounds.top() + h * 0.5;
      let mut p = PathBuilder::stroke(px(1.5));
      let mut marker = PathBuilder::stroke(px(1.));
      let x = bounds.left() + w * at;
      marker.move_to(point(x, bounds.top()));
      marker.line_to(point(x, bounds.bottom()));
      let mut axis = PathBuilder::stroke(px(1.));
      axis.move_to(point(bounds.left(), mid));
      axis.line_to(point(bounds.right(), mid));
      if let Ok(line) = axis.build() {
        window.paint_path(line, rgb(BORDER))
      }
      for (i, &s) in samples.iter().enumerate() {
        let x = bounds.left() + w * (i as f32 / (samples.len() - 1).max(1) as f32);
        let v = point(x, mid - h * (0.24 * s * strength));
        if i == 0 { p.move_to(v) } else { p.line_to(v) }
      }
      if let [sample] = samples.as_slice() {
        p.line_to(point(bounds.right(), mid - h * (0.24 * sample * strength)));
      }
      if let Ok(line) = p.build() {
        window.paint_path(line, rgb(color))
      }
      if let Ok(line) = marker.build() {
        window.paint_path(line, rgb(PLAYHEAD))
      }
    },
  )
  .size_full()
}

impl Review {
  pub(super) fn select_motion_parameter(&mut self, index: usize, cx: &mut Context<Self>) {
    if let Some(p) = self.mesh.as_mut()
      && index < p.shot().parameters.len()
    {
      p.focus_parameter(index);
      cx.notify();
    }
  }

  pub(super) fn motion_sliders(&self, p: &Panel, cx: &Context<Self>) -> impl IntoElement + use<> {
    let s = p.shot();
    let n = p.current_frame();
    let scroll = if p.focused_part().is_some() {
      &p.parts.controls
    } else {
      &p.inspector.parameters
    };
    div()
      .relative()
      .flex_none()
      .child(
        div()
          .id(("motion-parameters", p.draw.shot))
          .max_h(px(184.))
          .overflow_y_scroll()
          .track_scroll(scroll)
          .children(
            s.parameters
              .iter()
              .enumerate()
              .filter(|(i, _)| p.part_parameter(*i))
              .map(|(i, param)| {
                let a = p.draw.strengths[i];
                let color = CURVES[i % CURVES.len()];
                let selected = i == p.inspector.selected;
                let tip = format!("{} strength · double-click to reset", param.label);
                let title = div()
                  .relative()
                  .id(("motion-control", i))
                  .role(gpui::Role::Button)
                  .aria_label(format!("Inspect {} curve", param.label))
                  .tooltip(hint(format!(
                    "{} · Show its curve and linked layers    ↑ ↓",
                    param.label
                  )))
                  .cursor_pointer()
                  .h(px(21.))
                  .flex()
                  .items_center()
                  .gap_2()
                  .child(div().size(px(7.)).rounded_full().bg(rgb(color)))
                  .child(
                    div()
                      .flex_1()
                      .min_w(px(0.))
                      .truncate()
                      .child(param.label.clone()),
                  )
                  .child(
                    div()
                      .text_color(rgb(MUTED))
                      .text_size(px(11.))
                      .child(format!("{:+.2}", param.samples[n] * a)),
                  )
                  .child(
                    div()
                      .w(px(42.))
                      .text_right()
                      .text_color(rgb(color))
                      .child(format!("{:.0}%", a * 100.)),
                  )
                  .on_click(cx.listener(move |v, _, _, cx| v.select_motion_parameter(i, cx)));
                #[cfg(feature = "visual-tests")]
                let title = title.when(i == 1, |t| {
                  t.child(self.measure_monitor("mesh-second-control"))
                });
                div()
                  .flex_none()
                  .h(px(46.))
                  .px_3()
                  .pt(px(1.))
                  .when(selected, |t| t.bg(rgb(0x29323a)))
                  .child(title)
                  .child(div().flex().child(self.slider(
                    slider::Slider::Mesh(Some(i)),
                    ("mesh-gain", i),
                    a * 0.5,
                    param.label.clone(),
                    tip,
                    cx,
                  )))
              }),
          ),
      )
      .child(workspace::scroll_indicator(scroll))
  }

  pub(super) fn motion_curves(
    &self,
    p: &Panel,
    at: f32,
    cx: &Context<Self>,
  ) -> impl IntoElement + use<> {
    let scroll = &p.inspector.curves;
    let s = p.shot();
    div()
      .relative()
      .flex_none()
      .py_1()
      .border_t_1()
      .border_color(rgb(BORDER))
      .child(
        div()
          .id(("motion-curves", p.draw.shot))
          .max_h(px(100.))
          .overflow_y_scroll()
          .track_scroll(scroll)
          .children(s.parameters.iter().enumerate().map(|(i, param)| {
            let selected = i == p.inspector.selected;
            let color = CURVES[i % CURVES.len()];
            let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
            let measure = bounds.clone();
            let name = div()
              .id(("motion-curve-name", i))
              .role(gpui::Role::Button)
              .aria_label(format!("Show {} control", param.label))
              .tooltip(hint(format!(
                "{} · Show its strength control    ↑ ↓",
                param.label
              )))
              .cursor_pointer()
              .truncate()
              .w(px(100.))
              .flex_none()
              .text_size(px(11.))
              .text_color(rgb(color))
              .child(param.label.clone())
              .on_click(cx.listener(move |v, _, _, cx| v.select_motion_parameter(i, cx)));
            let graph = div()
              .id(("motion-graph", i))
              .role(gpui::Role::Button)
              .aria_label(format!("Seek on {} curve", param.label))
              .tooltip(hint(format!("{} · Click to cue a frame", param.label)))
              .cursor_pointer()
              .flex_1()
              .h_full()
              .relative()
              .child(
                canvas(move |b, _, _| measure.set(Some(b)), |_, _, _, _| {})
                  .absolute()
                  .inset_0(),
              )
              .child(curve(param.samples.clone(), p.draw.strengths[i], at, color))
              .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &gpui::MouseDownEvent, _, cx| {
                  if let Some(b) = bounds.get() {
                    let fraction = (e.position.x - b.left()) / b.size.width.max(px(1.));
                    v.select_motion_parameter(i, cx);
                    v.mesh_slider(None, Some(fraction), cx);
                    cx.stop_propagation();
                  }
                }),
              );
            #[cfg(feature = "visual-tests")]
            let graph = graph
              .when(selected, |g| {
                g.child(self.measure_monitor("mesh-current-curve"))
              })
              .when(i == 1, |g| {
                g.child(self.measure_monitor("mesh-second-curve"))
              });
            div()
              .flex()
              .px_3()
              .items_center()
              .gap_2()
              .h(px(25.))
              .flex_none()
              .when(!p.part_parameter(i), |r| r.opacity(0.43))
              .when(selected && p.part_parameter(i), |r| r.bg(rgb(0x253038)))
              .child(name)
              .child(graph)
          })),
      )
      .child(workspace::scroll_indicator(scroll))
  }
}
