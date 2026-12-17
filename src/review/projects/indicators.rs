//! Show the exact part of each source that survives in a working cut.
//! Counts refer to placements, even when their blue lines overlap.
use super::*;
use crate::review::timeline::Span;
use std::ops::Range;

pub(in crate::review) fn shot_count_label(count: usize) -> String {
  match count {
    0 => "Unused".into(),
    1 => "1 shot".into(),
    n => format!("{n} shots"),
  }
}

// Expand a very short shot inward at the end of a long recording. Coalesce
// at display resolution only, so the Inspector can still list each use.
fn pixels<'a>(
  span: Span,
  width: f32,
  ranges: impl Iterator<Item = &'a Range<u64>>,
) -> Vec<Range<u32>> {
  if span.end <= span.start {
    return Vec::new();
  }
  let width = width.round().max(2.) as u32;
  let duration = u128::from(span.end - span.start);
  // Round outwards once. At an exact pixel boundary a floating point
  // fraction can otherwise steal a pixel from the following gap.
  let scale = |t: u64| u128::from(t.clamp(span.start, span.end) - span.start) * u128::from(width);
  let mut bars = ranges
    .filter_map(|range| {
      if range.is_empty() || range.start >= span.end || range.end <= span.start {
        return None;
      }
      let start = ((scale(range.start) / duration) as u32).min(width - 2);
      let end = scale(range.end).div_ceil(duration) as u32;
      Some(start..end.max(start + 2))
    })
    .collect::<Vec<_>>();
  bars.sort_unstable_by_key(|bar| bar.start);
  bars.dedup_by(|right, left| {
    if right.start > left.end {
      return false;
    }
    left.end = left.end.max(right.end);
    true
  });
  bars
}

pub(in crate::review) fn retained_strip<'a>(
  span: Span,
  width: f32,
  ranges: impl Iterator<Item = &'a Range<u64>>,
) -> Option<Div> {
  let bars = pixels(span, width, ranges);
  (!bars.is_empty()).then(|| {
    div()
      .absolute()
      .top_0()
      .w_full()
      .h(px(4.))
      .overflow_hidden()
      .bg(gpui::rgba(0x0b0c0ebb))
      .children(bars.into_iter().map(|range| {
        div()
          .absolute()
          .top_0()
          .left(px(range.start as f32))
          .w(px(range.len() as f32))
          .h(px(3.))
          .bg(rgb(USED))
      }))
  })
}

pub(in crate::review) fn usage_badge(count: usize) -> Div {
  div()
    .absolute()
    .right(px(2.))
    .top(px(6.))
    .h(px(16.))
    .flex()
    .items_center()
    .gap(px(2.))
    .px(px(3.))
    .rounded(px(2.))
    .bg(gpui::rgba(0x0b1524ec))
    .text_color(rgb(USED))
    .text_size(px(11.))
    .child(Icon::MatchTimeline.glyph(USED).size(px(13.)))
    .when(count > 0, |d| {
      d.child(if count > 999 {
        "999+".into()
      } else {
        count.to_string()
      })
    })
}

pub(in crate::review) fn usage_label(shots: usize, layers: usize) -> String {
  if layers == 0 {
    return shot_count_label(shots);
  }
  let suffix = if layers == 1 { "" } else { "s" };
  let label = format!("{layers} layer{suffix}");
  if shots == 0 {
    label
  } else {
    format!("{} · {label}", shot_count_label(shots))
  }
}

impl ClipUses {
  pub(in crate::review) fn label(&self, clip: &Clip) -> String {
    match self.placements(clip) {
      Some(placements) => usage_label(placements.len(), self.layers(clip).len()),
      None if self.used(clip) => "Used".into(),
      None => "Unused".into(),
    }
  }

  pub(in crate::review) fn thumbnail(&self, clip: &Clip, width: f32, badge: bool) -> Option<Div> {
    if !self.used(clip) {
      return None;
    }
    let placements = self.placements(clip).unwrap_or_default();
    let span = Span {
      start: clip.start_ms,
      end: clip.end_ms,
    };
    Some(
      div()
        .absolute()
        .top_0()
        .w_full()
        .h(px(23.))
        .when(clip.image_sha256.is_none(), |d| {
          d.children(retained_strip(
            span,
            width,
            placements.iter().map(|p| &p.retained),
          ))
        })
        .when(badge, |d| {
          d.child(usage_badge(placements.len() + self.layers(clip).len()))
        }),
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn thumbnail_clips_to_marked_time_and_counts_overlaps_only_once_per_pixel() {
    let span = Span {
      start: 5000,
      end: 15_000,
    };
    let ranges = [
      4000..5000,
      14_999..17_100,
      15000..16000,
      7300..8000,
      4900..5001,
      6500..7400,
      6550..7410,
      10_001..10_002,
    ];
    assert_eq!(
      pixels(span, 100., ranges.iter()),
      [0..2, 15..30, 50..52, 98..100]
    );
    assert!(pixels(span, 80., [100..5000, 15_000..17_000].iter()).is_empty());
  }
}
