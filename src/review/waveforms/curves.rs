//! A1 and A2 use the same curve for the shaded area, the line, the
//! midpoint control and the audio samples. Only the visible part is drawn.
use super::*;
use crate::fades::{FadeCurve, FadeEdge};

fn travel(height: f32) -> f32 {
  (height - 5.).max(1.)
}

fn y(height: f32, gain: f64) -> f32 {
  height - 1. - travel(height) * gain as f32
}

fn x(visible: &Range<u64>, width: f32, ms: f64) -> f32 {
  width * ((ms - visible.start as f64) / (visible.end - visible.start).max(1) as f64) as f32
}

#[derive(Clone, Copy)]
pub(in crate::review) struct CurveDrag {
  pub edge: FadeEdge,
  original: FadeCurve,
  travel: f32,
}

impl CurveDrag {
  pub fn update(self, dy: f32, free: bool) -> FadeCurve {
    if dy.abs() < 1. {
      return self.original;
    }
    let value = (f32::from(self.original.percent()) - 100. * dy / self.travel).round();
    let percent = value.clamp(f32::from(FadeCurve::MIN), f32::from(FadeCurve::MAX)) as u8;
    if !free && percent.abs_diff(50) <= 3 {
      FadeCurve::default()
    } else {
      FadeCurve::try_from(percent).expect("Clamped midpoint")
    }
  }
}

pub(in crate::review) struct CurveGrip {
  pub drag: CurveDrag,
  pub x: f32,
  pub y: f32,
}

impl CurveGrip {
  const SIZE: f32 = 13.;

  pub fn new(
    span: FadeEnvelope,
    edge: FadeEdge,
    visible: &Range<u64>,
    width: f32,
    height: f32,
    top: f32,
  ) -> Option<Self> {
    let h = height - top;
    if span.duration(edge) == 0 || h < 14. || visible.is_empty() {
      return None;
    }
    let center = x(visible, width, span.midpoint(edge));
    // Keep the upper squares, A2 trims and neighboring cells reachable.
    // Never pin a midpoint to the viewport edge when zooming in.
    if center < 17.
      || center > width - 17.
      || (center - x(visible, width, span.time(edge) as f64)).abs() < 14.
    {
      return None;
    }
    let original = span.curve(edge);
    Some(Self {
      drag: CurveDrag {
        edge,
        original,
        travel: travel(h),
      },
      x: center,
      y: top + y(h, f64::from(original.percent()) / 100.),
    })
  }

  pub fn element(
    &self,
    id: impl Into<gpui::ElementId>,
    name: &str,
    active: bool,
    enabled: bool,
  ) -> Stateful<Div> {
    let label = self.drag.edge.describe(self.drag.original);
    let tip = format!(
      "{name}  ·  {label}\nDrag up or down · Double-click for linear · Hold ⌥ to bypass snapping"
    );
    div()
      .id(id)
      .role(gpui::Role::Slider)
      .aria_label(format!("{name}  {label}"))
      .aria_description(tip.clone())
      .absolute()
      .top(px(self.y - Self::SIZE * 0.5))
      .left(px(self.x - Self::SIZE * 0.5))
      .size(px(Self::SIZE))
      .rounded_full()
      .flex()
      .items_center()
      .justify_center()
      .child(
        div()
          .size(px(9.))
          .rounded_full()
          .border_1()
          .border_color(rgb(BASE))
          .bg(rgb(if active { GOLD } else { ACCENT }))
          .flex()
          .items_center()
          .justify_center()
          .when(self.drag.original.linear() && !active, |d| {
            d.child(div().rounded_full().size(px(4.)).bg(rgb(BASE)))
          }),
      )
      .when(enabled, |d| {
        d.occlude()
          .cursor_row_resize()
          .tooltip(hint(tip))
          .hover(|s| s.bg(rgba(0xffffff44)))
      })
  }
}

impl FadeEdge {
  pub(in crate::review) fn describe(self, curve: FadeCurve) -> String {
    let edge = match self {
      Self::In => "in",
      Self::Out => "out",
    };
    let mode = if curve.linear() { "  ·  Linear" } else { "" };
    format!("Fade {edge} midpoint  {}%{mode}", curve.percent())
  }
}

pub(in crate::review) fn fade_layer(
  r: FadeEnvelope,
  visible: Range<u64>,
  top: f32,
  shade: bool,
) -> impl IntoElement {
  fade_overlay(r, visible, top, shade, ACCENT)
}

pub(in crate::review) fn fade_overlay(
  r: FadeEnvelope,
  visible: Range<u64>,
  top: f32,
  shade: bool,
  color: u32,
) -> impl IntoElement {
  canvas(
    |_, _, _| (),
    move |bounds, _, window, _| {
      let width = f32::from(bounds.size.width);
      let height = f32::from(bounds.size.height);
      for (a, b, edge) in [
        (r.start_ms, r.time(FadeEdge::In), FadeEdge::In),
        (r.time(FadeEdge::Out), r.end_ms, FadeEdge::Out),
      ] {
        let start = visible.start.max(a);
        let end = visible.end.min(b);
        if end <= start {
          continue;
        }
        let curve = r.curve(edge);
        let at = |ms: f64| {
          let fraction = match edge {
            FadeEdge::In => (ms - a as f64) / (b - a) as f64,
            FadeEdge::Out => (b as f64 - ms) / (b - a) as f64,
          };
          let level = curve.gain(fraction);
          // A hidden waveform has only a narrow strip below the title.
          let offset = if shade {
            y(height, level)
          } else {
            height - 1. - 3. * level as f32
          };
          point(
            bounds.left() + px(x(&visible, width, ms)),
            bounds.top() + px(offset),
          )
        };
        let from = at(start as f64);
        let to = at(end as f64);
        let mut mask = PathBuilder::fill();
        let mut ramp = PathBuilder::stroke(px(1.5));
        ramp.move_to(from);
        if shade {
          mask.move_to(point(from.x, bounds.top()));
          mask.line_to(from);
        }
        let steps = if curve.linear() {
          1
        } else {
          (f32::from(to.x - from.x) / 2.).ceil().clamp(32., 128.) as u32
        };
        for i in 1..=steps {
          let p = at(start as f64 + (end - start) as f64 * f64::from(i) / f64::from(steps));
          ramp.line_to(p);
          if shade {
            mask.line_to(p);
          }
        }
        if shade {
          mask.line_to(point(to.x, bounds.top()));
          mask.close();
          if let Ok(path) = mask.build() {
            window.paint_path(path, rgba(0x0a0814b0));
          }
        }
        if let Ok(path) = ramp.build() {
          window.paint_path(path, rgb(color));
        }
      }
    },
  )
  .absolute()
  .top(px(top))
  .left_0()
  .w_full()
  .bottom_0()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn fade_curves_hit_exact_half_times_and_follow_vertical_motion_on_both_lanes() {
    let env = FadeEnvelope::new(100, 1000, 400, 301);
    let grip = |edge, visible| CurveGrip::new(env, edge, &visible, 450., 99., 14.);
    let a = grip(FadeEdge::In, 100..1000).unwrap();
    assert_eq!((a.x, a.y), (100., 58.));
    let b = grip(FadeEdge::Out, 100..1000).unwrap();
    assert_eq!((b.x, b.y), (374.75, 58.));
    for drag in [a.drag, b.drag] {
      assert_eq!(drag.update(-20., false).percent(), 75);
      assert_eq!(drag.update(20., false).percent(), 25);
      assert_eq!(drag.update(2., false).percent(), 50);
      assert_eq!(drag.update(2., true).percent(), 48);
      assert_eq!(drag.update(-112., true).percent(), 90);
      assert_eq!(drag.update(112., true).percent(), 10);
    }
    assert!(grip(FadeEdge::In, 350..750).is_none());
    assert!(grip(FadeEdge::Out, 320..790).is_none());
    assert_eq!(grip(FadeEdge::In, 200..400).unwrap().x, 225.);
  }
}
