//! Show the input clock independently of camera and layer animation.
use super::monitor::{path, pos};
use super::*;
use crate::timeline::SpeedProfile;
use review_core::{Layer, Timing};
use review_render::Point;

pub(super) fn label(timing: Timing) -> String {
  if timing.holding {
    "Hold".to_string()
  } else {
    format!("{:.2}×", timing.speed)
  }
}

pub(super) fn section(owner: &Id, layer: Option<&Layer>) -> SharedString {
  let suffix = layer.map_or("", |l| l.id.as_str());
  format!("timing/{owner}/{suffix}").into()
}

pub(super) fn rate_y(speed: f32, peak: f32) -> f32 {
  0.88 - 0.76 * speed / peak.max(1.)
}

pub(super) fn graph(
  curve: SpeedProfile,
  peak: f32,
  marker: Option<f32>,
  accent: u32,
) -> impl IntoElement {
  canvas(
    |_, _, _| (),
    move |rect, _, w, _| {
      let y = |v: f32| rate_y(v, peak);
      let p = |v: &Point| [v[0], y(v[1])];
      path(w, rect, [([0., y(1.)], [1., y(1.)])], 0xffffff42, 1.);
      let mut line = PathBuilder::stroke(px(1.8));
      let mut previous = None;
      for [start, control, end] in curve.arcs.iter() {
        if previous.is_none() {
          line.move_to(pos(rect, p(start)));
        } else if previous != Some(start) {
          line.line_to(pos(rect, p(start)));
        }
        line.curve_to(pos(rect, p(end)), pos(rect, p(control)));
        previous = Some(end);
      }
      if previous.is_some()
        && let Ok(stroke) = line.build()
      {
        w.paint_path(stroke, rgb(accent));
      }
      // The inspector draws its own points. The sequence uses
      // interactive squares at these same heights.
      if let Some(x) = marker {
        for key in curve.arcs.iter().map(|a| &a[0]).chain(previous) {
          let center = pos(rect, p(key));
          w.paint_quad(fill(
            Bounds::new(center - point(px(2.), px(2.)), size(px(4.), px(4.))),
            rgb(accent),
          ));
        }
        path(w, rect, [([x, 0.], [x, 1.])], (RED << 8) | 0xff, 1.5);
      }
    },
  )
  .size_full()
}

impl Review {
  pub(super) fn speed_readout(
    &self,
    owner: &Id,
    layer: Option<&Layer>,
    local: Time,
    timing: Timing,
    cx: &mut Context<Self>,
  ) -> Div {
    let clock = self.preview.picture_clock(&self.model);
    let (map, duration, start) = if let Some(layer) = layer {
      (&layer.time_map, layer.span.duration, layer.span.start)
    } else if let Ok(shot) = clock.project.shot(owner) {
      (&shot.time_map, shot.duration, Time::ZERO)
    } else {
      return div();
    };
    let curve = SpeedProfile::new(map, duration);
    let peak = curve.peak;
    let progress = (local.as_seconds() / duration.as_seconds()) as f32;
    let keys = &map.0;
    let title = match timing.interval {
      Some(span) if timing.holding => format!("Hold · {}", seconds(span.duration)),
      _ => format!("Speed · {}", label(timing)),
    };
    let suffix = layer.map_or("", |l| l.id.as_str());
    let section = section(owner, layer);
    let span = review_core::Span { start, duration };
    let steps = clock.key_steps(owner, span, local, keys, |key| key.at);
    let step = |next: bool, cx: &mut Context<Self>| {
      let (target, glyph, direction, tag) = if next {
        (steps.next.clone(), Icon::StepForward, "Next", "next-key")
      } else {
        (
          steps.previous.clone(),
          Icon::StepBack,
          "Previous",
          "prev-key",
        )
      };
      let id = SharedString::from(format!("{tag}/{section}"));
      let section = section.clone();
      let text = match &target {
        Some((time, _)) => format!("{direction} speed key · {}", elapsed(*time)),
        None => format!("{direction} speed key outside this view"),
      };
      let b = icon(id, glyph, text, false).size(px(21.));
      let b = if let Some((at, placement)) = target
        && self.preview.held_token().is_none()
      {
        b.on_click(cx.listener(move |v, _, w, c| {
          v.seek_key(at, placement.clone(), section.clone(), w, c);
        }))
      } else {
        b.opacity(0.35).cursor_default()
      };
      let button = div().flex_none().child(b);
      if layer.is_none() {
        self.trace_control(tag, button)
      } else if self
        .preview
        .inspected_part(&self.model)
        .is_some_and(|(o, l)| o == owner && l.as_str() == suffix)
      {
        self.trace_control(
          if next {
            "next-layer-key"
          } else {
            "prev-layer-key"
          },
          button,
        )
      } else {
        button
      }
    };
    let body = column()
      .gap_1()
      .flex_none()
      .child(
        row()
          .gap_1()
          .child(Icon::Clock.draw(AMBER, 14.))
          .child(strong(title, AMBER, 11.))
          .child(space())
          .child(step(false, cx))
          .child(step(true, cx)),
      )
      .child(
        div()
          .rounded(px(4.))
          .overflow_hidden()
          .w_full()
          .h(px(if layer.is_some() { 32. } else { 48. }))
          .bg(rgb(DARK))
          .child(graph(curve, peak, Some(progress), AMBER)),
      )
      .child(
        row()
          .child(mono(elapsed(local), SOFT, 10.5))
          .child(space())
          .child(Icon::Arrow.draw(DIM, 12.))
          .child(space())
          .child(mono(format!("In {}", elapsed(timing.input)), TEXT, 10.5)),
      );
    self.detail_scroll().section(section, body)
  }
}
