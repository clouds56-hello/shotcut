//! Pick one pivot and framing volume for an entire shot. The viewing
//! distance depends on the observer direction, never on the current frame.
use super::{
  Camera, Lens, Stage,
  geometry::{ASPECT, World, gate, position},
};
use crate::scene::Surface;
use std::ops::Range;

#[derive(Debug)]
pub(super) struct Orbit {
  pivot: World,
  distance: f32,
  volume: Box<[World]>,
}

impl Default for Orbit {
  fn default() -> Self {
    Self {
      pivot: [0.5, 0.5, 0.38],
      distance: 3.5,
      volume: Box::default(),
    }
  }
}

fn basis(lens: Lens) -> Camera {
  Camera {
    rotation: [lens.pitch_deg, lens.yaw_deg, 0.],
    zoom: 1.52,
    ..Default::default()
  }
}

fn plane(points: &mut Vec<World>, surface: &Surface, span: Range<u64>) {
  if surface.hidden || !surface.world || span.is_empty() {
    return;
  }
  let neutral = Camera::default();
  let mut include = |pose: crate::scene::Pose| {
    let corners = pose.project(neutral, true, ASPECT).corners;
    points.extend(corners.map(|p| neutral.world_point(p, ASPECT)));
  };
  include(surface.pose_at(span.start));
  if surface.keys.is_empty() {
    return;
  }
  include(surface.pose_at(span.end - 1));
  let keys = &surface.keys;
  let first = keys.partition_point(|k| k.time_ms < span.start);
  let last = keys.partition_point(|k| k.time_ms < span.end);
  for k in keys[first..last]
    .iter()
    .step_by((last - first).div_ceil(64).max(1))
  {
    include(k.pose)
  }
  // A turning sheet can reach farther at an intermediate angle than at
  // either key. Sample the motion as well as its authored endpoints.
  for n in 1..8 {
    include(surface.pose_at(span.start + (span.end - span.start - 1) * n / 8))
  }
}

impl Orbit {
  pub(super) fn for_shot(stage: &Stage, span: Range<u64>, path: &[Camera]) -> Self {
    let mut points = Vec::new();
    plane(&mut points, &stage.primary, span.clone());
    for track in &stage.tracks {
      if track.hidden {
        continue;
      }
      for p in track.overlapping(&span) {
        let local = span.start.saturating_sub(p.start_ms)..span.end.min(p.end_ms) - p.start_ms;
        plane(&mut points, &p.surface, local);
      }
    }
    if points.is_empty()
      && path
        .iter()
        .all(|c| c.z == 1. && c.rotation[..2] == [0., 0.])
    {
      // The neutral source canvas must remain fixed across changes of crop.
      return Self::default();
    }
    for &camera in path {
      points.push(position(camera));
      points.push(camera.world_point([0., 0., 0., -0.2], ASPECT));
      points.extend(gate(camera, 1.));
      if camera.aperture > 0. && camera.z > camera.focus_z {
        points.extend(gate(camera, camera.z - camera.focus_z));
      }
    }
    Self::fit(points)
  }

  fn fit(points: Vec<World>) -> Self {
    let origin = basis(Lens::default());
    let mut min = [f32::INFINITY; 4];
    let mut max = [f32::NEG_INFINITY; 4];
    for &point in &points {
      let p = origin.clip_point(point, ASPECT);
      for i in [0, 1, 3] {
        min[i] = min[i].min(p[i]);
        max[i] = max[i].max(p[i]);
      }
    }
    let pivot = origin.world_point(
      [
        (min[0] + max[0]) * 0.5,
        (min[1] + max[1]) * 0.5,
        0.,
        (min[3] + max[3]) * 0.5,
      ],
      ASPECT,
    );
    let [x, y, z] = pivot;
    let mut distance = 2.75_f32;
    for &point in &points {
      let offset = [(point[0] - x) * ASPECT, point[1] - y, point[2] - z];
      let radius = offset.into_iter().map(|v| v * v).sum::<f32>().sqrt();
      distance = distance.max(radius + 0.25);
    }
    Self {
      pivot,
      distance,
      volume: points.into_boxed_slice(),
    }
  }

  pub(super) fn eye(&self, lens: Lens) -> Camera {
    let [x, y, z] = self.pivot;
    let center = Camera {
      x,
      y,
      z,
      ..basis(lens)
    };
    // Backing up by D adds D to homogeneous W. An elongated set viewed
    // from above can exceed the default oblique framing. Fit *before*
    // applying the user's pan and zoom and leave space for the guide bar.
    // Project the basis once instead of rotating every sample every frame.
    let origin = Camera {
      x: 0.,
      y: 0.,
      z: 0.,
      ..center
    };
    let basis: [[f32; 3]; 3] = std::array::from_fn(|i| {
      let mut unit = [0.; 3];
      unit[i] = 1.;
      let v = origin.clip_point(unit, ASPECT);
      [v[0], v[1], v[3]]
    });
    let distance = self.volume.iter().fold(self.distance, |d, p| {
      let [u, v, depth]: [f32; 3] = std::array::from_fn(|i| {
        (p[0] - x) * basis[0][i] + (p[1] - y) * basis[1][i] + (p[2] - z) * basis[2][i]
      });
      d.max((u.abs() / 0.86).max(v.abs() / 0.76) - depth)
    });
    let [x, y, z] = center.world_point([0., 0., 0., -distance], ASPECT);
    Camera { x, y, z, ..center }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn tall_world_and_a_camera_traveling_through_it_share_a_fixed_viewpoint() {
    let mut stage = Stage::default();
    stage.primary.world = true;
    stage.primary.pose.height = 7.;
    stage.primary.pose.z = -4.;
    let start = Camera::default();
    let end = Camera { z: -3.5, ..start };
    let orbit = Orbit::for_shot(&stage, 100..1100, &[start, end]);
    let mut points = Vec::new();
    plane(&mut points, &stage.primary, 100..1100);
    points.extend([position(start), position(end)]);
    points.extend(gate(start, 1.));
    points.extend(gate(end, 1.));
    for (yaw_deg, pitch_deg) in [(38., 22.), (0., 89.), (90., 0.), (-60., -50.), (0., 0.)] {
      let eye = orbit.eye(Lens {
        yaw_deg,
        pitch_deg,
        ..Default::default()
      });
      for &p in &points {
        let [x, y, _, w] = eye.clip_point(p, ASPECT);
        assert!(w > 0. && x.abs() / w < 0.861 && y.abs() / w < 0.761);
      }
    }
    let shifted = orbit.eye(Lens {
      pan: [0.1, 0.2],
      zoom: 2.,
      ..Default::default()
    });
    assert_eq!(shifted, orbit.eye(Lens::default()));
  }
}
