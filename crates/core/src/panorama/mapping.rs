//! One spherical lens for framing, pointer gestures, preview and delivery.
use super::Panorama;
use crate::{Camera, Content, Picture, Size};
use euclid::default::{Rotation3D, Vector3D};
use serde::{Deserialize, Serialize};

/// Auto follows the *effective* horizontal field of view at each frame.
/// A fixed Panini distance is independent of zoom, framing and subjects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PanoramaCorrection {
  #[default]
  Auto,
  Perspective,
  Panini(f64),
}

// Accept a plain algorithm name as well as a fixed coefficient. Always
// serialize the latter numerically so the shot carries the exact choice.
impl<'de> Deserialize<'de> for PanoramaCorrection {
  fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
    struct Rule;
    impl<'de> serde::de::Visitor<'de> for Rule {
      type Value = PanoramaCorrection;
      fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("auto, perspective, panini or a panini coefficient")
      }
      fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<Self::Value, E> {
        match s {
          "auto" => Ok(PanoramaCorrection::Auto),
          "perspective" => Ok(PanoramaCorrection::Perspective),
          "panini" => Ok(PanoramaCorrection::Panini(PanoramaCorrection::MAX_AUTO)),
          _ => Err(E::unknown_variant(s, &["auto", "perspective", "panini"])),
        }
      }
      fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fixed {
          panini: f64,
        }
        let value = Fixed::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
        let rule = PanoramaCorrection::Panini(value.panini);
        if !rule.valid() {
          return Err(serde::de::Error::custom(
            "Panini strength must be between 0 and 1",
          ));
        }
        Ok(rule)
      }
    }
    de.deserialize_any(Rule)
  }
}

pub(super) fn requested_correction<'de, D: serde::Deserializer<'de>>(
  de: D,
) -> Result<Option<PanoramaCorrection>, D::Error> {
  PanoramaCorrection::deserialize(de).map(Some)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanoramaMapping {
  half_width: f64,
  compression: f64,
}

/// Angles through the center lines of the actual fitted gate.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PanoramaAngles {
  pub horizontal_fov: f64,
  pub vertical_fov: f64,
  pub panini: f64,
}

impl Picture {
  pub fn panorama_mapping(&self) -> Option<PanoramaMapping> {
    let Content::Panorama { .. } = &self.content else {
      return None;
    };
    self.camera.panorama_mapping()
  }
}

impl Panorama {
  pub fn mapping(self, zoom: f64) -> PanoramaMapping {
    let tan = (self.horizontal_fov.to_radians() * 0.5).tan() / zoom;
    self.correction().at_tangent(tan)
  }
}

impl Camera {
  pub fn panorama_mapping(self) -> Option<PanoramaMapping> {
    Some(self.panorama()?.mapping(self.zoom))
  }

  pub fn with_correction(mut self, correction: PanoramaCorrection) -> Self {
    if let crate::Projection::Panorama(ref mut lens) = self.projection {
      lens.correction = Some(correction);
    }
    self
  }
}

impl PanoramaCorrection {
  pub const START_FOV: f64 = 80.;
  pub const FULL_FOV: f64 = 135.;
  pub const MAX_AUTO: f64 = 0.74;

  pub fn valid(self) -> bool {
    !matches!(self, Self::Panini(d) if !(0.0..=1.0).contains(&d))
  }

  pub fn at_fov(self, fov: f64) -> PanoramaMapping {
    self.at_tangent((fov.to_radians() * 0.5).tan())
  }

  pub(super) fn at_tangent(self, tan: f64) -> PanoramaMapping {
    // Smoothstep in the effective horizontal angle. Zero slope at
    // both joins avoids a change of speed when scrolling through them.
    let d = match self {
      Self::Perspective => 0.,
      Self::Panini(d) => d,
      Self::Auto => {
        let fov = 2. * tan.atan().to_degrees();
        let t = ((fov - Self::START_FOV) / (Self::FULL_FOV - Self::START_FOV)).clamp(0., 1.);
        Self::MAX_AUTO * t * t * (3. - 2. * t)
      }
    };
    PanoramaMapping {
      // sin(half FOV) / (cos(half FOV) + d) preserves both side rays.
      half_width: tan / (1. + d * tan.hypot(1.)),
      compression: d,
    }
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
