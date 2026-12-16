//! V1 and A1 handles move in output time, even on a retimed placement.
use crate::fades::{FadeEdge, FadeEnvelope};
use std::ops::Range;

/// A grip parked at the dominant edge of a dissolve can be displaced.
/// Apply the pointer delta to the true handle position.
pub(super) fn slide(
  span: FadeEnvelope,
  edge: FadeEdge,
  playhead: Option<u64>,
  ms_per_pixel: f64,
  dx: f32,
  free: bool,
) -> (u64, bool) {
  if dx.abs() < 1. {
    return (span.duration(edge), false);
  }
  let (lo, hi) = span.limits(edge);
  let anchor = span.time(edge);
  let time = (anchor as f64 + f64::from(dx) * ms_per_pixel)
    .round()
    .clamp(lo as f64, hi as f64) as u64;
  let near = (ms_per_pixel * 6.).min(350.);
  let snap = playhead.filter(|&at| {
    !free && (lo..=hi).contains(&at) && time.abs_diff(at) as f64 <= near && time > lo && time < hi
  });
  (
    span
      .duration_at(edge, snap.unwrap_or(time))
      .expect("Clamped fade position"),
    snap.is_some(),
  )
}

/// Keep the two hit targets separate even when both fades meet. A
/// viewport edge is never a new clip boundary.
pub(super) fn grips(
  span: FadeEnvelope,
  dominant: Range<u64>,
  visible: Range<u64>,
  width: f32,
) -> [Option<Range<f32>>; 2] {
  if width < 16. || visible.is_empty() {
    return [None, None];
  }
  let grip = (width / 2.).min(12.);
  let time = |e| span.time(e).clamp(dominant.start, dominant.end);
  let x = |e| {
    let ms = time(e).clamp(visible.start, visible.end);
    ((ms - visible.start) as f64 / (visible.end - visible.start) as f64) as f32 * width
  };
  let split = ((x(FadeEdge::In) + x(FadeEdge::Out)) / 2.).clamp(grip, width - grip);
  [FadeEdge::In, FadeEdge::Out].map(|edge| {
    if !(visible.start..=visible.end).contains(&time(edge)) {
      return None;
    }
    let start = x(edge) - grip / 2.;
    let left = match edge {
      FadeEdge::In => start.clamp(0., split - grip),
      FadeEdge::Out => start.clamp(split, width - grip),
    };
    Some(left..left + grip)
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn video_fades_keep_separate_handles_and_respect_viewport_and_overlap() {
    let meet = FadeEnvelope::new(0, 1000, 500, 500);
    assert_eq!(
      grips(meet, 0..1000, 0..1000, 16.),
      [Some(0.0..8.), Some(8.0..16.)]
    );
    assert_eq!(grips(meet, 0..1000, 0..400, 100.), [None, None]);
    let clipped = FadeEnvelope::new(0, 1000, 50, 200);
    assert_eq!(
      grips(clipped, 100..900, 100..900, 80.),
      [Some(0.0..12.), Some(64.0..76.)]
    );
    assert_eq!(
      grips(clipped, 100..900, 200..900, 70.),
      [None, Some(54.0..66.)]
    );
    assert_eq!(
      slide(clipped, FadeEdge::In, Some(210), 10., 15., false),
      (210, true)
    );
    assert_eq!(
      slide(clipped, FadeEdge::In, Some(210), 10., 15., true),
      (200, false)
    );
  }
}
