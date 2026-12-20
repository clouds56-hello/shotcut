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
  // Project the stored point on the plane, with the same perspective
  // divide and clipping as the picker uses in the opposite direction.
  fn canvas(&self, [u, v]: [f32; 2]) -> Option<[f32; 2]> {
    let [a, b, d, _] = self.corners;
    let at = |i: usize| a[i] + u * (b[i] - a[i]) + v * (d[i] - a[i]);
    let w = at(3);
    if w < 0.01 {
      return None;
    }
    let point = [0.5 + at(0) * 0.5 / w, 0.5 - at(1) * 0.5 / w];
    point
      .iter()
      .all(|t| (0. ..=1.).contains(t))
      .then_some(point)
  }

  fn hit(&self, [x, y]: [f32; 2]) -> Option<([f32; 2], f32)> {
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
    (w >= 0.01 && (0. ..=1.).contains(&u) && (0. ..=1.).contains(&v)).then_some(([u, v], w))
  }

  pub(crate) fn local(&self, point: [f32; 2]) -> Option<[f32; 2]> {
    self.hit(point).map(|(uv, _)| uv)
  }

  pub(super) fn depth_at(&self, point: [f32; 2]) -> Option<f32> {
    self.hit(point).map(|(_, depth)| depth)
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
  fn texture_fit(&self, source: Option<&Source>) -> Fit {
    match source {
      Some(Source::Solid { .. } | Source::Light { .. }) => Fit::Stretch,
      _ => self.fit,
    }
  }

  /// A review point follows a texel under camera, crop and pose changes.
  /// Reject a texel that has left the picture or is masked in this edit.
  pub(crate) fn point_at_uv(
    &self,
    pose: Pose,
    camera: Camera,
    uv: [f32; 2],
    source: Option<&Source>,
    aspect: f32,
  ) -> Option<[f32; 2]> {
    let [left, top, width, height] = pose.sampling(self.texture_fit(source), aspect);
    let local = [(uv[0] - left) / width, (uv[1] - top) / height];
    let point = pose.project(camera, self.world, 16. / 9.).canvas(local)?;
    let back = self.uv_at(pose, camera, point, source, aspect)?;
    ((uv[0] - back[0]).hypot(uv[1] - back[1]) < 0.0001).then_some(point)
  }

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
    if let Some(Source::Solid { color } | Source::Light { color } | Source::Text { color, .. }) =
      source
      && color[3] == 0.
    {
      return None;
    }
    let [left, top, width, height] = pose.sampling(self.texture_fit(source), aspect);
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
  fn a_drag_tracks_the_grabbed_point_at_fixed_world_depth() {
    let camera = Camera {
      zoom: 1.32,
      rotation: [6., -7., 18.],
      x: 0.42,
      y: 0.56,
      ..Default::default()
    };
    let pose = Pose {
      x: 0.46,
      y: 0.52,
      z: 0.15,
      rotation: [25., 38., -12.],
      width: 0.43,
      height: 0.37,
      ..Default::default()
    };
    let aspect = 16. / 9.;
    for world in [true, false] {
      for local in [[0.5, 0.5], [0.3, 0.65], [0.69, 0.22]] {
        let from = pose.project(camera, world, aspect).canvas(local).unwrap();
        for to in [[0.4, 0.74], [0.51, 0.28]] {
          let [dx, dy] = pose.point_delta(camera, world, from, to).unwrap();
          let moved = Pose {
            x: pose.x + dx,
            y: pose.y + dy,
            ..pose
          };
          let mapped = moved.project(camera, world, aspect).canvas(local).unwrap();
          assert!((mapped[0] - to[0]).abs() < 0.00001 && (mapped[1] - to[1]).abs() < 0.00001);
        }
      }
    }
    assert!(
      pose
        .point_delta(camera, true, [0., 0.], [0.3, 0.4])
        .is_none()
    );
    let hidden = Pose { z: 1.9, ..pose };
    assert!(
      hidden
        .point_delta(camera, true, [0.5; 2], [0.3, 0.4])
        .is_none()
    );
    assert!(
      pose
        .point_delta(camera, false, [0.46, 0.52], [-0.2, 0.4])
        .is_none()
    );
  }

  #[test]
  fn attached_points_follow_camera_crop_and_tilt_but_never_cross_masks() {
    let camera = Camera {
      zoom: 1.18,
      x: 0.47,
      rotation: [3., -6., 1.],
      ..Default::default()
    };
    let pose = Pose {
      x: 0.52,
      y: 0.46,
      z: 0.06,
      rotation: [-12., 24., 10.],
      width: 0.7,
      height: 0.55,
      crop: [0.1, 0.2, 0.8, 0.9],
      ..Default::default()
    };
    for fit in [Fit::Cover, Fit::Stretch, Fit::Contain] {
      let mut surface = Surface {
        fit,
        world: true,
        ..Default::default()
      };
      let uv = [0.43, 0.54];
      let point = surface
        .point_at_uv(pose, camera, uv, None, 4. / 3.)
        .unwrap();
      let back = surface.uv_at(pose, camera, point, None, 4. / 3.).unwrap();
      assert!((uv[0] - back[0]).hypot(uv[1] - back[1]) < 0.00001);
      assert!(
        surface
          .point_at_uv(pose, camera, [0.05, 0.53], None, 4. / 3.)
          .is_none()
      );
      surface.mask = Some(Mask {
        invert: true,
        ..Default::default()
      });
      assert!(
        surface
          .point_at_uv(pose, camera, uv, None, 4. / 3.)
          .is_none()
      );
    }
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
