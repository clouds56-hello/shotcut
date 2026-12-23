//! Read the lens and rate under a pointer without touching playback.
//! A key has its own exact target and takes priority over a free reading.
use super::*;
use crate::model::Model;
use gpui::MouseMoveEvent;
use review_core::{Cut, Timing};

pub(super) struct CurveHint {
  pub span: std::ops::Range<f32>,
  pub overlay: Div,
}

// Allow for Menlo at 11 points and integer rounding of the icon gaps.
fn label_width(text: &str) -> f32 {
  (text.chars().count() as f32 * 6.7).ceil()
}

struct Reading {
  number: usize,
  zoom: Option<f64>,
  lens: Option<review_core::Lens>,
  speed: Option<Timing>,
}

/// Both sides own their curves in an overlap, even at the first tick
/// where the incoming image contributes no pixels yet.
fn placements(cuts: &[Cut], at: Time) -> std::ops::Range<usize> {
  let end = cuts.partition_point(|c| c.span.start <= at);
  let Some(i) = end.checked_sub(1) else {
    return 0..0;
  };
  let last = &cuts[i];
  if last.span.end().is_ok_and(|t| t <= at) {
    return end..end;
  }
  let overlap = last.transition_at(at).is_some();
  i.saturating_sub(usize::from(overlap))..end
}

impl Reading {
  fn at(m: &Model, index: usize, at: Time, camera: bool) -> Self {
    let cut = &m.picture_cuts()[index];
    let zoom = camera.then(|| m.cut_zoom_at(cut, at)).flatten();
    let lens = (camera && m.lens_open())
      .then(|| m.cut_lens_at(cut, at))
      .flatten();
    let speed = if m.speed_track.rows.is_empty() {
      None
    } else {
      let local = at.sample_since(cut.span.start).ok();
      local.and_then(|t| m.sequence_project().shot(&cut.shot).ok()?.timing(t).ok())
    };
    Self {
      number: index + 1,
      zoom,
      lens,
      speed,
    }
  }

  fn label(&self) -> (f32, Div) {
    let number = format!("{:02}", self.number);
    let mut width = label_width(&number);
    let mut part = row().gap(px(7.)).child(mono(number, SOFT, 11.));
    for (icon, tint, text) in [
      self
        .zoom
        .map(|z| (Icon::Camera, MINT, camera::zoom_label(z))),
      self.lens.map(|l| {
        (
          Icon::Focus,
          camera::FOCUS.tint,
          camera::FOCUS.format(l.focus_distance),
        )
      }),
      self.lens.map(|l| {
        (
          Icon::Aperture,
          camera::PUPIL.tint,
          camera::PUPIL.format(l.aperture),
        )
      }),
      self.speed.map(|t| (Icon::Clock, AMBER, retime::label(t))),
    ]
    .into_iter()
    .flatten()
    {
      width += 7. + 13. + 3. + label_width(&text);
      part = part.child(
        row()
          .gap(px(3.))
          .child(icon.draw(tint, 13.))
          .child(mono(text, tint, 11.)),
      );
    }
    (width, part)
  }
}

impl Review {
  fn clear_reading(&mut self, cx: &mut Context<Self>) {
    if self.curve_x.take().is_some() {
      cx.notify();
    }
  }

  pub(super) fn read_curves(&self, lanes: Div, cx: &mut Context<Self>) -> Stateful<Div> {
    lanes
      .id("sequence-curves")
      .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
        if e.pressed_button.is_none() && v.drag.is_none() && v.curve_x != Some(e.position.x) {
          v.curve_x = Some(e.position.x);
          cx.notify();
        }
      }))
      .on_mouse_exit(cx.listener(|v, _, _, cx| v.clear_reading(cx)))
      .on_hover(cx.listener(|v, over: &bool, _, cx| {
        if !*over {
          v.clear_reading(cx);
        }
      }))
  }

  pub(in crate::ui) fn over_key(
    &mut self,
    e: &MouseMoveEvent,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.drag.is_none() && e.pressed_button.is_none() {
      self.clear_reading(cx);
      cx.stop_propagation();
    }
  }

  fn reading(&self, camera: bool) -> Option<(f32, Time, Vec<Reading>)> {
    let mouse = self.curve_x?;
    if self.drag.is_some()
      || self.cinema
      || self.mixing()
      || self.quality_menu
      || self.sequence_menu
      || self.proxies.open
    {
      return None;
    }
    let m = &self.model;
    let layout = self.layout;
    let x = f32::from(mouse) - layout.track_left();
    if !(0. ..layout.width).contains(&x) {
      return None;
    }
    let grid = crate::timeline::sequence_grid(m, m.reference_only());
    let at = drag::at_x(mouse, layout.origin(), layout.scaled(), m.total(), grid);
    let values = placements(m.picture_cuts(), at)
      .map(|index| Reading::at(m, index, at, camera))
      .filter(|r| r.zoom.is_some() || r.speed.is_some())
      .collect::<Vec<_>>();
    (!values.is_empty()).then_some((x, at, values))
  }

  pub(super) fn curve_hint(&self, camera: bool) -> Option<CurveHint> {
    let (x, at, values) = self.reading(camera)?;
    let time = elapsed(at);
    // Border, padding, two gaps and a separator around the clock.
    let mut width = 2. + 16. + 16. + 1. + label_width(&time);
    let mut label = row()
      .justify_center()
      .h(px(21.))
      .gap(px(8.))
      .px(px(8.))
      .rounded(px(4.))
      .border_1()
      .border_color(rgb(EDGE))
      .bg(rgb(DARK))
      .child(mono(time, TEXT, 11.))
      .child(rule());
    for (i, value) in values.iter().enumerate() {
      if i > 0 {
        width += 16. + label_width("→");
        label = label.child(mono("→", DIM, 11.));
      }
      let (space, part) = value.label();
      width += space;
      label = label.child(part);
    }
    // Center on the pointer through the middle of the ruler. Clamp
    // only at its ends so crossing the midpoint cannot flip the label.
    let left = (x - width * 0.5).clamp(0., (self.layout.width - width).max(0.));
    let badge = div()
      .absolute()
      .left(px(left))
      .top(px(1.))
      .child(label.w(px(width)));
    let head = self.layout.x(fraction(&self.model));
    let overlay = div()
      .absolute()
      .inset_0()
      .when((head - x).abs() > 2., |d| {
        d.child(
          div()
            .absolute()
            .left(px(x))
            .w(px(1.))
            .top(px(22.))
            .bottom_0()
            .bg(rgba(0xffffff52)),
        )
      })
      .child(self.trace_control("curve-reading", badge));
    Some(CurveHint {
      span: left - 5. ..left + width + 5.,
      overlay,
    })
  }

  pub(in crate::ui) fn curve_point(&self, y: f32, tint: u32, id: &'static str) -> Option<Div> {
    let x = self.layout.x(fraction(&self.model));
    if !(0. ..=self.layout.width).contains(&x) {
      return None;
    }
    let point = div()
      .absolute()
      .left(px(x - 4.25))
      .top(px(y - 5.))
      .size(px(10.))
      .child(
        div()
          .size_full()
          .rounded_full()
          .border_2()
          .border_color(rgb(tint)),
      );
    Some(self.trace_control(id, point))
  }

  #[cfg(feature = "visual-tests")]
  pub(crate) fn curve_reading(&self) -> Option<serde_json::Value> {
    let (x, at, values) = self.reading(self.show_camera_lane())?;
    let shots = values
      .iter()
      .map(|r| {
        let mut value = serde_json::json!({
          "number":r.number,"zoom":r.zoom,"speed":r.speed.map(retime::label),
        });
        if let Some(lens) = r.lens {
          value["lens"] = serde_json::json!(lens);
        }
        value
      })
      .collect::<Vec<_>>();
    Some(serde_json::json!({"x":x,"at":at,"shots":shots}))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::{Blend, Easing, Span, Transition};

  #[test]
  fn a_shared_endpoint_starts_the_next_pair_and_the_last_end_is_empty() {
    let cuts = ["left", "middle", "right"]
      .into_iter()
      .enumerate()
      .map(|(i, name)| Cut {
        placement: name.parse().unwrap(),
        shot: "film".parse().unwrap(),
        span: Span {
          start: Time::seconds(i as u64),
          duration: Time::seconds(2),
        },
        transition: (i > 0).then(|| Transition {
          from: if i == 1 { "left" } else { "middle" }.parse().unwrap(),
          duration: Time::seconds(1),
          blend: Blend::Dissolve,
          easing: Easing::Linear,
        }),
      })
      .collect::<Vec<_>>();
    assert_eq!(placements(&cuts, Time::ZERO), 0..1);
    assert_eq!(placements(&cuts, Time::seconds(1)), 0..2);
    assert_eq!(placements(&cuts, Time::seconds(2)), 1..3);
    assert_eq!(placements(&cuts, Time::seconds(3)), 2..3);
    assert!(placements(&cuts, Time::seconds(4)).is_empty());
    assert!(placements(&[], Time::ZERO).is_empty());
  }
}
