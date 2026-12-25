//! Projection of an evaluated panorama onto a flat gate. Keep sensor
//! calibration and the taking camera independent of the monitor's map.
use super::Panorama;
use crate::{Camera, Content, Picture, Size};
use euclid::default::{Rotation3D, Vector3D};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PanoramaView {
  #[default]
  Perspective,
  FreeLook,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanoramaMapping {
  half_width: f64,
  compression: f64,
}

/// Angles through the center lines of the actual fitted gate.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct PanoramaAngles {
  pub horizontal_fov: f64,
  pub vertical_fov: f64,
  pub panini: f64,
}

impl Picture {
  pub fn panorama_mapping(&self) -> Option<PanoramaMapping> {
    let Content::Panorama { view, .. } = &self.content else {
      return None;
    };
    view.mapping(self.camera)
  }
}

impl PanoramaView {
  pub fn mapping(self, camera: Camera) -> Option<PanoramaMapping> {
    let lens = camera.panorama()?;
    let tan = (lens.horizontal_fov.to_radians() * 0.5).tan() / camera.zoom;
    if self == Self::Perspective || lens.follow.is_some() {
      return Some(PanoramaMapping::perspective(tan));
    }
    // Smoothstep in the effective horizontal angle. Zero slope at
    // both joins avoids a change of speed when scrolling through them.
    let fov = 2. * tan.atan().to_degrees();
    let t = ((fov - 80.) / 55.).clamp(0., 1.);
    let d = 0.74 * t * t * (3. - 2. * t);
    Some(PanoramaMapping {
      // sin(half FOV) / (cos(half FOV) + d) preserves both side rays.
      half_width: tan / (1. + d * tan.hypot(1.)),
      compression: d,
    })
  }
}

impl PanoramaMapping {
  pub(super) fn perspective(tan: f64) -> Self {
    Self {
      half_width: tan,
      compression: 0.,
    }
  }

  /// Half of the horizontal image span in projection plane units.
  pub fn half_width(self) -> f64 {
    self.half_width
  }

  /// General Panini distance. Zero gives the original perspective.
  pub fn compression(self) -> f64 {
    self.compression
  }

  pub fn angles(self, gate: Size) -> PanoramaAngles {
    let right = self.ray([0.5, 0.]);
    let half_height = 0.5 * f64::from(gate.height) / f64::from(gate.width);
    let down = self.ray([0., half_height]);
    PanoramaAngles {
      horizontal_fov: 2. * right.y.atan2(right.x).to_degrees(),
      vertical_fov: 2. * down.z.atan2(down.x).to_degrees(),
      panini: self.compression,
    }
  }

  pub(super) fn depth(self, ray: Vector3D<f64>) -> f64 {
    if self.compression == 0. {
      ray.x
    } else {
      ray.x + self.compression * ray.x.hypot(ray.y)
    }
  }

  /// Project a locked bearing into the plane used by the GPU. All
  /// supported gates span less than 180 degrees, even in free look.
  pub fn project(self, view: Rotation3D<f64>, yaw: f64, pitch: f64) -> Option<[f64; 2]> {
    let ray = Panorama::ray(view, yaw, pitch);
    (ray.x > 1e-6).then(|| {
      let depth = self.depth(ray);
      [ray.y / depth, ray.z / depth]
    })
  }

  /// Inverse for gestures. Both coordinates are fractions of the
  /// fitted picture width, relative to its center, positive right/down.
  pub fn ray(self, offset: [f64; 2]) -> Vector3D<f64> {
    let [u, v] = offset.map(|a| 2. * self.half_width * a);
    let d = self.compression;
    // Solve x + d * hypot(x, u) = 1. Rationalize the forward term
    // to keep the result well conditioned for a very wide gate.
    let x = (1. - d * d * u * u) / (1. + d * (1. + (1. - d * d) * u * u).sqrt());
    Vector3D::new(x, u, v).normalize()
  }
}
