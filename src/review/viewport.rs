// The viewport measures milliseconds from a tape or recording start. Rendering, scrubbing, and
// pointer zoom must all convert through the same two edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Viewport {
  duration: u64,
  start: u64,
  span: u64,
  // A fixed playhead can put half the screen before zero or past the cut.
  // Keep the center in real tape time instead of inventing negative seeks.
  pin: Option<u64>,
}

// Keep the return point with the tape or recording that owns the clock.
// A ruler is copied for drawing, hit testing and scrubbing. Those projections
// must never replace the user's last detail view.
#[derive(Clone, Copy, Default)]
pub(super) struct ZoomMemory {
  detail: Option<(Viewport, Option<u64>)>,
}

#[derive(serde::Serialize)]
pub(super) struct ZoomReturn {
  viewport_span_ms: u64,
  fixed_playhead: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Anchor {
  Start(u64),
  Center(u64),
}

impl Anchor {
  pub(super) fn parse(start: Option<u64>, center: Option<u64>) -> Result<Option<Self>, String> {
    match (start, center) {
      (Some(_), Some(_)) => Err("Choose one viewport position, either start or center.".into()),
      (Some(start), None) => Ok(Some(Self::Start(start))),
      (None, Some(center)) => Ok(Some(Self::Center(center))),
      (None, None) => Ok(None),
    }
  }

  // Only a recording ruler may start after zero. All anchors are absolute
  // on the requested clock and must refer to a playable millisecond.
  pub(super) fn window(
    self,
    mut view: Viewport,
    origin: u64,
    span: Option<u64>,
    previous: Option<Viewport>,
  ) -> Result<Viewport, String> {
    let (Self::Start(time) | Self::Center(time)) = self;
    let at = time
      .checked_sub(origin)
      .filter(|&t| t < view.duration())
      .ok_or("Choose a viewport position inside the playable interval.")?;
    if span == Some(0) {
      return Err("Choose a positive viewport span.".into());
    }
    match self {
      Self::Start(_) => view.window_from(at, span.unwrap_or(view.span())),
      Self::Center(_) => view.inspect_at(at, span, previous),
    }
    Ok(view)
  }
}

impl ZoomMemory {
  pub(super) fn observe(&mut self, before: Viewport, after: Viewport, at: Option<u64>) {
    if before.duration == after.duration && !before.fitted() && after.fitted() {
      self.detail = Some((before, at));
    }
  }

  pub(super) fn target(self, view: Viewport, at: Option<u64>) -> Option<Viewport> {
    let (saved, anchor) = self.detail?;
    if !view.fitted() || view.duration == 0 {
      return None;
    }
    let mut next = saved.resized(view.duration);
    if saved.pinned() {
      next.set_pin(at.or(saved.pin));
    } else if at != anchor
      && let Some(position) = at
    {
      // A seek while fitted is how a reviewer picks a different edit point.
      next.center(position);
    }
    (!next.fitted()).then_some(next)
  }
}

impl Viewport {
  pub(super) const MIN_SPAN: u64 = 1_000;

  // A shot can last less than the usual minimum interactive zoom. Its
  // projected window must never include frames owned by a neighboring cut.
  pub(super) fn interval(duration: u64, range: std::ops::Range<u64>) -> Self {
    debug_assert!(!range.is_empty() && range.end <= duration);
    Self {
      duration,
      start: range.start,
      span: range.end - range.start,
      pin: None,
    }
  }

  pub(super) fn fit(duration: u64) -> Self {
    Self {
      duration,
      start: 0,
      span: duration,
      pin: None,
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
      pin: self.pin.map(|t| t.min(duration)),
    }
  }

  pub(super) fn pinned(self) -> bool {
    self.pin.is_some()
  }

  pub(super) fn set_pin(&mut self, position: Option<u64>) {
    self.pin = position.map(|t| t.min(self.duration));
    if let Some(t) = self.pin {
      self.place(t, 0.5);
    }
  }

  // Scale, filmstrip samples and ruler spacing use the nominal screen span.
  // Only the decoders and hit tests need the clipped interval.
  pub(super) fn duration(self) -> u64 {
    self.duration
  }

  pub(super) fn span(self) -> u64 {
    self.span
  }

  pub(super) fn start(self) -> u64 {
    self
      .pin
      .map_or(self.start, |t| t.saturating_sub(self.span.div_ceil(2)))
  }

  pub(super) fn end(self) -> u64 {
    self.pin.map_or(self.start + self.span, |t| {
      t.saturating_add(self.span.div_ceil(2)).min(self.duration)
    })
  }

  pub(super) fn contains(self, time: u64) -> bool {
    (self.start()..=self.end()).contains(&time)
  }

  pub(super) fn zoomed(self) -> bool {
    self.span < self.duration
  }

  pub(super) fn fitted(self) -> bool {
    !self.zoomed() && !self.pinned()
  }

  pub(super) fn zoom_return(self) -> ZoomReturn {
    ZoomReturn {
      viewport_span_ms: self.span,
      fixed_playhead: self.pinned(),
    }
  }

  pub(super) fn scale(self) -> f64 {
    self.duration.max(1) as f64 / self.span.max(1) as f64
  }

  pub(super) fn scale_label(self) -> String {
    let scale = (self.scale() * 10.).round() / 10.;
    if scale.fract() == 0. || scale >= 100. {
      format!("{scale:.0}×")
    } else {
      format!("{scale:.1}×")
    }
  }

  pub(super) fn fraction(self, time: u64) -> f64 {
    let scale = self.span.max(1) as f64;
    if let Some(center) = self.pin {
      let offset = i128::from(time.min(self.duration)) - i128::from(center);
      return (0.5 + offset as f64 / scale).clamp(0., 1.);
    }
    (time.clamp(self.start, self.end()) - self.start) as f64 / scale
  }

  pub(super) fn time(self, fraction: f64) -> u64 {
    let fraction = fraction.clamp(0., 1.);
    if let Some(center) = self.pin {
      let delta = (self.span as f64 * (fraction - 0.5)).round() as i128;
      return (i128::from(center) + delta).clamp(0, i128::from(self.duration)) as u64;
    }
    let offset = (self.span as f64 * fraction).round() as u64;
    self.start + offset.min(self.span)
  }

  pub(super) fn hit(self, fraction: f64) -> Option<u64> {
    (self.fraction(0)..=self.fraction(self.duration))
      .contains(&fraction)
      .then(|| self.time(fraction))
  }

  fn place(&mut self, anchor: u64, fraction: f64) {
    let distance = (self.span as f64 * fraction).round() as u64;
    self.start = anchor
      .saturating_sub(distance)
      .min(self.duration - self.span);
  }

  fn set_span(&mut self, span: u64) {
    self.span = span.clamp(Self::MIN_SPAN.min(self.duration), self.duration);
  }

  pub(super) fn window_from(&mut self, start: u64, span: u64) {
    self.pin = None;
    self.set_span(span);
    self.start = start.min(self.duration - self.span);
  }

  pub(super) fn frame_window(&mut self, span: u64, time: u64) {
    self.set_span(span);
    self.center(time);
  }

  // First inspection uses the middle of the logarithmic zoom slider. That
  // keeps neighboring edits visible when a single pixel spans many seconds.
  pub(super) fn inspect_at(&mut self, time: u64, span: Option<u64>, previous: Option<Self>) {
    self.pin = None;
    let span = span.unwrap_or_else(|| {
      if self.zoomed() {
        self.span()
      } else {
        previous
          .filter(|v| v.zoomed())
          .map_or_else(|| self.span_at(0.5), Self::span)
      }
    });
    self.frame_window(span, time);
  }

  // Equal distances on the slider represent equal ratios, so half the rail
  // remains useful even on a multi-hour source tape.
  pub(super) fn zoom_fraction(self) -> f32 {
    if self.duration <= Self::MIN_SPAN {
      return 0.;
    }
    (self.scale().ln() / (self.duration as f64 / Self::MIN_SPAN as f64).ln()) as f32
  }

  pub(super) fn span_at(self, fraction: f32) -> u64 {
    if self.duration <= Self::MIN_SPAN {
      return self.duration;
    }
    let f = f64::from(fraction.clamp(0., 1.));
    let max_scale = self.duration as f64 / Self::MIN_SPAN as f64;
    (self.duration as f64 / max_scale.powf(f)).round() as u64
  }

  pub(super) fn zoom(&mut self, factor: f64, fraction: f64) {
    if !factor.is_finite() || factor <= 0. || !fraction.is_finite() {
      return;
    }
    let fraction = if self.pinned() {
      0.5
    } else {
      fraction.clamp(0., 1.)
    };
    let anchor = self.time(fraction);
    self.set_span((self.span as f64 / factor).round() as u64);
    self.place(anchor, fraction);
  }

  pub(super) fn focus(&mut self, start: u64, end: u64) {
    if let Some(center) = self.pin {
      let half = center.abs_diff(start).max(center.abs_diff(end));
      self.set_span(half.saturating_mul(2).saturating_add(half / 2));
      self.place(center, 0.5);
      return;
    }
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
    if let Some(center) = self.pin {
      let next = if fraction < 0. {
        center.saturating_sub(distance)
      } else {
        center.saturating_add(distance)
      };
      self.set_pin(Some(next));
      return;
    }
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
    if self.pinned() {
      let full = Self::fit(self.duration);
      let left = width * full.fraction(self.start()) as f32;
      let right = width * full.fraction(self.end()) as f32;
      return (left, (right - left).max(1.).min(width - left));
    }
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
  fn inspection_keeps_context_on_long_tapes_and_honors_precise_requests() {
    let tape = Viewport::fit(2_100_000);
    let middle = Anchor::Center(1_050_000);
    let detail = middle.window(tape, 0, None, None).unwrap();
    assert_eq!(detail.span(), 45_826);
    assert_eq!(detail.time(0.5), 1_050_000);
    let frame = middle.window(detail, 0, Some(1000), None).unwrap();
    assert_eq!(frame.span(), 1000);
    assert_eq!(middle.window(tape, 0, None, Some(frame)).unwrap(), frame);
    assert!(Anchor::parse(Some(0), Some(100)).is_err());
  }

  #[test]
  fn recording_centers_are_relative_to_the_video_track_after_validation() {
    let track = Viewport::fit(12_000);
    let center = |t| Anchor::Center(t).window(track, 8000, Some(4000), None);
    assert!(center(7999).is_err());
    assert!(center(20_000).is_err());
    assert_eq!(center(8000).unwrap().start(), 0);
    assert_eq!(center(12_000).unwrap().start(), 2000);
    assert_eq!(center(19_999).unwrap().end(), 12_000);
  }

  #[test]
  fn fitted_zoom_preserves_a_detached_window_until_the_playhead_moves() {
    let full = Viewport::fit(30_000);
    let mut detail = full;
    detail.window_from(24_000, 4_000);
    let mut zoom = ZoomMemory::default();
    assert!(zoom.target(full, Some(500)).is_none());
    zoom.observe(detail, full, Some(500));
    zoom.observe(full, full, Some(500));
    assert_eq!(zoom.target(full, Some(500)), Some(detail));
    assert_eq!(zoom.target(full, Some(6000)).unwrap().start(), 4000);
    let shorter = Viewport::fit(9000);
    assert_eq!(zoom.target(shorter, Some(500)).unwrap().start(), 5000);
    assert!(zoom.target(Viewport::fit(3000), Some(500)).is_none());
    assert!(zoom.target(detail, Some(500)).is_none());
  }

  #[test]
  fn full_width_fixed_playhead_can_return_even_when_the_clip_is_short() {
    let full = Viewport::fit(750);
    let mut pinned = full;
    pinned.set_pin(Some(120));
    let mut zoom = ZoomMemory::default();
    zoom.observe(pinned, full, Some(120));
    let restored = zoom.target(full, Some(660)).unwrap();
    assert!(restored.pinned());
    assert_eq!(restored.span(), 750);
    assert_eq!(restored.time(0.5), 660);
  }

  #[test]
  fn logarithmic_zoom_reaches_fit_and_frame_detail_without_moving_time() {
    for duration in [0, 500, 2600, 60_767, 3_600_000] {
      let mut v = Viewport::fit(duration);
      assert_eq!(v.span_at(0.), duration);
      assert_eq!(v.span_at(1.), duration.min(Viewport::MIN_SPAN));
      let position = duration / 2;
      v.set_pin(Some(position));
      for f in [0., 0.03, 0.4, 0.9, 1.] {
        v.frame_window(v.span_at(f), position);
        assert_eq!(v.time(0.5), position);
        assert_eq!(v.span_at(v.zoom_fraction()), v.span());
        if duration > Viewport::MIN_SPAN {
          assert!((v.zoom_fraction() - f).abs() < 0.001);
        }
      }
    }
  }

  #[test]
  fn fixed_playhead_keeps_screen_scale_and_clips_both_ends() {
    let mut v = Viewport::fit(20_000);
    v.set_pin(Some(0));
    assert_eq!((v.start(), v.end(), v.span()), (0, 10_000, 20_000));
    assert_eq!(v.fraction(0), 0.5);
    assert_eq!(v.time(0.2), 0);
    assert_eq!(v.hit(0.2), None);
    assert_eq!(v.hit(0.5), Some(0));
    assert_eq!(v.thumb(800.), (0., 400.));
    v.pan(0.25);
    v.zoom(4., 0.2);
    assert_eq!((v.start(), v.end(), v.time(0.5)), (2500, 7500, 5000));
    v.focus(4900, 8000);
    assert!(v.contains(4900) && v.contains(8000));
    assert_eq!(v.time(0.5), 5000);
    v.pan(4.);
    assert_eq!(v.fraction(20_000), 0.5);
    assert_eq!(v.hit(0.8), None);
    assert_eq!(v.thumb(800.), (650., 150.));
    v.set_pin(None);
    assert_eq!((v.start(), v.end()), (12_500, 20_000));
    assert_eq!(v.fraction(20_000), 1.);
  }

  #[test]
  fn fixed_playhead_inverts_odd_screen_spans_and_large_tape_positions() {
    for duration in [0, 1, 5799, 60_767, u64::MAX] {
      let mut v = Viewport::fit(duration);
      v.zoom(duration as f64 / 1501., 0.);
      for t in [0, duration / 2, duration] {
        v.set_pin(Some(t));
        assert_eq!(v.time(0.), v.start());
        assert_eq!(v.time(1.), v.end());
        assert_eq!(v.fraction(t), 0.5);
        assert_eq!(v.time(0.5), t);
        for ms in v.start()..=v.end() {
          assert_eq!(v.time(v.fraction(ms)), ms);
        }
      }
    }
  }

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
