use super::*;
use std::ops::Range;

fn mix(a: f32, b: f32, t: f32) -> f32 {
  a + (b - a) * t
}
fn lerp<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
  std::array::from_fn(|i| mix(a[i], b[i], t))
}

fn sample<T: Copy, K>(
  base: T,
  keys: &[K],
  at: u64,
  read: impl Fn(&K) -> (u64, T),
  tween: impl Fn(T, T, f32) -> T,
) -> T {
  let n = keys.partition_point(|k| read(k).0 <= at);
  let (start, a) = n
    .checked_sub(1)
    .map(|i| read(&keys[i]))
    .unwrap_or((0, base));
  if let Some(next) = keys.get(n) {
    let (end, b) = read(next);
    tween(a, b, (at - start) as f32 / (end - start) as f32)
  } else {
    a
  }
}

impl Stage {
  /// Visibility switches only. An enabled layer can still be transparent,
  /// behind the camera or outside the picture.
  pub fn all_hidden_at(&self, at: u64) -> bool {
    self.primary.hidden
      && self
        .tracks
        .iter()
        .all(|t| t.hidden || t.at(at).is_none_or(|p| p.surface.hidden))
  }

  pub fn camera_at(&self, at: u64) -> Camera {
    sample(
      self.camera,
      &self.camera_keys,
      at,
      |k| (k.time_ms, k.camera),
      |a, b, t| Camera {
        x: mix(a.x, b.x, t),
        y: mix(a.y, b.y, t),
        z: mix(a.z, b.z, t),
        rotation: lerp(a.rotation, b.rotation, t),
        zoom: mix(a.zoom, b.zoom, t),
        focus_z: mix(a.focus_z, b.focus_z, t),
        aperture: mix(a.aperture, b.aperture, t),
      },
    )
  }

  pub fn entries(&self) -> impl Iterator<Item = &Placement> {
    self.tracks.iter().flat_map(|t| &t.placements)
  }
  pub fn placement_mut(&mut self, id: &str) -> Result<&mut Placement, String> {
    self
      .tracks
      .iter_mut()
      .flat_map(|t| &mut t.placements)
      .find(|p| p.id == id)
      .ok_or_else(|| "Unknown placement.".into())
  }
}

impl Surface {
  // A flat primary is the backdrop. Screen overlays follow all world
  // planes. Stable sorting preserves track order at an equal depth.
  pub fn sort_depth(&self, pose: &Pose, camera: Camera, primary: bool) -> f32 {
    if self.world {
      pose.project(camera, true, 16. / 9.).depth
    } else if primary {
      f32::INFINITY
    } else {
      f32::NEG_INFINITY
    }
  }
  pub fn pose_at(&self, at: u64) -> Pose {
    sample(
      self.pose,
      &self.keys,
      at,
      |k| (k.time_ms, k.pose),
      |a, b, t| Pose {
        x: mix(a.x, b.x, t),
        y: mix(a.y, b.y, t),
        z: mix(a.z, b.z, t),
        width: mix(a.width, b.width, t),
        height: mix(a.height, b.height, t),
        rotation: lerp(a.rotation, b.rotation, t),
        opacity: mix(a.opacity, b.opacity, t),
        exposure: mix(a.exposure, b.exposure, t),
        saturation: mix(a.saturation, b.saturation, t),
        glow: mix(a.glow, b.glow, t),
        blur: mix(a.blur, b.blur, t),
        crop: lerp(a.crop, b.crop, t),
      },
    )
  }
}

impl Track {
  /// Placements are sorted and disjoint. A cut at an exact edge belongs
  /// to the incoming placement. Keep hidden layers available for inspection.
  pub(crate) fn overlapping_indices(&self, span: &Range<u64>) -> Range<usize> {
    if span.is_empty() {
      return 0..0;
    }
    let first = self.placements.partition_point(|p| p.end_ms <= span.start);
    let count = self.placements[first..].partition_point(|p| p.start_ms < span.end);
    first..first + count
  }

  pub(crate) fn overlapping(&self, span: &Range<u64>) -> &[Placement] {
    &self.placements[self.overlapping_indices(span)]
  }

  // Keep the renderer, Program thumbnails and their input list on the
  // same authored visibility and local clock. Occlusion is resolved later.
  pub(crate) fn active_at(&self, at: u64) -> Option<(&Placement, u64, Pose)> {
    if self.hidden {
      return None;
    }
    let p = self.at(at)?;
    let local = p.local(at)?;
    let pose = p.surface.pose_at(local);
    (!p.surface.hidden && pose.opacity > 0.).then_some((p, local, pose))
  }

  pub fn at(&self, time_ms: u64) -> Option<&Placement> {
    let i = self.placements.partition_point(|p| p.end_ms <= time_ms);
    self.placements.get(i).filter(|p| p.start_ms <= time_ms)
  }
}

impl Placement {
  pub fn local(&self, at: u64) -> Option<u64> {
    (self.start_ms..self.end_ms)
      .contains(&at)
      .then(|| at - self.start_ms)
  }
}

impl Playback {
  fn linear_elapsed(&self, local: u64) -> f64 {
    local as f64 * self.rate
  }

  pub(crate) fn reached_end(&self, local: u64, duration: u64) -> bool {
    !self.repeat
      && self.keys.is_empty()
      && self.in_ms as f64 + self.linear_elapsed(local) >= self.out_ms.unwrap_or(duration) as f64
  }

  pub fn source_ms(&self, local: u64, duration: u64) -> f64 {
    let start = self.in_ms as f64;
    let end = self.out_ms.unwrap_or(duration) as f64;
    let elapsed = if self.keys.is_empty() {
      self.linear_elapsed(local)
    } else {
      let i = self.keys.partition_point(|k| k.time_ms <= local);
      let (a, x) = i
        .checked_sub(1)
        .map(|n| (self.keys[n].time_ms, self.keys[n].source_ms as f64))
        .unwrap_or((0, start));
      let value = if let Some(b) = self.keys.get(i) {
        x + (local - a) as f64 / (b.time_ms - a) as f64 * (b.source_ms as f64 - x)
      } else {
        x
      };
      value - start
    };
    if self.repeat {
      start + elapsed.rem_euclid(end - start)
    } else {
      (start + elapsed).clamp(start, end.next_down())
    }
  }
}

fn spin(p: &mut [f32; 3], axis: usize, deg: f32) {
  let (s, c) = deg.to_radians().sin_cos();
  let (i, j) = ((axis + 1) % 3, (axis + 2) % 3);
  (p[i], p[j]) = (p[i] * c - p[j] * s, p[i] * s + p[j] * c);
}

impl Camera {
  /// A position in the same canvas units as Pose. Keep homogeneous coordinates
  /// until after the observer has clipped the line or plane at its near plane.
  pub(crate) fn clip_point(self, point: [f32; 3], aspect: f32) -> [f32; 4] {
    let mut p = [
      (point[0] - self.x) * aspect,
      point[1] - self.y,
      point[2] - self.z,
    ];
    for axis in (0..3).rev() {
      spin(&mut p, axis, -self.rotation[axis]);
    }
    [
      2. * p[0] * self.zoom / aspect,
      -2. * p[1] * self.zoom,
      0.01,
      -p[2],
    ]
  }

  /// Invert the projection even for a corner outside the recorded image.
  pub(crate) fn world_point(self, clip: [f32; 4], aspect: f32) -> [f32; 3] {
    let mut p = [
      clip[0] * aspect / (2. * self.zoom),
      -clip[1] / (2. * self.zoom),
      -clip[3],
    ];
    for (axis, angle) in self.rotation.into_iter().enumerate() {
      spin(&mut p, axis, angle);
    }
    [self.x + p[0] / aspect, self.y + p[1], self.z + p[2]]
  }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Projection {
  /// Homogeneous clip positions in top-left, top-right, bottom-left, bottom-right order.
  pub corners: [[f32; 4]; 4],
  pub depth: f32,
  pub blur: f32,
}

impl Projection {
  /// The same near plane applies to the inspector, socket and compositor.
  pub fn behind_camera(&self) -> bool {
    self.corners.iter().all(|corner| corner[3] < 0.01)
  }
}

impl Pose {
  /// Translate on world X/Y while keeping the point under the cursor.
  /// Its camera depth can differ from the center of a tilted layer.
  pub(crate) fn point_delta(
    &self,
    camera: Camera,
    world: bool,
    from: [f32; 2],
    to: [f32; 2],
  ) -> Option<[f32; 2]> {
    if !from.into_iter().chain(to).all(|v| (0.0..=1.).contains(&v)) {
      return None;
    }
    let aspect = 16. / 9.;
    let depth = self.project(camera, world, aspect).depth_at(from)?;
    let c = if world { camera } else { Camera::default() };
    let ray = |[x, y]: [f32; 2]| {
      let mut v = [(x - 0.5) * aspect / c.zoom, (y - 0.5) / c.zoom, -1.];
      for (axis, angle) in c.rotation.into_iter().enumerate() {
        spin(&mut v, axis, angle);
      }
      v
    };
    // Both rays originate at the camera. Intersect the second ray
    // with the plane through the grabbed point parallel to world XY.
    let a = ray(from);
    let b = ray(to);
    if b[2].abs() < 1e-6 {
      return None;
    }
    let end = depth * (a[2] / b[2]);
    if end < 0.01 || !end.is_finite() {
      return None;
    }
    Some([
      (end * b[0] - depth * a[0]) / aspect,
      end * b[1] - depth * a[1],
    ])
  }

  /// A unit of world depth equals the canvas height. The neutral camera is
  /// one unit in front of the z=0 plane. Preserve W for perspective-correct UVs
  /// and Metal's near-plane clipping, including planes crossing the camera.
  pub fn project(&self, camera: Camera, world: bool, aspect: f32) -> Projection {
    let c = if world { camera } else { Camera::default() };
    let mut center = [
      (self.x - c.x) * aspect,
      self.y - c.y,
      if world { self.z - c.z } else { -1. },
    ];
    for axis in (0..3).rev() {
      spin(&mut center, axis, -c.rotation[axis]);
    }
    let corners = std::array::from_fn(|i| {
      let mut p = [(i % 2) as f32 - 0.5, (i / 2) as f32 - 0.5, 0.];
      p[0] *= self.width * aspect;
      p[1] *= self.height;
      for (axis, angle) in self.rotation.into_iter().enumerate() {
        spin(&mut p, axis, angle);
      }
      for axis in (0..3).rev() {
        spin(&mut p, axis, -c.rotation[axis]);
      }
      [
        2. * (p[0] + center[0]) * c.zoom / aspect,
        -2. * (p[1] + center[1]) * c.zoom,
        0.01,
        -(p[2] + center[2]),
      ]
    });
    let depth = -center[2];
    let focus = (c.z - c.focus_z).max(0.01);
    let defocus = (depth.max(0.01).recip() - focus.recip()).abs() * c.aperture;
    Projection {
      corners,
      depth,
      blur: (self.blur + if world { defocus } else { 0. }).min(64.),
    }
  }
}
