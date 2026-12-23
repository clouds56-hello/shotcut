//! A panorama is one recording. Its two lens images have a common clock.
//! The physical calibration and attitude stay with the original media.
use crate::{Camera, Error, Id, MediaKind, Object, Project, Projection, Size, invalid};
use serde::{Deserialize, Serialize};

mod tracking;
pub use tracking::*;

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

/// A second angular observation beyond the 90 degree dry calibration.
/// A square sensor can still cut off part of this ring along its sides.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaterRim {
  pub sensor_degrees: f64,
  pub water_degrees: f64,
}

/// A rotationally symmetric map from a factory ray to its direction in
/// water. The optical axis and the taking camera are independent.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaterLens {
  /// Slope of the angular map at the optical axis.
  pub center_scale: f64,
  /// Angle in water at the 90 degree dry-lens radius.
  pub edge_degrees: f64,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub rim: Option<WaterRim>,
}

impl WaterLens {
  pub fn limit(self) -> WaterRim {
    self.rim.unwrap_or(WaterRim {
      sensor_degrees: 90.,
      water_degrees: self.edge_degrees,
    })
  }

  /// Odd polynomial in quarter turns. The cubic interpolates the center
  /// slope and the 90 degree measurement. A fifth-order term through a
  /// measured outer ray lets a lens use real pixels outside this circle.
  pub fn coefficients(self) -> [f64; 3] {
    let a = self.center_scale;
    let first = self.edge_degrees / 90. - a;
    let c = self.rim.map_or(0., |rim| {
      let x = (rim.sensor_degrees / 90.).powi(2);
      (rim.water_degrees / rim.sensor_degrees - a - x * first) / (x * (x - 1.))
    });
    [a, first - c, c]
  }

  fn valid(self) -> bool {
    let limit = self.limit();
    if !(0.4..=1.1).contains(&self.center_scale)
      || !(35.0..=90.).contains(&self.edge_degrees)
      || self.rim.is_some_and(|r| {
        !(91.0..=125.).contains(&r.sensor_degrees)
          || !(self.edge_degrees..=90.).contains(&r.water_degrees)
      })
    {
      return false;
    }
    let [a, b, c] = self.coefficients();
    // The derivative is a quadratic in the squared angle. Check its
    // interior extremum too, so every accepted ray has one inverse.
    let xmax = (limit.sensor_degrees / 90.).powi(2);
    let slope_ok = |x: f64| (0.2..=1.6).contains(&(a + x * (3. * b + 5. * c * x)));
    if !slope_ok(0.) || !slope_ok(xmax) {
      return false;
    }
    if c != 0. {
      let vertex = -3. * b / (10. * c);
      if (0.0..xmax).contains(&vertex) && !slope_ok(vertex) {
        return false;
      }
    }
    true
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
      rim: None,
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
      && (0.0
        ..self
          .front
          .limit()
          .water_degrees
          .min(self.rear.limit().water_degrees))
        .contains(&self.margin_degrees)
  }
  /// Minimum gap assuming opposed axes. The pixel shader also checks
  /// the rectangular bounds of each sensor, so this can vary by bearing.
  pub fn gap_degrees(self) -> f64 {
    180. - self.front.limit().water_degrees - self.rear.limit().water_degrees
      + 2. * self.margin_degrees
  }
}

/// Exposure times in milliseconds, relative to the first motion sample
/// of the recording plus the selected frame's presentation time. The
/// scan follows each physical sensor, independently of the virtual gate.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanoramaReadout {
  pub first_row_ms: f64,
  pub last_row_ms: f64,
}
impl PanoramaReadout {
  pub fn valid(self, frame_duration: crate::Time) -> bool {
    let range = 0.0..=frame_duration.as_seconds() * 1000.;
    range.contains(&self.first_row_ms) && range.contains(&self.last_row_ms)
  }
}

impl MediaKind {
  /// The two video streams and clock are physical. Water optics, row
  /// timing and tracked directions are independent edits to that input.
  pub fn same_panorama_format(&self, other: &Self) -> bool {
    let format = |kind: &Self| match *kind {
      Self::Panorama {
        eye_size,
        frame_duration,
        duration,
        has_audio,
        water: _,
        tracking: _,
        readout: _,
      } => Some((eye_size, frame_duration, duration, has_audio)),
      _ => None,
    };
    format(self).is_some_and(|a| Some(a) == format(other))
  }

  pub fn panorama_readout(&self) -> Option<PanoramaReadout> {
    match self {
      Self::Panorama { readout, .. } => *readout,
      _ => None,
    }
  }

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
  #[serde(skip_serializing_if = "Option::is_none")]
  pub follow: Option<PanoramaFollow>,
}

impl Default for Panorama {
  fn default() -> Self {
    Self {
      horizontal_fov: 96.,
      horizon: Horizon::Level,
      stitch: Stitch::Air,
      follow: None,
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

impl crate::Media {
  pub fn same_panorama_recording(&self, other: &Self) -> bool {
    self.path == other.path
      && self.folder == other.folder
      && self.identity == other.identity
      && self.media.same_panorama_format(&other.media)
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
      self = self.with_follow(None);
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
    if view.follow.is_some()
      && (view.horizon != Horizon::Locked || view.follow == Some(PanoramaFollow::Person(0)))
    {
      return Err(invalid(
        id,
        "panorama follow requires a locked horizon and a valid subject",
      ));
    }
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
