//! Expand the native monitor in the same window. Its compact rail uses
//! the full sequence clock, independent of the parked timeline viewport.
use super::*;
use review_core::Cut;

impl Review {
  pub(super) fn cinema_button(&self, cx: &mut Context<Self>) -> Div {
    let (glyph, name) = if self.cinema {
      (Icon::RestoreLayout, "Restore editor layout    ⇧F · Esc")
    } else {
      (Icon::Cinema, "Expand monitor    ⇧F")
    };
    let button = button(
      cx,
      "cinema",
      glyph,
      name,
      self.cinema,
      Action::Cinema { open: !self.cinema },
    );
    self.trace_control("cinema", div().flex_none().child(button))
  }

  pub(super) fn cinema_marks(&self, mut track: Div, width: f32, duration: f64) -> Div {
    let m = &self.model;
    let mut lines = vec![];
    if m.shared_timeline()
      && let Some(a) = m.reference_cuts()
    {
      starts(&mut lines, a, width, duration, true);
    }
    if !m.reference_only() {
      starts(&mut lines, &m.cuts, width, duration, false);
    }
    if !lines.is_empty() {
      track = track.child(
        canvas(
          |_, _, _| (),
          move |bounds, _, window, _| {
            for &(x, reference) in &lines {
              let offset = if reference { -5. } else { 4. };
              let p = bounds.origin + point(px(x), px(offset));
              window.paint_quad(fill(
                Bounds::new(p, size(px(1.), px(5.))),
                rgb(if reference { BLUE } else { MINT }),
              ));
            }
          },
        )
        .absolute()
        .inset_0(),
      );
    }
    track
  }
}

/// The small rail needs one tick for a cluster. Skip hidden starts in
/// long edits without allocating a control or a thumbnail for each one.
fn starts(lines: &mut Vec<(f32, bool)>, cuts: &[Cut], width: f32, duration: f64, reference: bool) {
  if width <= 0. || duration <= 0. {
    return;
  }
  let x = |c: &Cut| ((c.span.start.as_seconds() / duration) as f32 * width).floor();
  let mut rest = cuts.get(1..).unwrap_or_default();
  while let Some(first) = rest.first() {
    let left = x(first);
    if left >= width {
      break;
    }
    lines.push((left, reference));
    let take = rest.partition_point(|c| x(c) < left + 4.);
    rest = &rest[take..];
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn repeated_shots_in_a_dense_cut_use_separate_tick_rows() {
    let cuts: Vec<_> = (0..100)
      .map(|i| Cut {
        placement: format!("pass-{i}").parse().unwrap(),
        shot: "take".parse().unwrap(),
        span: review_core::Span {
          start: Time::millis(i * 10),
          duration: Time::millis(10),
        },
        transition: None,
      })
      .collect();
    let mut result = Vec::new();
    starts(&mut result, &cuts, 8., 1., true);
    starts(&mut result, &cuts, 8., 1., false);
    assert_eq!(result, [(0., true), (4., true), (0., false), (4., false)]);
  }
}
