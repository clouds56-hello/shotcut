//! Show the input clock independently of camera and layer animation.
use super::monitor::{path, pos};
use super::*;
use review_core::{Layer, TimeMap, Timing};
use review_render::Point;

pub(super) fn label(timing: Timing) -> String {
  if timing.holding {
    "Hold".to_string()
  } else {
    format!("{:.2}×", timing.speed)
  }
}

/// Draw one exact quadratic per interval. Keep speed steps vertical and
/// retain the two ends of a hold at zero on the common vertical scale.
#[derive(Default)]
pub(super) struct Profile {
  arcs: Vec<[Point; 3]>,
  pub peak: f32,
}
impl Profile {
  pub fn new(map: &TimeMap, duration: Time) -> Self {
    let mut curve = Self::default();
    let end = duration.as_seconds();
    if end <= 0. {
      return curve;
    }
    curve.arcs.reserve(map.0.len().saturating_sub(1));
    for section in map.sections() {
      let a = (section.start.as_seconds() / end) as f32;
      let b = (section.end.as_seconds() / end) as f32;
      curve.arcs.push([
        [a, section.first as f32],
        [(a + b) * 0.5, section.control() as f32],
        [b, section.last as f32],
      ]);
      curve.peak = curve.peak.max(section.peak() as f32);
    }
    curve
  }
}

pub(super) fn graph(
  curve: Profile,
  peak: f32,
  marker: Option<f32>,
  accent: u32,
) -> impl IntoElement {
  let top = peak.max(1.);
  canvas(
    |_, _, _| (),
    move |rect, _, w, _| {
      let y = |v: f32| 0.88 - 0.76 * v / top;
      let p = |v: &Point| [v[0], y(v[1])];
      path(w, rect, [([0., y(1.)], [1., y(1.)])], 0xffffff42, 1.);
      let mut line = PathBuilder::stroke(px(1.8));
      let mut previous = None;
      for [start, control, end] in &curve.arcs {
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
      for key in curve.arcs.iter().map(|a| &a[0]).chain(previous) {
        let center = pos(rect, p(key));
        w.paint_quad(fill(
          Bounds::new(center - point(px(2.), px(2.)), size(px(4.), px(4.))),
          rgb(accent),
        ));
      }
      if let Some(x) = marker {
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
    let m = &self.model;
    let (map, duration, start) = if let Some(layer) = layer {
      (&layer.time_map, layer.span.duration, layer.span.start)
    } else if let Ok(shot) = m.project.shot(owner) {
      (&shot.time_map, shot.duration, Time::ZERO)
    } else {
      return div();
    };
    let curve = Profile::new(map, duration);
    let peak = curve.peak;
    let progress = (local.as_seconds() / duration.as_seconds()) as f32;
    let keys = &map.0;
    let title = match timing.interval {
      Some(span) if timing.holding => format!("Hold · {}", seconds(span.duration)),
      _ => format!("Speed · {}", label(timing)),
    };
    let suffix = layer.map_or("", |l| l.id.as_str());
    let section = SharedString::from(format!("timing/{owner}/{suffix}"));
    let step = |next: bool, cx: &mut Context<Self>| {
      let (key, glyph, direction, tag) = if next {
        (
          keys.get(keys.partition_point(|k| k.at <= local)),
          Icon::StepForward,
          "Next",
          "next-key",
        )
      } else {
        let pos = keys.partition_point(|k| k.at < local);
        (
          pos.checked_sub(1).and_then(|i| keys.get(i)),
          Icon::StepBack,
          "Previous",
          "prev-key",
        )
      };
      let target = key.and_then(|key| {
        let (at, placement) = m.speed_key(owner, start.plus(key.at).ok()?, key.at == duration)?;
        if (next && at <= m.current()) || (!next && at >= m.current()) {
          return None;
        }
        Some((at, placement))
      });
      let id = SharedString::from(format!("{tag}/{section}"));
      let section = section.clone();
      let text = match &target {
        Some((time, _)) => format!("{direction} speed key · {}", elapsed(*time)),
        None => format!("{direction} speed key outside this view"),
      };
      let b = icon(id, glyph, text, false).size(px(21.));
      let b = if let Some((at, placement)) = target {
        b.on_click(cx.listener(move |v, _, w, c| {
          v.transport.stop();
          v.apply(Action::Seek { at }, w, c);
          if let Some(placement) = &placement
            && v.model.overlap().is_some()
          {
            v.apply(
              Action::InspectTransition {
                placement: placement.clone(),
              },
              w,
              c,
            );
          }
          v.detail_scroll().reveal_section(section.clone());
        }))
      } else {
        b.opacity(0.35).cursor_default()
      };
      let button = div().flex_none().child(b);
      if layer.is_none() {
        self.trace_control(tag, button)
      } else if m
        .selected_part()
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
