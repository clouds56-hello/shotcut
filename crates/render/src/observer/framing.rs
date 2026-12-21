//! Coverage in observer axes. Keep the visible frame stable for a whole
//! placement as the taking camera moves and changes its lens.
use super::{Observer, Orbit, marker_depth};
use review_core::{Camera, MotionPath, Picture, Projection, Size};

type World = [f64; 3];
const CORNERS: [[f64; 2]; 4] = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]];

pub(super) struct CameraShape {
  pub gate: [World; 4],
  pub rear: Option<[World; 4]>,
  pub eye: World,
  pub focal_plane: Option<[World; 4]>,
}

impl CameraShape {
  pub fn new(cam: Camera, source: Size, output: Size) -> Self {
    let (sw, sh) = (f64::from(output.width), f64::from(output.height));
    let fit = cam.fit(source, output);
    let [_, _, back] = cam.axes();
    let depth = marker_depth(cam.projection, source);
    let gate = CORNERS.map(|[a, b]| cam.world([sw * a * 0.5 / fit, sh * b * 0.5 / fit, 0.]));
    let rear = matches!(cam.projection, Projection::Orthographic)
      .then(|| gate.map(|p| std::array::from_fn(|i| p[i] + back[i] * depth)));
    let eye = cam.world([0., 0., depth]);
    let focal_plane = cam.lens.map(|lens| {
      let t = lens.focus_distance / depth;
      gate.map(|corner| std::array::from_fn(|i| eye[i] + (corner[i] - eye[i]) * t))
    });
    Self {
      gate,
      rear,
      eye,
      focal_plane,
    }
  }
}

#[derive(Clone, Copy, Debug)]
pub struct Overview {
  yaw: f64,
  pitch: f64,
  include_camera: bool,
  extent: Size,
  output: Size,
  pub(super) min: [f64; 2],
  pub(super) max: [f64; 2],
}

impl Overview {
  pub(super) fn matches(&self, pose: Observer, source: Size, output: Size) -> bool {
    self.yaw == pose.yaw
      && self.pitch == pose.pitch
      && self.include_camera == pose.include_camera
      && self.extent == source
      && self.output == output
  }

  pub(super) fn canvas(pose: Observer, map: &Orbit, extent: Size, output: Size) -> Self {
    let mut value = Self {
      yaw: pose.yaw,
      pitch: pose.pitch,
      include_camera: pose.include_camera,
      extent,
      output,
      min: [f64::INFINITY; 2],
      max: [f64::NEG_INFINITY; 2],
    };
    for [x, y] in CORNERS {
      value.include(
        map,
        [
          x * f64::from(extent.width) * 0.6,
          y * f64::from(extent.height) * 0.6,
          0.,
        ],
      );
    }
    value
  }

  pub(super) fn include(&mut self, map: &Orbit, position: World) {
    for (i, value) in map.raw(position).into_iter().enumerate() {
      self.min[i] = self.min[i].min(value);
      self.max[i] = self.max[i].max(value);
    }
  }

  pub(super) fn lens(&mut self, map: &Orbit, shape: &CameraShape, target: Option<World>) {
    if self.include_camera {
      for position in shape
        .gate
        .into_iter()
        .chain(shape.rear.into_iter().flatten())
        .chain([shape.eye])
        .chain(target)
      {
        self.include(map, position);
      }
    }
  }
}

impl Observer {
  /// Compute once per orientation and filmed use. Keep distant focal
  /// planes out of coverage so they cannot shrink the scene to a dot.
  pub fn overview(self, picture: &Picture, path: &MotionPath) -> Overview {
    let map = Orbit::basis(self);
    let source = picture.content.size();
    let mut frame = Overview::canvas(self, &map, source, picture.size);
    for sample in &path.samples {
      if let Some(camera) = sample.camera {
        frame.lens(
          &map,
          &CameraShape::new(camera, source, picture.size),
          sample.tracked,
        );
      }
      if let Some(part) = sample.point.as_ref().filter(|p| p.active) {
        frame.include(&map, part.world);
      }
    }
    frame
  }
}
