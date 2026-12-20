//! Keep the two scrollable lists aligned on the control in use. Selecting
//! a row only affects the inspector. Clicking the graph also cues a frame.
use super::*;
use gpui::{PathBuilder, point};
use std::{cell::Cell, rc::Rc};

enum Trace {
  Deformation(Vec<f32>, f32),
  Pose {
    values: Arc<[f32]>,
    center: f32,
    span: f32,
  },
}

impl Trace {
  fn samples(&self) -> &[f32] {
    match self {
      Self::Deformation(values, _) => values,
      Self::Pose { values, .. } => values,
    }
  }
  fn height(&self, sample: f32) -> f32 {
    match self {
      Self::Deformation(_, gain) => 0.24 * sample * gain,
      // Position channels share one pixels-per-unit scale. Constant axes
      // have already been omitted and never reach this division.
      Self::Pose { center, span, .. } => 0.85 * ((sample - center) / span),
    }
  }
}

fn curve(trace: Trace, at: f32, color: u32) -> impl IntoElement {
  canvas(
    |_, _, _| {},
    move |bounds, (), window, _| {
      let samples = trace.samples();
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
        let v = point(x, mid - h * trace.height(s));
        if i == 0 { p.move_to(v) } else { p.line_to(v) }
      }
      if let [sample] = samples {
        p.line_to(point(bounds.right(), mid - h * trace.height(*sample)));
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
                let focus = s.focus_parameter() == Some(param.id.as_str());
                let value = if focus {
                  format!("{:.1} px", s.focus_sigma(n, &p.draw.strengths))
                } else {
                  format!("{:+.2}", param.samples[n] * a)
                };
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
                  .child(div().text_color(rgb(MUTED)).text_size(px(11.)).child(value))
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
    let s = p.shot();
    let scroll = if p.focused_part().is_some() {
      &p.parts.curves
    } else {
      &p.inspector.curves
    };
    let mut rows = Vec::new();
    for (i, param) in s
      .parameters
      .iter()
      .enumerate()
      .filter(|(i, _)| p.part_parameter(*i))
    {
      let name = div()
        .id(("motion-curve-name", i))
        .role(gpui::Role::Button)
        .aria_label(format!("Show {} control", param.label))
        .tooltip(hint(format!(
          "{} · Show its strength control    ↑ ↓",
          param.label
        )))
        .cursor_pointer()
        .child(param.label.clone())
        .on_click(cx.listener(move |v, _, _, cx| v.select_motion_parameter(i, cx)));
      let graph = Graph {
        key: i,
        parameter: Some(i),
        tip: format!("{} · Click to cue a frame", param.label),
        color: CURVES[i % CURVES.len()],
        trace: Trace::Deformation(param.samples.clone(), p.draw.strengths[i]),
      };
      let value = format!(
        "{:+.2}  ×  {:.0}%",
        param.samples[p.current_frame()],
        p.draw.strengths[i] * 100.
      );
      rows.push(graph.row(self, p, name, value, at, cx));
    }

    if let Some(channels) = &p.parts.pose_curves {
      if channels.is_empty() && rows.is_empty() {
        rows.push(
          div()
            .px_3()
            .text_size(px(11.))
            .text_color(rgb(MUTED))
            .child("Pose stays constant throughout this shot"),
        );
      }
      for channel in channels {
        let axis = channel.axis;
        let value = axis.format(channel.samples[p.current_frame()]);
        let label = axis.label();
        let tip = format!(
          "{label} · {} – {} · Read only · Click to cue a frame",
          axis.format(channel.min),
          axis.format(channel.max)
        );
        let color = CURVES[axis as usize];
        let name = div()
          .id(("pose-axis", axis as usize))
          .tooltip(hint(tip.clone()))
          .child(format!("{label}  {value}"));
        let graph = Graph {
          key: axis as usize,
          parameter: None,
          tip,
          color,
          trace: Trace::Pose {
            values: channel.samples.clone(),
            center: (channel.min + channel.max) * 0.5,
            span: channel.span(channels),
          },
        };
        let range = format!(
          "{} – {}",
          axis.format(channel.min),
          axis.format(channel.max)
        );
        rows.push(graph.row(self, p, name, range, at, cx));
      }
    }
    div()
      .relative()
      .flex_none()
      .py_1()
      .border_t_1()
      .border_color(rgb(BORDER))
      .children(self.exposure_row(p, at, cx))
      .child(
        div()
          .id(("motion-curves", p.draw.shot))
          .max_h(px(if p.exposure.is_some() { 75. } else { 100. }))
          .overflow_y_scroll()
          .track_scroll(scroll)
          .children(rows),
      )
      .child(workspace::scroll_indicator(scroll))
  }
}

struct Graph {
  key: usize,
  parameter: Option<usize>,
  tip: String,
  color: u32,
  trace: Trace,
}

impl Graph {
  fn row(
    self,
    _view: &Review,
    panel: &Panel,
    name: Stateful<Div>,
    value: String,
    at: f32,
    cx: &Context<Review>,
  ) -> Div {
    let Self {
      key,
      parameter,
      tip,
      color,
      trace,
    } = self;
    let selected = parameter == Some(panel.inspector.selected);
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let measure = bounds.clone();
    let graph = div()
      .id((
        if parameter.is_none() {
          "pose-graph"
        } else {
          "motion-graph"
        },
        key,
      ))
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .cursor_pointer()
      .flex_1()
      .h_full()
      .relative()
      .child(
        canvas(move |b, _, _| measure.set(Some(b)), |_, _, _, _| {})
          .absolute()
          .inset_0(),
      )
      .child(curve(trace, at, color))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &gpui::MouseDownEvent, _, cx| {
          if let Some(b) = bounds.get() {
            let fraction = (e.position.x - b.left()) / b.size.width.max(px(1.));
            if let Some(i) = parameter {
              v.select_motion_parameter(i, cx);
            }
            v.mesh_slider(None, Some(fraction), cx);
            cx.stop_propagation();
          }
        }),
      );
    #[cfg(feature = "visual-tests")]
    let graph = graph
      .when(selected, |g| {
        g.child(_view.measure_monitor("mesh-current-curve"))
      })
      .when(parameter == Some(1), |g| {
        g.child(_view.measure_monitor("mesh-second-curve"))
      })
      .when(parameter.is_none(), |g| {
        g.child(_view.measure_monitor(&format!("mesh-pose-curve-{key}")))
      });
    let label = name
      .truncate()
      .w_full()
      .min_w(px(0.))
      .text_size(px(11.))
      .text_color(rgb(color));
    let value = div()
      .w_full()
      .truncate()
      .text_size(px(10.))
      .text_color(rgb(MUTED))
      .text_right()
      .child(value);
    time_row(panel, label, graph, value).when(selected, |r| r.bg(rgb(0x253038)))
  }
}
