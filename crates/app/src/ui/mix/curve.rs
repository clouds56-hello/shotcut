//! Keep key navigation and the drawing on the placement clock. Keys cut
//! away by a trim still interpolate the first and last visible samples.
use super::*;
use crate::ui::monitor::{path, pos};
use review_core::{Easing, Key};
use review_media::SAMPLE_RATE;

pub(super) struct Curve<'a> {
  start: Time,
  end: Time,
  region: &'a SoundRegion,
}

impl<'a> Curve<'a> {
  pub fn new(region: &'a SoundRegion) -> Self {
    let start = region.curve_start();
    let end = start.sample_plus(region.span.duration).unwrap_or(start);
    Self { start, end, region }
  }

  pub fn visible(&self) -> &[Key] {
    let keys = &self.region.envelope.keys;
    let from = keys.partition_point(|k| k.at < self.start);
    let until = keys.partition_point(|k| k.at <= self.end);
    &keys[from..until]
  }

  /// Endpoint keys are useful for fade-outs. Cue the final playable
  /// sample instead of seeking into the following placement.
  pub fn cue(&self, time: Time) -> Option<Time> {
    if time < self.start || time > self.end {
      return None;
    }
    let span = self.region.span;
    if time == self.end {
      let stop = span.end().ok()?.units_ceil(SAMPLE_RATE).ok()?;
      return Some(
        Time::new(stop.saturating_sub(1), SAMPLE_RATE)
          .ok()?
          .max(span.start),
      );
    }
    span
      .start
      .boundary_plus(time.boundary_since(self.start).ok()?)
      .ok()
  }

  pub fn adjacent(&self, at: Time, forward: bool) -> Option<Time> {
    let times = self.visible();
    let i = times.partition_point(|k| {
      self
        .cue(k.at)
        .is_some_and(|t| if forward { t <= at } else { t < at })
    });
    let index = if forward { i } else { i.checked_sub(1)? };
    self.cue(times.get(index)?.at)
  }

  pub fn graph(&self, marker: Option<Time>, color: u32) -> impl IntoElement + use<> {
    let keys = &self.region.envelope.keys;
    let mut line = Vec::new();
    let mut points = Vec::new();
    let width = self.region.span.duration.as_seconds();
    let x = |at: Time| {
      (at.sample_since(self.start).unwrap_or_default().as_seconds() / width).clamp(0., 1.) as f32
    };
    let value = |at| self.region.envelope.sample(at) as f32;
    let mark = marker.map(|t| (t.as_seconds() / width) as f32);
    let mut peak = value(self.start).max(1.);
    line.push([0., value(self.start)]);
    let first = keys.partition_point(|k| k.at < self.start);
    let last = keys.partition_point(|k| k.at <= self.end);
    for pair in keys[first.saturating_sub(1)..(last + 1).min(keys.len())].windows(2) {
      let (a, b) = (pair[0], pair[1]);
      let left = a.at.max(self.start);
      let right = b.at.min(self.end);
      if right <= left {
        continue;
      }
      if a.at >= self.start {
        line.push([x(a.at), a.value as f32]);
      }
      if matches!(a.easing, Easing::Smooth | Easing::Monotone) {
        let t = right.sample_since(left).unwrap_or_default();
        for i in 1..20 {
          if let Ok(at) = t.portion(i, 20).and_then(|part| left.sample_plus(part)) {
            line.push([x(at), value(at)]);
          }
        }
      } else if a.easing == Easing::Hold {
        line.push([x(right), a.value as f32]);
      }
      line.push([x(right), value(right)]);
    }
    for k in &keys[first..last] {
      points.push([x(k.at), k.value as f32]);
      peak = peak.max(k.value as f32);
    }
    peak = peak.max(value(self.end));
    line.push([1., value(self.end)]);
    canvas(
      |_, _, _| (),
      move |rect, _, w, _| {
        let y = |level: f32| 0.88 - 0.76 * level / peak;
        path(w, rect, [([0., y(1.)], [1., y(1.)])], 0xffffff38, 1.);
        let mut pen = PathBuilder::stroke(px(1.5));
        for (i, [x, v]) in line.iter().copied().enumerate() {
          let p = pos(rect, [x, y(v)]);
          if i == 0 {
            pen.move_to(p);
          } else {
            pen.line_to(p);
          }
        }
        if let Ok(stroke) = pen.build() {
          w.paint_path(stroke, rgb(color));
        }
        for [x, v] in points {
          let p = pos(rect, [x, y(v)]);
          w.paint_quad(fill(
            Bounds::new(p - point(px(2.), px(2.)), size(px(4.), px(4.))),
            rgb(color),
          ));
        }
        if let Some(x) = mark {
          path(w, rect, [([x, 0.], [x, 1.])], (RED << 8) | 0xff, 1.5);
        }
      },
    )
    .size_full()
  }
}
