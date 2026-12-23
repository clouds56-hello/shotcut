//! Shot optics are evaluated in the same physical space as the subject.
//! The focus distance starts at the eye, along the optical axis.
use crate::{Anchor, Camera, Error, Id, Project, Projection, Property, Shot, Size, Time, invalid};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lens {
  /// Entrance pupil diameter in scene units. Zero disables defocus.
  pub aperture: f64,
  /// Distance from the eye to the plane in focus.
  pub focus_distance: f64,
}

impl Lens {
  pub fn valid(self) -> bool {
    (0.001..=1e7).contains(&self.focus_distance) && (0.0..=1e7).contains(&self.aperture)
  }
}

impl Project {
  /// An aperture key may lie exactly on the exclusive out point, where
  /// a bound subject has no pose. Pupil diameter only uses local motion.
  pub fn camera_aperture_at(&self, shot: &Shot, at: Time) -> Result<Option<f64>, Error> {
    Ok(self.local_camera(shot, at)?.lens.map(|lens| lens.aperture))
  }

  /// Tracking slides parallel to the gate. Only a focus target needs
  /// the posed scene when reading the lens independently of the image.
  pub fn camera_lens_at(&self, shot: &Shot, at: Time) -> Result<Option<Lens>, Error> {
    if shot.camera.lens.is_none() {
      return Ok(None);
    }
    if shot.focus_target.is_some() {
      Ok(self.camera_at(shot, at)?.lens)
    } else {
      Ok(self.local_camera(shot, at)?.lens)
    }
  }
}

/// One point measured by the taking camera. Distances use the optical
/// axis, not a straight line to the eye. A positive offset is behind
/// the focal plane. A radius always uses the shot's own pixel grid.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PointDepth {
  pub world_z: f64,
  pub eye_distance: Option<f64>,
  pub focus_offset: Option<f64>,
  pub blur_radius_px: Option<f64>,
}

impl PointDepth {
  pub fn behind_eye(self) -> bool {
    self.eye_distance.is_some_and(|d| d <= 0.)
  }
}

impl Camera {
  pub fn point_depth(self, world: [f64; 3], source: Size, gate: Size) -> PointDepth {
    let z = self.local(world)[2];
    let eye_distance = match self.projection {
      Projection::Perspective { distance } => Some(distance - z),
      Projection::Panorama(_) | Projection::Orthographic => None,
    };
    let focused = eye_distance.filter(|&d| d > 0.).zip(self.lens);
    PointDepth {
      world_z: world[2],
      eye_distance,
      focus_offset: focused.map(|(d, lens)| d - lens.focus_distance),
      blur_radius_px: focused.map(|_| self.blur_radius(z, source, gate)),
    }
  }
  /// Project the disc of confusion into the output gate, in pixels.
  /// The sharp plane does not move when the aperture changes.
  pub fn blur_radius(self, z: f64, source: Size, gate: Size) -> f64 {
    self.defocus(z, self.fit(source, gate))
  }
  pub fn defocus(self, z: f64, scale: f64) -> f64 {
    let (Some(lens), Projection::Perspective { distance }) = (self.lens, self.projection) else {
      return 0.;
    };
    if z >= distance || lens.aperture == 0. {
      return 0.;
    }
    let diff = ((distance - z).recip() - lens.focus_distance.recip()).abs();
    let diameter = lens.aperture * scale * distance * diff;
    (0.5 * diameter).min(256.)
  }
}

impl Anchor {
  pub(crate) fn check_position(
    &self,
    id: &Id,
    spatial: bool,
    layer: &crate::Layer,
  ) -> Result<(), Error> {
    crate::rig::unit_square(id, self.uv)?;
    if self.space == crate::AnchorSpace::Surface && (layer.mesh.is_none() || self.depth != 0.5) {
      return Err(invalid(
        id,
        format!(
          "surface point on '{}' needs a mesh and depth 0.5",
          self.layer
        ),
      ));
    }
    if !(0.0..=1.0).contains(&self.depth) || (!spatial && self.depth != 0.5) {
      return Err(invalid(id, "invalid anchor depth for this scene"));
    }
    Ok(())
  }
  pub(crate) fn check(
    &self,
    p: &Project,
    id: &Id,
    shot: &Shot,
    purpose: &str,
  ) -> Result<(), Error> {
    let object = &p.get(&shot.source)?.object;
    let Some(s) = object.stage() else {
      return Err(invalid(
        id,
        format!(
          "set {purpose} on the shot filming the original 2D scene or 3D scene. '{}' has no exposed layers",
          shot.source
        ),
      ));
    };
    let Some(layer) = s.layers.iter().find(|l| l.id == self.layer) else {
      return Err(invalid(
        id,
        format!(
          "missing {purpose} target '{}' in '{}'",
          self.layer, shot.source
        ),
      ));
    };
    self.check_position(id, object.lighting().is_some(), layer)
  }
}

impl Shot {
  pub(crate) fn needs_pose(&self) -> bool {
    self.tracking.is_some() || self.focus_target.is_some()
  }

  pub(crate) fn validate_lens(&self, p: &Project, id: &Id) -> Result<(), Error> {
    if let Some(lens) = self.camera.lens {
      if !lens.valid() {
        return Err(invalid(id, "invalid aperture or focus distance"));
      }
      if !matches!(self.camera.projection, Projection::Perspective { .. }) {
        return Err(invalid(id, "depth of field requires a perspective camera"));
      }
    }
    if let Some(target) = &self.focus_target {
      target.check(p, id, self, "focus")?;
      if self.camera.lens.is_none() {
        return Err(invalid(id, "focus target needs a lens"));
      }
    }
    if let Some(m) = &self.motion {
      for channel in &p.animation(m)?.channels {
        if matches!(
          channel.property,
          Property::FocusDistance | Property::Aperture
        ) && self.camera.lens.is_none()
        {
          return Err(invalid(id, "focus and aperture curves need a lens"));
        }
        if channel.property == Property::FocusDistance && self.focus_target.is_some() {
          return Err(invalid(
            id,
            "choose either a focus target or a distance curve",
          ));
        }
      }
    }
    Ok(())
  }
}
