//! Orthographic inspection of the authored planes and the taking camera.
//! Coordinates shared by GPU quads and review-only overlays use the same map.
use crate::graph::Quad;
use anyhow::{Result, ensure};
use review_core::{Id, LinkKind, Picture, Projection, Size, Transform};

pub type Point = [f32; 2];
pub type Outline = [Point; 4];

#[derive(Clone, Copy, Debug)]
pub struct Observer {
  pub yaw: f64,
  pub pitch: f64,
  pub zoom: f64,
  /// Optional inspection center in scene units. Never changes the taking lens.
  pub focus: Option<Transform>,
}

impl Default for Observer {
  fn default() -> Self {
    Self {
      yaw: 33.,
      pitch: 12.,
      zoom: 1.,
      focus: None,
    }
  }
}

/// Normalized top-left coordinates. In parallel projection the rear
/// rectangle illustrates the beam. Perspective rays meet at the eye.
#[derive(Clone, Debug)]
pub struct Guides {
  pub eye: Point,
  pub gate: Outline,
  pub rear: Option<Outline>,
  /// Intersection of the camera frustum with the current focal plane.
  pub focal_plane: Option<Outline>,
  pub planes: Vec<Outline>,
  pub target: Option<Point>,
  pub links: Vec<GuideLink>,
  pub layers: Vec<GuideLayer>,
}

#[derive(Clone, Debug)]
pub struct GuideLayer {
  pub scene: Id,
  pub layer: Id,
  pub outline: Outline,
}

#[derive(Clone, Debug)]
pub struct GuideLink {
  pub scene: Id,
  pub layer: Id,
  pub kind: LinkKind,
  pub from: Point,
  pub to: Point,
}

#[derive(Clone, Copy)]
pub(crate) struct Orbit {
  right: [f64; 3],
  down: [f64; 3],
  origin: [f64; 2],
  scale: [f64; 2],
}

fn dot(v: [f64; 3], axis: [f64; 3]) -> f64 {
  v.into_iter().zip(axis).map(|(x, y)| x * y).sum()
}

impl Orbit {
  pub(crate) fn new(p: &Picture, target: Size, pose: Observer) -> Result<(Self, Guides)> {
    ensure!(
      pose.yaw.abs() <= 85. && pose.pitch.abs() <= 80. && (0.1..=8.).contains(&pose.zoom),
      "observer outside supported range"
    );
    ensure!(
      target.width > 0 && target.height > 0,
      "empty observer surface"
    );
    let cam = p.camera;
    let (sy, cy) = pose.yaw.to_radians().sin_cos();
    let (sp, cp) = pose.pitch.to_radians().sin_cos();
    let mut map = Self {
      right: [cy, 0., sy],
      down: [sy * sp, cp, -cy * sp],
      origin: [0.; 2],
      scale: [1.; 2],
    };
    let size = p.content.size();
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    let (sw, sh) = (f64::from(p.size.width), f64::from(p.size.height));
    let fit = cam.fit(size, p.size);
    let (s, c) = cam.roll.to_radians().sin_cos();
    let depth = match cam.projection {
      Projection::Perspective { distance } => distance,
      // Orthographic rays have no finite eye. A short section of the
      // parallel beam suffices to describe the direction and the gate.
      Projection::Orthographic => w.max(h) * 0.88,
    };
    let corners = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]];
    let gate = corners.map(|[a, b]| {
      let (x, y) = (sw * a * 0.5 / fit, sh * b * 0.5 / fit);
      [cam.x + x * c - y * s, cam.y + x * s + y * c, 0.]
    });
    let rear = matches!(cam.projection, Projection::Orthographic)
      .then(|| gate.map(|[x, y, _]| [x, y, depth]));
    let eye = [cam.x, cam.y, depth];
    let focal_plane = cam.lens.map(|lens| {
      let t = lens.focus_distance / depth;
      gate.map(|corner| std::array::from_fn(|i| eye[i] + (corner[i] - eye[i]) * t))
    });
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for position in corners
      .map(|[x, y]| [x * w * 0.6, y * h * 0.6, 0.])
      .into_iter()
      .chain(gate)
      .chain(rear.into_iter().flatten())
      .chain([eye])
      .chain(p.target)
    {
      let xy = map.raw(position);
      for i in 0..2 {
        min[i] = min[i].min(xy[i]);
        max[i] = max[i].max(xy[i]);
      }
    }
    let (tw, th) = (f64::from(target.width), f64::from(target.height));
    let scale = if let Some(part) = pose.focus {
      let extent = part.width.hypot(part.height);
      ensure!(
        extent.is_finite()
          && extent > 0.
          && [part.x, part.y, part.z].into_iter().all(f64::is_finite),
        "invalid observer focus"
      );
      map.origin = map.raw([part.x, part.y, part.z]);
      // Estimate from the unrotated diagonal to avoid breathing while a limb turns.
      tw.min(th) * 0.48 / extent.max(w.min(h) * 0.025)
    } else {
      map.origin = std::array::from_fn(|i| (min[i] + max[i]) * 0.5);
      (tw / (max[0] - min[0])).min(th / (max[1] - min[1])) * 0.82
    } * pose.zoom;
    map.scale = [scale / tw, scale / th];
    let guides = Guides {
      eye: map.point(eye),
      gate: gate.map(|v| map.point(v)),
      rear: rear.map(|r| r.map(|v| map.point(v))),
      focal_plane: focal_plane.map(|r| r.map(|v| map.point(v))),
      planes: vec![],
      target: p.target.map(|at| map.point(at)),
      links: vec![],
      layers: vec![],
    };
    Ok((map, guides))
  }

  fn raw(&self, v: [f64; 3]) -> [f64; 2] {
    [dot(v, self.right), dot(v, self.down)]
  }

  pub(crate) fn point(&self, v: [f64; 3]) -> Point {
    let xy = self.raw(v);
    std::array::from_fn(|i| (0.5 + (xy[i] - self.origin[i]) * self.scale[i]) as f32)
  }

  pub(crate) fn quad(
    &self,
    center: [f64; 2],
    z: f64,
    x: [f64; 2],
    y: [f64; 2],
    opacity: f64,
  ) -> Quad {
    let [u, v] = self.point([center[0], center[1], z]);
    let axis = |[x, y]: [f64; 2]| {
      let [u, v] = self.raw([x, y, 0.]);
      [
        (2. * u * self.scale[0]) as f32,
        (-2. * v * self.scale[1]) as f32,
      ]
    };
    Quad {
      center: [u * 2. - 1., 1. - v * 2.],
      x: axis(x),
      y: axis(y),
      opacity: opacity as f32,
    }
  }
}

impl Quad {
  pub(crate) fn outline(&self) -> Outline {
    [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]].map(|[x, y]| {
      [
        (1. + self.center[0] + self.x[0] * x + self.y[0] * y) * 0.5,
        (1. - self.center[1] - self.x[1] * x - self.y[1] * y) * 0.5,
      ]
    })
  }
}
