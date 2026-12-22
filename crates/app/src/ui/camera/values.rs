//! Place numeric zoom values in the open part of a magnified Camera
//! lane. Keep the line and the actual diamond free of text.
use super::*;
use std::ops::Range;

pub(super) struct Marker {
  pub x: f32,
  pub y: f32,
  /// A group has several values and uses its cycling tooltip instead.
  pub zoom: Option<f64>,
}

pub(super) struct Labels<'a> {
  pub points: &'a [(f32, f32)],
  pub keys: &'a [Marker],
  pub visible: Range<f32>,
  pub height: f32,
  pub playhead: f32,
}

impl Labels<'_> {
  /// Prefer the right of a diamond. Flip near the end of a shot, or if
  /// that side would run into the playhead. Clip against both clocks at a join.
  pub fn draw(&self) -> Vec<Div> {
    let mut labels = Vec::new();
    let mut reserved = self.visible.start + 3.;
    for (i, key) in self.keys.iter().enumerate() {
      let Some(zoom) = key.zoom else {
        continue;
      };
      if !self.visible.contains(&key.x) {
        continue;
      }
      let value = zoom_label(zoom);
      let width = value.chars().count() as f32 * 6.2 + 2.;
      let left = if i > 0 {
        reserved.max(self.keys[i - 1].x + 6.)
      } else {
        reserved
      };
      let mut right = self.visible.end - 3.;
      if let Some(next) = self.keys.get(i + 1) {
        right = right.min(next.x - 6.);
      }
      let Some((x, y)) = [key.x + 6., key.x - width - 6.].into_iter().find_map(|x| {
        if x < left || x + width > right || (x - 2. ..x + width + 2.).contains(&self.playhead) {
          return None;
        }
        self.free_y(x..x + width, key.y).map(|y| (x, y))
      }) else {
        continue;
      };
      labels.push(
        mono(value, 0xabdad4, 10.)
          .absolute()
          .top(px(y))
          .left(px(x))
          .w(px(width))
          .line_height(px(11.)),
      );
      reserved = x + width + 8.;
    }
    labels
  }

  fn free_y(&self, span: Range<f32>, y: f32) -> Option<f32> {
    let first = self
      .points
      .partition_point(|p| p.0 < span.start)
      .saturating_sub(1);
    let last = (self.points.partition_point(|p| p.0 <= span.end) + 1).min(self.points.len());
    let line = &self.points[first..last];
    let above = line.iter().all(|p| p.1 >= 15.).then_some(2.);
    let below = line
      .iter()
      .all(|p| p.1 <= self.height - 16.)
      .then_some(self.height - 14.);
    if y > self.height * 0.5 {
      above.or(below)
    } else {
      below.or(above)
    }
  }
}
