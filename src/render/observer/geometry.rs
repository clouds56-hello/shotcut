//! Geometry for the external viewer. Keep coordinates in the same units as
//! the compositor, including the top-left origin and positive Y downwards.
use super::*;
use crate::scene::{Camera, Pose, Projection};

pub(super) const ASPECT: f32 = 16. / 9.;
pub(super) type World = [f32; 3];
pub(super) type Clip = [f32; 4];
pub(super) const GATE: [Clip; 4] = [
  [-1., 1., 0.01, 1.],
  [1., 1., 0.01, 1.],
  [-1., -1., 0.01, 1.],
  [1., -1., 0.01, 1.],
];

/// A flat source is aspect-fitted before its camera crop is applied. Its
/// normalized source coordinates need not coincide with the 16:9 canvas.
pub(super) fn fit(aspect: f64) -> [f32; 2] {
  let ratio = aspect as f32 / ASPECT;
  [ratio.min(1.), ratio.recip().min(1.)]
}

pub(super) fn v1_camera(crop: crate::compositor::Camera, aspect: f64) -> Camera {
  let crop = crop.constrained(aspect);
  let [w, h] = fit(aspect);
  Camera {
    x: 0.5 + (crop.center_x as f32 - 0.5) * w,
    y: 0.5 + (crop.center_y as f32 - 0.5) * h,
    zoom: crop.zoom as f32,
    rotation: [0., 0., -crop.roll_deg as f32],
    ..Default::default()
  }
}

pub(super) fn position(c: Camera) -> World {
  [c.x, c.y, c.z]
}

pub(super) fn gate(camera: Camera, depth: f32) -> [World; 4] {
  GATE.map(|clip| camera.world_point(clip.map(|v| v * depth), ASPECT))
}

pub(in crate::render) struct Space {
  pub taking: Camera,
  pub lens: Lens,
  pub flat: bool,
  pub eye: Camera,
}

impl Space {
  pub(super) fn new(taking: Camera, flat: bool, lens: Lens, orbit: &Orbit) -> Self {
    let eye = orbit.eye(lens);
    Self {
      taking,
      lens,
      flat,
      eye,
    }
  }

  fn screen(&self, mut p: Clip) -> Clip {
    let k = self.lens.zoom
      * if self.lens.perspective == Perspective::Canvas {
        0.73
      } else {
        1.
      };
    p[0] = p[0] * k + self.lens.pan[0] * 2. * p[3];
    p[1] = p[1] * k - self.lens.pan[1] * 2. * p[3];
    p
  }

  /// Front-facing canvas for 2D sources. In a spatial scene the canvas is
  /// an overscan of the taking camera, including planes beyond its edges.
  pub fn point(&self, p: World) -> Clip {
    self.screen(if self.lens.perspective == Perspective::Scene {
      self.eye.clip_point(p, ASPECT)
    } else if self.flat {
      [(p[0] - 0.5) * 2., (0.5 - p[1]) * 2., 0.01, 1.]
    } else {
      self.taking.clip_point(p, ASPECT)
    })
  }

  /// Clip-space layers live on the camera gate. Moving the display plane
  /// along each camera ray preserves its exact framing and perspective.
  fn on_gate(&self, p: Clip, distance: f32) -> Clip {
    if self.lens.perspective == Perspective::Scene {
      let world = self.taking.world_point(p.map(|v| v * distance), ASPECT);
      self.point(world)
    } else if self.flat {
      let [x, y, _] = self.taking.world_point(p, ASPECT);
      let c = self.taking;
      self.screen([
        2. * ((x - c.x) + (c.x - 0.5) * p[3]),
        -2. * ((y - c.y) + (c.y - 0.5) * p[3]),
        0.01,
        p[3],
      ])
    } else {
      self.screen(p)
    }
  }

  pub fn plane(&self, pose: Pose, world: bool, distance: f32) -> Projection {
    let mut projection = pose.project(self.taking, world, ASPECT);
    if self.lens.perspective == Perspective::Scene && world {
      projection = pose.project(self.eye, true, ASPECT);
      // Apparent blur belongs to the taking camera. Keep the object's own blur.
      projection.blur = pose.blur;
      projection.corners = projection.corners.map(|p| self.screen(p));
    } else {
      projection.corners = projection.corners.map(|p| self.on_gate(p, distance));
      if self.lens.perspective == Perspective::Scene {
        projection.depth = (projection.corners[0][3] + projection.corners[3][3]) * 0.5;
      }
    }
    projection
  }

  /// Only the unframed V1 image lives on the source plane. The graded
  /// camera picture is drawn over its recorded area at the same instant.
  pub fn source(&self, aspect: f64) -> Projection {
    let [w, h] = fit(aspect);
    let corners = GATE.map(|v| self.point([0.5 + v[0] * w * 0.5, 0.5 - v[1] * h * 0.5, 0.]));
    Projection {
      depth: (corners[0][3] + corners[3][3]) * 0.5,
      corners,
      blur: 0.,
    }
  }
}

pub(super) fn xy(p: Clip) -> Option<[f32; 2]> {
  (p[3] >= 0.01 && p.iter().all(|v| v.is_finite()))
    .then(|| [0.5 + 0.5 * p[0] / p[3], 0.5 - 0.5 * p[1] / p[3]])
}

/// Clip the wire in homogeneous space so a plane crossing the eye does not
/// invert its guide or send an unbounded tessellation to the window.
pub(super) fn line(a: Clip, b: Clip) -> Option<[[f32; 2]; 2]> {
  let planes = |p: Clip| {
    [
      p[3] - 0.0101,
      p[3] + p[0],
      p[3] - p[0],
      p[3] + p[1],
      p[3] - p[1],
    ]
  };
  let (mut start, mut end) = (0_f32, 1_f32);
  for (x, y) in planes(a).into_iter().zip(planes(b)) {
    if x < 0. && y < 0. {
      return None;
    }
    if x < 0. {
      start = start.max(x / (x - y))
    }
    if y < 0. {
      end = end.min(x / (x - y))
    }
  }
  if start >= end {
    return None;
  }
  let at = |t: f32| xy(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t));
  Some([at(start)?, at(end)?])
}
