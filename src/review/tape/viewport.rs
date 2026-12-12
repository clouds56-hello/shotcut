// The viewport is measured in tape milliseconds. Rendering, scrubbing, and
// pointer zoom must all convert through the same two edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Viewport {
  duration: u64,
  start: u64,
  span: u64,
}

impl Viewport {
  pub(super) fn fit(duration: u64) -> Self {
    Self {
      duration,
      start: 0,
      span: duration,
    }
  }

  // Keep a fitted sequence fitted. On a zoomed tape preserve the visible
  // duration, clamping the window when a ripple moves the end to the left.
  pub(super) fn resized(self, duration: u64) -> Self {
    if !self.zoomed() || self.span >= duration {
      return Self::fit(duration);
    }
    Self {
      duration,
      start: self.start.min(duration - self.span),
      span: self.span,
    }
  }

  pub(super) fn start(self) -> u64 {
    self.start
  }

  pub(super) fn end(self) -> u64 {
    self.start + self.span
  }

  pub(super) fn contains(self, time: u64) -> bool {
    (self.start..=self.end()).contains(&time)
  }

  pub(super) fn zoomed(self) -> bool {
    self.span < self.duration
  }

  pub(super) fn scale(self) -> f64 {
    self.duration.max(1) as f64 / self.span.max(1) as f64
  }

  pub(super) fn fraction(self, time: u64) -> f64 {
    let offset = time.clamp(self.start, self.end()) - self.start;
    offset as f64 / self.span.max(1) as f64
  }

  pub(super) fn time(self, fraction: f64) -> u64 {
    let offset = (self.span as f64 * fraction.clamp(0., 1.)).round() as u64;
    self.start + offset.min(self.span)
  }

  fn place(&mut self, anchor: u64, fraction: f64) {
    let distance = (self.span as f64 * fraction).round() as u64;
    self.start = anchor
      .saturating_sub(distance)
      .min(self.duration - self.span);
  }

  fn set_span(&mut self, span: u64) {
    // The lower strip handles frame-level inspection.
    self.span = span.clamp(1000.min(self.duration), self.duration);
  }

  pub(super) fn zoom(&mut self, factor: f64, fraction: f64) {
    if !factor.is_finite() || factor <= 0. || !fraction.is_finite() {
      return;
    }
    let fraction = fraction.clamp(0., 1.);
    let anchor = self.time(fraction);
    self.set_span((self.span as f64 / factor).round() as u64);
    self.place(anchor, fraction);
  }

  pub(super) fn focus(&mut self, start: u64, end: u64) {
    let length = end.saturating_sub(start);
    self.set_span(length.saturating_add(length / 4));
    self.center(start + length / 2);
  }

  pub(super) fn center(&mut self, time: u64) {
    self.place(time, 0.5);
  }

  pub(super) fn pan(&mut self, fraction: f64) {
    if !fraction.is_finite() {
      return;
    }
    let distance = (self.span as f64 * fraction.abs()).round() as u64;
    self.start = if fraction < 0. {
      self.start.saturating_sub(distance)
    } else {
      self
        .start
        .saturating_add(distance)
        .min(self.duration - self.span)
    };
  }

  // Page forward or backward at the edge, keeping context around a cut.
  pub(super) fn follow(&mut self, time: u64, rate: f32) {
    if time > self.end() || (time == self.end() && rate > 0.) {
      self.place(time, if rate > 0. { 0.12 } else { 0.5 });
    } else if time < self.start || (time == self.start && rate < 0.) {
      self.place(time, if rate < 0. { 0.88 } else { 0.5 });
    }
  }

  // Use the usable travel of the thumb, including its minimum hit width.
  pub(super) fn thumb(self, width: f32) -> (f32, f32) {
    let size = (width / self.scale() as f32).max(22.).min(width);
    let progress = self.start as f64 / (self.duration - self.span).max(1) as f64;
    ((width - size) * progress as f32, size)
  }

  pub(super) fn move_thumb(&mut self, left: f32, width: f32) {
    let travel = width - self.thumb(width).1;
    if travel > 0. {
      let fraction = f64::from((left / travel).clamp(0., 1.));
      let max = self.duration - self.span;
      self.start = ((max as f64 * fraction).round() as u64).min(max);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn ripple_keeps_fit_or_preserves_a_clamped_zoom_window() {
    let mut view = Viewport::fit(20_000);
    assert_eq!(view.resized(15_000), Viewport::fit(15_000));
    assert_eq!(view.resized(31_000), Viewport::fit(31_000));
    view.zoom(4., 1.);
    let shorter = view.resized(14_000);
    assert_eq!((shorter.start(), shorter.end()), (9000, 14_000));
    let longer = shorter.resized(20_000);
    assert_eq!((longer.start(), longer.end()), (9000, 14_000));
    assert_eq!(shorter.resized(4000), Viewport::fit(4000));
    assert_eq!(shorter.resized(0), Viewport::fit(0));
  }

  #[test]
  fn pointer_anchor_and_hit_testing_share_the_same_time() {
    let mut view = Viewport::fit(57_301);
    for anchor in [0.3, 0.8, 0.25, 0.5, 0., 1.] {
      let before = view.time(anchor);
      view.zoom(1.7, anchor);
      assert_eq!(view.time(anchor), before);
      assert_eq!(view.time(-0.1), view.start());
      assert_eq!(view.time(1.2), view.end());
      for time in [view.start(), view.start() + 17, before, view.end()] {
        assert_eq!(view.time(view.fraction(time)), time);
      }
    }
    view.zoom(0.001, 0.9);
    assert_eq!(view, Viewport::fit(57_301));
  }

  #[test]
  fn short_or_empty_tapes_and_extreme_endpoints_are_safe() {
    for duration in [0, 1, 500, 1000, u64::MAX] {
      let mut view = Viewport::fit(duration);
      assert_eq!(view.time(1.), duration);
      view.zoom(4., 1.);
      view.pan(4.);
      assert_eq!(view.end(), duration);
      view.pan(-4.);
      assert_eq!(view.start(), 0);
      assert_eq!(view.zoomed(), duration > 1000);
    }
  }

  #[test]
  fn focus_and_follow_respect_both_ends_and_page_in_both_directions() {
    let mut view = Viewport::fit(24_000);
    view.focus(5000, 9000);
    assert_eq!((view.start(), view.end()), (4500, 9500));
    view.follow(9500, 1.);
    assert_eq!(view.start(), 8900);
    view.follow(8900, -2.);
    assert_eq!(view.start(), 4500);
    view.follow(24_000, 1.);
    assert_eq!(view.end(), 24_000);
    view.follow(0, -1.);
    assert_eq!(view.start(), 0);
  }

  #[test]
  fn minimum_width_thumb_can_reach_the_last_millisecond() {
    let mut view = Viewport::fit(240_000);
    view.zoom(512., 0.);
    assert_eq!(view.thumb(600.), (0., 22.));
    view.move_thumb(289., 600.);
    assert_eq!(view.start(), 119_500);
    view.move_thumb(578., 600.);
    assert_eq!(view.end(), 240_000);
    assert_eq!(view.thumb(600.), (578., 22.));
    view.move_thumb(-10., 600.);
    assert_eq!(view.start(), 0);
  }
}
