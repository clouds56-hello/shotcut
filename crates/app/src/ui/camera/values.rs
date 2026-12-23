//! Place numeric camera values in the open part of a magnified Camera
//! lane. Keep the line and the actual diamond free of text.
use super::*;
use std::ops::Range;

pub(super) struct Marker {
  pub x: f32,
  pub y: f32,
  /// A group has several values and uses its cycling tooltip instead.
  pub value: Option<f64>,
}

pub(super) struct Labels<'a> {
  pub points: &'a [(f32, f32)],
  pub subject: &'a [(f32, f32)],
  pub cues: &'a [(f32, f32)],
  pub keys: &'a [Marker],
  pub visible: Range<f32>,
  pub height: f32,
  pub playhead: f32,
}

impl Labels<'_> {
  /// Prefer the right of a diamond. Flip near the end of a shot, or if
  /// that side would run into the playhead. Clip against both clocks at a join.
  pub fn draw(&self, row: CameraRow) -> Vec<Div> {
    let mut labels = Vec::new();
    let mut reserved = self.visible.start + 3.;
    let mut previous = None;
    for (i, key) in self.keys.iter().enumerate() {
      let Some(value) = key.value else {
        continue;
      };
      if !self.visible.contains(&key.x) {
        continue;
      }
      let value = row.format(value);
      // A pan or focus pull may have dozens of camera keys while
      // magnification stays fixed. Keep a label only when the displayed
      // value changes. Failed placements never consume the next label.
      if previous.as_ref() == Some(&value) {
        continue;
      }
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
      previous = Some(value.clone());
      labels.push(
        mono(value, row.label_color, 10.)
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
    fn nearby<'a>(points: &'a [(f32, f32)], span: &Range<f32>) -> &'a [(f32, f32)] {
      let first = points
        .partition_point(|p| p.0 < span.start)
        .saturating_sub(1);
      let last = (points.partition_point(|p| p.0 <= span.end) + 1).min(points.len());
      &points[first..last]
    }
    if self
      .cues
      .iter()
      .any(|(x, _)| (span.start - 7. ..span.end + 7.).contains(x))
    {
      return None;
    }
    let mut line = nearby(self.points, &span)
      .iter()
      .chain(nearby(self.subject, &span));
    let above = line.clone().all(|p| p.1 >= 15.).then_some(2.);
    let below = line
      .all(|p| p.1 <= self.height - 16.)
      .then_some(self.height - 14.);
    if y > self.height * 0.5 {
      above.or(below)
    } else {
      below.or(above)
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_plateau_gets_one_readable_label_inside_the_viewport() {
    let keys = [1., 1.001, 1., 1.24, 1.]
      .into_iter()
      .enumerate()
      .map(|(i, value)| Marker {
        x: 16. + 100. * i as f32,
        y: 18.,
        value: Some(value),
      })
      .collect::<Vec<_>>();
    let mut labels = Labels {
      points: &[(0., 18.), (500., 18.)],
      subject: &[],
      cues: &[],
      keys: &keys,
      visible: 0. ..500.,
      height: 38.,
      playhead: -10.,
    };
    assert_eq!(labels.draw(ZOOM).len(), 3);
    // The first key is clipped and its neighbor has no room on
    // either side. The remaining value must still be shown.
    labels.visible = 105. ..300.;
    labels.playhead = 130.;
    assert_eq!(labels.draw(ZOOM).len(), 1);
    labels.visible.end = 194.;
    assert!(labels.draw(ZOOM).is_empty());
  }
}
