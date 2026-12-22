//! Direct trims sit above the seek rail. Enabled uses below are split by
//! sequence. Pixel coalescing affects drawing only, never seek targets.
use super::*;
use crate::model::Occurrences;
use review_core::SampleWindow;
use std::sync::Arc;

fn pixels(width: f32, duration: f64, start: Time, end: Time) -> (f32, f32) {
  // Keep a held instant visible, including at the far right of a long file.
  let x = |t: Time| (t.as_seconds() / duration * f64::from(width)) as f32;
  let min = width.min(2.);
  let a = x(start).floor().min(width - min);
  (a, x(end).ceil().max(a + min).min(width))
}

pub(super) fn marks(
  selections: Option<Arc<[(Time, Time)]>>,
  used: Option<&Occurrences>,
  duration: f64,
  at: Time,
) -> impl IntoElement {
  let bands = used.map(|uses| [uses.here.clone(), uses.elsewhere.clone()]);
  canvas(
    |_, _, _| (),
    move |bounds, _, window, _| {
      let width = f32::from(bounds.size.width);
      let mut paint = |a: f32, b: f32, y, h, color| {
        if b > a {
          window.paint_quad(fill(
            Bounds::new(bounds.origin + point(px(a), px(y)), size(px(b - a), px(h))),
            rgb(color),
          ));
        }
      };
      if let Some(ranges) = selections {
        let mut painted = 0.;
        for &(start, end) in ranges.iter() {
          let (a, b) = pixels(width, duration, start, end);
          let color = if start <= at && at < end { MINT } else { BLUE };
          paint(
            a.max(painted),
            (b - 1.).max(a + 1.).min(width),
            1.,
            3.,
            color,
          );
          painted = b.max(painted);
        }
      }
      if let Some([here, elsewhere]) = bands {
        for (ranges, y, color) in [(here, 12., MINT), (elsewhere, 15., SOFT)] {
          let mut painted = 0.;
          for &SampleWindow { start, end, .. } in ranges.iter() {
            let (a, b) = pixels(width, duration, start, end);
            paint(a.max(painted), b, y, 2., color);
            painted = b.max(painted);
          }
        }
      }
    },
  )
  .absolute()
  .left_0()
  .top(px(-7.))
  .w_full()
  .h(px(18.))
}

impl Review {
  pub(super) fn use_jump(
    &self,
    ranges: &Occurrences,
    forward: bool,
    cx: &mut Context<Self>,
  ) -> Div {
    let (key, glyph, label) = if forward {
      ("next-use-start", Icon::Next, "Next used range")
    } else {
      ("previous-use-start", Icon::Prev, "Previous used range")
    };
    let control = if let Some(at) = ranges.start(self.model.current(), forward) {
      let tip = format!("{label} on this source · {}", elapsed(at));
      button(cx, key, glyph, tip, false, Action::Seek { at })
    } else {
      icon(key, glyph, label, false)
        .opacity(0.35)
        .cursor_default()
    };
    self.trace_control(key, div().flex_none().child(control))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn used_pixels_keep_a_held_instant_visible_without_painting_through_a_gap() {
    let t = Time::millis;
    assert_eq!(pixels(100., 10., t(0), t(0)), (0., 2.));
    assert_eq!(pixels(100., 10., t(9999), t(9999)), (98., 100.));
    assert_eq!(pixels(100., 10., t(1000), t(3500)), (10., 35.));
    assert_eq!(pixels(100., 10., t(4130), t(4360)), (41., 44.));
    assert_eq!(pixels(1., 10., t(5000), t(5000)), (0., 1.));
  }
}
