//! A panorama is one recording. Its two lens images have a common clock.
//! The physical calibration and attitude stay with the original media.
use crate::{Camera, Error, Id, MediaKind, Object, Project, Projection, Size, invalid};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Horizon {
  /// Preserve the camera's heading while keeping gravity vertical.
  #[default]
  Level,
  /// Follow the mounting axes, including roll.
  Body,
  /// Hold a direction relative to the first frame of the recording.
  Locked,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stitch {
  #[default]
  Air,
  Water,
}

/// A symmetric fit about one optical axis. If t is the off-axis angle
/// measured with the dry lens in quarter turns, the ray in water is
/// t * (center_scale + (edge_degrees / 90 - center_scale) * t²).
/// Keep this separate from the factory intrinsics and the framing camera.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaterLens {
  /// Slope of the angular map at the optical axis.
  pub center_scale: f64,
  /// Angle in water at the 90 degree dry-lens radius.
  pub edge_degrees: f64,
}

impl WaterLens {
  fn valid(self) -> bool {
    let a = self.center_scale;
    let edge = self.edge_degrees / 90.;
    // The derivative is linear in t². Checking both endpoints
    // guarantees one inverse throughout the trusted portion.
    (0.4..=1.1).contains(&a)
      && (35.0..=90.).contains(&self.edge_degrees)
      && (0.2..=1.6).contains(&(3. * edge - 2. * a))
  }
}

/// A fit belongs to the original recording. Every trim uses the same
/// model. The margin can discard extra soft pixels without changing it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaterCalibration {
  pub rear: WaterLens,
  pub front: WaterLens,
  #[serde(default)]
  pub margin_degrees: f64,
}
impl Default for WaterCalibration {
  fn default() -> Self {
    // A conservative starting point for an unmeasured recording.
    let lens = WaterLens {
      center_scale: 0.8,
      edge_degrees: 72.,
    };
    Self {
      rear: lens,
      front: lens,
      margin_degrees: 0.,
    }
  }
}
impl WaterCalibration {
  pub fn valid(self) -> bool {
    self.rear.valid()
      && self.front.valid()
      && (0.0..self.front.edge_degrees.min(self.rear.edge_degrees)).contains(&self.margin_degrees)
  }
  /// Nominal gap at each junction of two opposite optical axes.
  /// The shader uses each measured axis independently.
  pub fn gap_degrees(self) -> f64 {
    180. - self.front.edge_degrees - self.rear.edge_degrees + 2. * self.margin_degrees
  }
}

impl MediaKind {
  pub fn water_calibration(&self) -> Option<WaterCalibration> {
    match self {
      Self::Panorama { water, .. } => *water,
      _ => None,
    }
  }
}

/// The virtual lens of a perspective view inside a spherical recording.
/// Yaw turns right. Positive pitch looks up. All angles are in degrees.
/// Zoom multiplies focal length. Continuous yaw values may cross 180.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Panorama {
  pub horizontal_fov: f64,
  pub horizon: Horizon,
  pub stitch: Stitch,
}

impl Default for Panorama {
  fn default() -> Self {
    Self {
      horizontal_fov: 96.,
      horizon: Horizon::Level,
      stitch: Stitch::Air,
    }
  }
}

impl Panorama {
  /// Library inspection gate. A taking shot uses its own size and aspect.
  pub const GATE: Size = Size {
    width: 1920,
    height: 1080,
  };

  pub fn fov_at(self, zoom: f64) -> f64 {
    2. * ((self.horizontal_fov.to_radians() * 0.5).tan() / zoom)
      .atan()
      .to_degrees()
  }
}

impl Project {
  /// A trimmed panorama retains the sphere. A clip of an already filmed
  /// shot is flat, even when the taking shot used a panorama.
  pub fn is_panorama(&self, id: &Id) -> bool {
    self.panorama_media(id).is_some()
  }

  pub fn panorama_media(&self, id: &Id) -> Option<&MediaKind> {
    let id = self.clip(id).map_or(id, |clip| &clip.source);
    let Object::Media(m) = &self.get(id).ok()?.object else {
      return None;
    };
    matches!(m.media, MediaKind::Panorama { .. }).then_some(&m.media)
  }
}

impl Camera {
  pub fn panorama(self) -> Option<Panorama> {
    match self.projection {
      Projection::Panorama(p) => Some(p),
      _ => None,
    }
  }

  /// Normalize and check a temporary view by the same rules as a shot.
  pub fn checked_panorama(mut self, id: &Id, base: Projection) -> Result<Self, Error> {
    if self.projection == Projection::Orthographic && matches!(base, Projection::Panorama(_)) {
      self.projection = base;
    }
    self.validate_position(id)?;
    self.validate_panorama(id, true)?;
    Ok(self.for_panorama(false))
  }

  pub fn for_panorama(mut self, water: bool) -> Self {
    if self.projection == Projection::Orthographic {
      self.projection = Projection::Panorama(Panorama {
        stitch: if water { Stitch::Water } else { Stitch::Air },
        ..Panorama::default()
      });
    }
    self
  }

  pub(crate) fn validate_panorama(self, id: &Id, panoramic: bool) -> Result<(), Error> {
    if !panoramic {
      return if self.panorama().is_some() {
        Err(invalid(
          id,
          "a panorama camera needs a spherical recording or trim",
        ))
      } else {
        Ok(())
      };
    }
    let Some(view) = self.for_panorama(false).panorama() else {
      return Err(invalid(
        id,
        "use a panorama camera for a spherical recording",
      ));
    };
    if !(1.0..=170.).contains(&view.horizontal_fov) {
      return Err(invalid(
        id,
        "panorama horizontal field of view must be 1 to 170 degrees",
      ));
    }
    if self.x != 0. || self.y != 0. || self.z != 0. || self.keep_covered || self.lens.is_some() {
      return Err(invalid(
        id,
        "a panorama camera supports yaw, pitch, roll and zoom from a fixed origin",
      ));
    }
    Ok(())
  }
}
