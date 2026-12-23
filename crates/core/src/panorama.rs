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
    let id = self.clip(id).map_or(id, |clip| &clip.source);
    matches!(self.get(id).map(|e|&e.object),Ok(Object::Media(m)) if matches!(m.media,MediaKind::Panorama{..}))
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
  pub fn checked_panorama(self, id: &Id) -> Result<Self, Error> {
    self.validate_position(id)?;
    self.validate_panorama(id, true)?;
    Ok(self.for_panorama())
  }

  pub(crate) fn for_panorama(mut self) -> Self {
    if self.projection == Projection::Orthographic {
      self.projection = Projection::Panorama(Panorama::default());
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
    let Some(view) = self.for_panorama().panorama() else {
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
