//! Orthographic inspection of the authored planes and the taking camera.
//! Coordinates shared by GPU quads and review-only overlays use the same map.
use crate::graph::Quad;
use anyhow::{Result, ensure};
use review_core::{Id, LinkKind, Picture, Projection, Size, Transform};

mod artwork;
mod coordinates;
mod framing;
pub(crate) mod picking;
mod stack;
use framing::CameraShape;
pub use framing::Overview;
pub use picking::LayerHit;
pub(crate) use stack::Stack;

pub type Point = [f32; 2];
pub type Outline = [Point; 4];

#[derive(Clone, Copy, Debug)]
pub struct Observer {
  pub yaw: f64,
  pub pitch: f64,
  pub zoom: f64,
  /// Temporary spacing for flat root layers, from 0 (closed) to 2.
  pub spread: f32,
  /// Optional inspection center in scene units. Never changes the taking lens.
  pub focus: Option<Transform>,
  /// Projected coverage of one motion path, shared by all of its frames.
  pub overview: Option<Overview>,
  /// A source asset has no filmed viewpoint.
  pub include_camera: bool,
}

impl Default for Observer {
  fn default() -> Self {
    Self {
      yaw: -33.,
      pitch: 12.,
      zoom: 1.,
      spread: 0.,
      focus: None,
      overview: None,
      include_camera: true,
    }
  }
}

impl Observer {
  pub fn valid(self) -> bool {
    self.yaw.abs() <= 180.
      && self.pitch.abs() <= 90.
      && (0.1..=8.).contains(&self.zoom)
      && (0.0..=2.).contains(&self.spread)
  }
}

/// Normalized top-left coordinates. In parallel projection the rear
/// rectangle illustrates the beam. Perspective rays meet at the eye.
#[derive(Clone, Debug)]
pub struct Guides {
  picks: Option<picking::LayerMap>,
  /// Identity of the picture on screen, including during a delayed comparison.
  pub shot: Id,
  map: Orbit,
  pub(crate) stack: Stack,
  extent: Size,
  gate_size: Size,
  taking: review_core::Camera,
  pub spatial: bool,
  pub include_camera: bool,
  pub eye: Point,
  pub gate: Outline,
  pub rear: Option<Outline>,
  /// Intersection of the camera frustum with the current focal plane.
  pub focal_plane: Option<Outline>,
  pub planes: Vec<Outline>,
  pub target: Option<Point>,
  pub links: Vec<GuideLink>,
  pub layers: Vec<GuideLayer>,
  pub lights: Vec<GuideLight>,
}

#[derive(Clone, Debug)]
pub struct GuideLayer {
  pub scene: Id,
  pub layer: Id,
  pub outline: Outline,
  /// World position before applying the temporary spread. Nested
  /// layers are inspected in their own scene, never as a root card.
  pub(crate) root_center: Option<[f64; 3]>,
  /// A flat surface with a unique material coordinate, excluding groups
  /// and solids. A filmed insert exposes only its resulting picture.
  pub(crate) panel: bool,
  /// Coverage inside a filmed insert, in the same space as the outer card.
  pub artwork: Option<Outline>,
  pub back: Option<Outline>,
  pub mesh: Option<review_core::Mesh>,
}

/// The projection in Scene view is parallel, so each panel has one
/// affine map even when it is tilted relative to the observing camera.
/// Keep the shared offsets until the user selects this particular layer.
impl GuideLayer {
  pub fn surface_point(&self, uv: [f64; 2]) -> Option<Point> {
    self.mesh.as_ref()?.surface_uv(uv).map(|p| self.uv(p))
  }

  fn uv(&self, [u, v]: [f64; 2]) -> Point {
    let [origin, right, _, down] = self.outline;
    std::array::from_fn(|i| {
      origin[i] + (right[i] - origin[i]) * u as f32 + (down[i] - origin[i]) * v as f32
    })
  }

  /// Retain every bend on a displayed line. Only thin out the inner
  /// lines themselves, since a dense grid would obscure the artwork.
  pub fn grid_lines(&self) -> Option<GridLines> {
    let grid = self.mesh.as_ref().filter(|m| m.valid())?;
    let mut result = GridLines::default();
    let [columns, rows] = [grid.columns, grid.rows].map(usize::from);
    for vertical in [false, true] {
      let (lines, points) = if vertical {
        (columns, rows)
      } else {
        (rows, columns)
      };
      let step = (lines - 1).div_ceil(12);
      for i in 0..lines {
        let edges = if i == 0 || i == lines - 1 {
          &mut result.boundary
        } else if i % step == 0 {
          &mut result.interior
        } else {
          continue;
        };
        let at = |j| {
          let (x, y) = if vertical { (i, j) } else { (j, i) };
          grid.vertex(y * columns + x).map(|p| self.uv(p))
        };
        let mut start = at(0)?;
        for j in 1..points {
          let end = at(j)?;
          edges.push((start, end));
          start = end;
        }
      }
    }
    Some(result)
  }
}

#[derive(Default)]
pub struct GridLines {
  pub boundary: Vec<(Point, Point)>,
  pub interior: Vec<(Point, Point)>,
}

#[derive(Clone, Debug)]
pub struct GuideLight {
  pub id: Id,
  pub color: [f32; 3],
  pub center: Point,
  /// Directional lights include the tip of an arrow. Point lights have a fixed location.
  pub tip: Option<Point>,
}

#[derive(Clone, Debug)]
pub struct GuideLink {
  pub scene: Id,
  pub layer: Id,
  pub kind: LinkKind,
  pub from: Point,
  pub to: Point,
}

impl Guides {
  /// Read the posed center on the exact picture retained in this pane.
  /// No aim, rig or camera solve is needed during pointer movement.
  pub fn layer_depth(&self, scene: &Id, layer: &Id) -> Option<review_core::PointDepth> {
    let center = self
      .layers
      .iter()
      .find(|guide| &guide.scene == scene && &guide.layer == layer)?
      .root_center?;
    Some(self.point_depth(center))
  }

  /// Read a measured point before any temporary spacing or orbit.
  pub fn point_depth(&self, world: [f64; 3]) -> review_core::PointDepth {
    self.taking.point_depth(world, self.extent, self.gate_size)
  }
  /// Use the projection of this exact observer picture for every
  /// sample, even when the observer follows a moving subject.
  pub fn project(&self, world: [f64; 3]) -> Point {
    self.map.point(world)
  }
  /// Number of reserved slots, including temporarily invisible planes.
  pub fn spread_layers(&self) -> usize {
    self.stack.count()
  }

  pub fn project_layer(&self, layer: &Id, world: [f64; 3]) -> Point {
    self.project(self.stack.shift(layer, world))
  }

  pub fn camera_marker(&self, camera: review_core::Camera) -> Point {
    self.project(camera.world([0., 0., marker_depth(camera.projection, self.extent)]))
  }
}

fn marker_depth(projection: Projection, size: Size) -> f64 {
  match projection {
    Projection::Perspective { distance } => distance,
    // The back of a finite example beam gives a parallel camera
    // a handle. It does not claim a finite projection center.
    Projection::Orthographic | Projection::Panorama(_) => {
      f64::from(size.width.max(size.height)) * 0.88
    }
  }
}

#[derive(Clone, Copy, Debug)]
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
  fn basis(pose: Observer) -> Self {
    let [right, down, _] = review_core::Camera {
      yaw: pose.yaw,
      pitch: pose.pitch,
      ..Default::default()
    }
    .axes();
    Self {
      right,
      down,
      origin: [0.; 2],
      scale: [1.; 2],
    }
  }

  pub(crate) fn new(
    p: &Picture,
    target: Size,
    pose: Observer,
    stack: Stack,
  ) -> Result<(Self, Guides)> {
    ensure!(pose.valid(), "observer outside supported range");
    ensure!(
      target.width > 0 && target.height > 0,
      "empty observer surface"
    );
    let mut map = Self::basis(pose);
    let size = p.content.size();
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    let shape = CameraShape::new(p.camera, size, p.size);
    // Fit the outer cards and the taking camera separately. Expanding
    // the camera's own volume would reserve empty space behind the eye.
    let cached = pose
      .overview
      .filter(|frame| frame.matches(pose, size, p.size));
    let mut bounds = cached.unwrap_or_else(|| Overview::canvas(pose, &map, size, p.size));
    let padding = stack.padding(pose, size, &map);
    for (axis, n) in padding.iter().enumerate() {
      bounds.min[axis] -= n;
      bounds.max[axis] += n;
    }
    if cached.is_none() {
      bounds.lens(&map, &shape, p.target);
    }
    let Overview { min, max, .. } = bounds;
    let CameraShape {
      gate,
      rear,
      eye,
      focal_plane,
    } = shape;
    let (tw, th) = (f64::from(target.width), f64::from(target.height));
    let margin = if stack.count() > 1 {
      0.82 + 0.11 * f64::from(pose.spread.min(1.))
    } else {
      0.82
    };
    let overview = (tw / (max[0] - min[0])).min(th / (max[1] - min[1])) * margin;
    let scale = if let Some(part) = pose.focus {
      let extent = part.width.hypot(part.height).hypot(part.depth);
      ensure!(
        extent.is_finite()
          && extent > 0.
          && [part.x, part.y, part.z].into_iter().all(f64::is_finite),
        "invalid observer focus"
      );
      map.origin = map.raw([part.x, part.y, part.z]);
      map.detail_scale(part, overview, w.min(h), [tw, th])
    } else {
      map.origin = std::array::from_fn(|i| (min[i] + max[i]) * 0.5);
      overview
    } * pose.zoom;
    map.scale = [scale / tw, scale / th];
    let target = p.target.map(|at| map.point(stack.tracked(at)));
    let guides = Guides {
      picks: None,
      shot: p.shot.clone(),
      map,
      stack,
      extent: size,
      gate_size: p.size,
      taking: p.camera,
      spatial: matches!(
        p.content,
        review_core::Content::Scene {
          lighting: Some(_),
          ..
        }
      ),
      include_camera: pose.include_camera,
      eye: map.point(eye),
      gate: gate.map(|v| map.point(v)),
      rear: rear.map(|r| r.map(|v| map.point(v))),
      focal_plane: focal_plane.map(|r| r.map(|v| map.point(v))),
      planes: vec![],
      target,
      links: vec![],
      layers: vec![],
      lights: vec![],
    };
    Ok((map, guides))
  }

  fn raw(&self, v: [f64; 3]) -> [f64; 2] {
    [dot(v, self.right), dot(v, self.down)]
  }

  pub(crate) fn toward_eye(&self) -> [f64; 3] {
    euclid::default::Vector3D::from(self.right)
      .cross(self.down.into())
      .to_array()
  }

  pub(crate) fn clip(&self, v: [f64; 3]) -> [f64; 3] {
    let xy = self.raw(v);
    [
      2. * (xy[0] - self.origin[0]) * self.scale[0],
      -2. * (xy[1] - self.origin[1]) * self.scale[1],
      dot(v, self.toward_eye()),
    ]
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
      blend: review_core::BlendMode::Normal,
      transfer: crate::graph::Transfer::Identity,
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
