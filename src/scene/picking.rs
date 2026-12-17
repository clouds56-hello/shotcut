//! Invert the same projected plane that Metal draws. Keep homogeneous
//! coordinates until clipping so a corner behind the eye can't flip a pick.
use super::{evaluate::Projection, *};

impl Pose {
  pub fn sampling(&self, fit: Fit, aspect: f32) -> [f32; 4] {
    let [l, t, r, b] = self.crop;
    let mut width = r - l;
    let mut height = b - t;
    let ratio = (self.width * 16. / (self.height * 9.)) / (aspect * width / height);
    match fit {
      Fit::Stretch => {}
      Fit::Contain if ratio > 1. => width *= ratio,
      Fit::Cover if ratio < 1. => width *= ratio,
      _ => height /= ratio,
    }
    [(l + r - width) * 0.5, (t + b - height) * 0.5, width, height]
  }
}

impl Projection {
  fn local(&self, [x, y]: [f32; 2]) -> Option<[f32; 2]> {
    let [origin, right, down, _] = self.corners;
    let axis = |i: usize, target: f32| {
      let distance = |p: [f32; 4]| p[i] - target * p[3];
      let start = distance(origin);
      (distance(right) - start, distance(down) - start, -start)
    };
    let (a, b, x) = axis(0, 2. * x - 1.);
    let (c, d, y) = axis(1, 1. - 2. * y);
    let det = a * d - b * c;
    if det.abs() < 1e-9 {
      return None;
    }
    let u = (x * d - b * y) / det;
    let v = (a * y - c * x) / det;
    let w = origin[3] + u * (right[3] - origin[3]) + v * (down[3] - origin[3]);
    (w >= 0.01 && (0. ..=1.).contains(&u) && (0. ..=1.).contains(&v)).then_some([u, v])
  }

  /// Clip the selected plane to the visible canvas, including the near
  /// plane. This is a framing outline, independent of the texture's alpha.
  pub fn outline(&self) -> Vec<[f32; 2]> {
    let mut polygon = [0, 1, 3, 2].map(|i| self.corners[i]).to_vec();
    let edges: [fn([f32; 4]) -> f32; 5] = [
      |p| p[3] - 0.01,
      |p| p[3] + p[0],
      |p| p[3] - p[0],
      |p| p[3] + p[1],
      |p| p[3] - p[1],
    ];
    for distance in edges {
      let Some(mut a) = polygon.last().copied() else {
        break;
      };
      for b in std::mem::take(&mut polygon) {
        let (da, db) = (distance(a), distance(b));
        if (da >= 0.) != (db >= 0.) {
          let t = da / (da - db);
          polygon.push(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t));
        }
        if db >= 0. {
          polygon.push(b)
        }
        a = b;
      }
    }
    polygon
      .into_iter()
      .map(|[x, y, _, w]| {
        [
          (0.5 + x * 0.5 / w).clamp(0., 1.),
          (0.5 - y * 0.5 / w).clamp(0., 1.),
        ]
      })
      .collect()
  }
}

impl Surface {
  /// Coverage before texture lookup, matching plane_fragment. Source
  /// alpha and the texture aspect belong to the decoded monitor frame.
  pub fn uv_at(
    &self,
    pose: Pose,
    camera: Camera,
    point: [f32; 2],
    source: Option<&Source>,
    aspect: f32,
  ) -> Option<[f32; 2]> {
    if self.hidden || pose.opacity <= 0. {
      return None;
    }
    let [u, v] = pose.project(camera, self.world, 16. / 9.).local(point)?;
    if let Some(m) = self.mask {
      let [l, t, r, b] = m.rect;
      let x = ((u - l) / (r - l) * 2. - 1.).abs();
      let y = ((v - t) / (b - t) * 2. - 1.).abs();
      let d = if m.shape == Shape::Ellipse {
        x.hypot(y)
      } else {
        x.max(y)
      };
      if if m.invert {
        d <= 1. - m.feather.max(0.0001)
      } else {
        d >= 1.
      } {
        return None;
      }
    }
    let fit = match source {
      Some(Source::Solid { color } | Source::Light { color }) => {
        if color[3] == 0. {
          return None;
        }
        Fit::Stretch
      }
      Some(Source::Text { color, .. }) if color[3] == 0. => return None,
      _ => self.fit,
    };
    let [left, top, width, height] = pose.sampling(fit, aspect);
    let (x, y) = (left + u * width, top + v * height);
    let [l, t, r, b] = pose.crop;
    if !(l..=r).contains(&x)
      || !(t..=b).contains(&y)
      || (matches!(source, Some(Source::Light { .. })) && (x - 0.5).hypot(y - 0.5) >= 0.5)
    {
      return None;
    }
    Some([x, y])
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn tilted_plane_recovers_its_texture_coordinates_and_clips_at_eye() {
    let c = Camera {
      rotation: [2., -4., 8.],
      ..Default::default()
    };
    let p = Pose {
      rotation: [10., 56., -13.],
      ..Default::default()
    };
    let plane = p.project(c, true, 16. / 9.);
    let [a, b, d, _] = plane.corners;
    let at = |i: usize| a[i] + 0.65 * (b[i] - a[i]) + 0.27 * (d[i] - a[i]);
    let uv = plane
      .local([0.5 + at(0) / at(3) * 0.5, 0.5 - at(1) / at(3) * 0.5])
      .unwrap();
    assert!((uv[0] - 0.65).abs() < 1e-5 && (uv[1] - 0.27).abs() < 1e-5);
    let crossing = Pose { z: 0.82, ..p }.project(Camera::default(), true, 16. / 9.);
    assert!(crossing.corners.iter().any(|p| p[3] < 0.));
    let outline = crossing.outline();
    assert!(outline.len() >= 3 && outline.iter().flatten().all(|v| (0. ..=1.).contains(v)));
    let behind = Pose { z: 2., ..p }.project(c, true, 16. / 9.);
    assert!(behind.outline().is_empty() && behind.local([0.5; 2]).is_none());
  }

  #[test]
  fn letterbox_crop_inverted_mask_and_radial_light_have_holes() {
    let mut s = Surface {
      fit: Fit::Contain,
      ..Default::default()
    };
    let c = Camera::default();
    let test = |s: &Surface, x, y| s.uv_at(s.pose, c, [x, y], None, 1.);
    assert!(test(&s, 0.01, 0.5).is_none());
    s.fit = Fit::Stretch;
    s.pose.crop = [0.2, 0.1, 0.6, 0.9];
    let [x, y] = test(&s, 0.5, 0.5).unwrap();
    assert!((x - 0.4).abs() < 1e-5 && (y - 0.5).abs() < 1e-5);
    let mask = Mask {
      shape: Shape::Ellipse,
      ..Default::default()
    };
    s.mask = Some(mask);
    assert!(test(&s, 0.1, 0.1).is_none());
    s.mask = Some(Mask {
      invert: true,
      feather: 0.3,
      ..mask
    });
    assert!(test(&s, 0.5, 0.5).is_none());
    assert!(test(&s, 0.9, 0.5).is_some());
    let light = Source::Light { color: [1.; 4] };
    let s = Surface::default();
    assert!(s.uv_at(s.pose, c, [0.01, 0.01], Some(&light), 1.).is_none());
  }
}
