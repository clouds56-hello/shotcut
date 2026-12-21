use crate::{Camera, Error, Id, Layer, Object, Project, Shot, Time, Transform, invalid};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Motion {
  Asset {
    id: Id,
  },
  Inline {
    animation: Animation,
  },
  /// Embedded camera keys in clip-local time, including trims and holds.
  Input {
    animation: Animation,
  },
}

impl Motion {
  pub(crate) fn reference(&self) -> Option<&Id> {
    match self {
      Self::Asset { id } => Some(id),
      _ => None,
    }
  }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Animation {
  pub duration: Time,
  pub channels: Vec<Channel>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Property {
  X,
  Y,
  Z,
  Rotation,
  Yaw,
  Pitch,
  Depth,
  Opacity,
  Width,
  Height,
  Deformation,
  Zoom,
  Roll,
  FocusDistance,
  Aperture,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Channel {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub target: Option<Id>,
  pub property: Property,
  pub keys: Vec<Key>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Key {
  pub at: Time,
  pub value: f64,
  #[serde(default)]
  pub easing: Easing,
}

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
  Hold,
  #[default]
  Linear,
  Smooth,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Mesh {
  pub columns: u16,
  pub rows: u16,
  /// Vertex displacements in fractions of the local layer width and height.
  pub offsets: Arc<[[f32; 2]]>,
  #[serde(default)]
  pub amount: f64,
}

impl Mesh {
  pub fn valid(&self) -> bool {
    (2..=64).contains(&self.columns)
      && (2..=64).contains(&self.rows)
      && usize::from(self.columns) * usize::from(self.rows) == self.offsets.len()
      && self.offsets.iter().flatten().all(|v| v.abs() <= 4.)
      && (0.0..=1.0).contains(&self.amount)
  }
}

impl Property {
  pub(crate) fn needs_space(self, camera: bool) -> bool {
    matches!(self, Self::Pitch | Self::Yaw | Self::Depth) || camera && self == Self::Z
  }
  pub(crate) fn compatible(self, layer: Option<&Layer>) -> bool {
    match self {
      Self::X | Self::Y | Self::Z | Self::Pitch | Self::Yaw => true,
      Self::Zoom | Self::Roll | Self::Aperture | Self::FocusDistance => layer.is_none(),
      Self::Deformation => layer.is_some_and(|l| l.mesh.is_some()),
      _ => layer.is_some(),
    }
  }
}

impl Animation {
  pub(crate) fn validate(&self, id: &Id) -> Result<(), Error> {
    if self.channels.is_empty() || self.duration == Time::ZERO {
      return Err(invalid(id, "empty animation"));
    }
    let mut seen = BTreeSet::new();
    for channel in &self.channels {
      if channel.target.is_some() != self.channels[0].target.is_some() {
        return Err(invalid(
          id,
          "use either named roles or direct channels in one animation",
        ));
      }
      if !seen.insert((&channel.target, channel.property)) {
        return Err(invalid(id, "multiple drivers for one property"));
      }
      if channel.keys.is_empty() || channel.keys.windows(2).any(|p| p[0].at >= p[1].at) {
        return Err(invalid(id, "animation keys need strictly increasing times"));
      }
      for key in &channel.keys {
        let value = key.value;
        let valid = match channel.property {
          Property::FocusDistance => (0.001..=1e7).contains(&value),
          Property::Aperture => (0.0..=1e7).contains(&value),
          Property::Zoom => (0.0001..=10_000.).contains(&value),
          Property::Opacity | Property::Deformation => (0.0..=1.0).contains(&value),
          Property::Width | Property::Height | Property::Depth => value > 0. && value <= 1e7,
          _ => value.abs() <= 1e7,
        };
        if key.at > self.duration || !valid {
          return Err(invalid(id, "animation key outside supported range"));
        }
      }
    }
    Ok(())
  }
}

impl Easing {
  /// Interpolate within one outgoing key interval. A hold jumps at the next key.
  pub fn progress(self, fraction: f64) -> f64 {
    let t = fraction.clamp(0., 1.);
    match self {
      Self::Hold => 0.,
      Self::Linear => t,
      Self::Smooth => t * t * (3. - 2. * t),
    }
  }
}

impl Channel {
  pub fn sample(&self, at: Time) -> Option<f64> {
    Key::sample(&self.keys, at)
  }
}

impl Key {
  pub fn sample(keys: &[Self], at: Time) -> Option<f64> {
    let n = keys.partition_point(|k| k.at <= at);
    if n == 0 {
      return keys.first().map(|k| k.value);
    }
    let a = keys[n - 1];
    let Some(b) = keys.get(n) else {
      return Some(a.value);
    };
    let t = a.easing.progress(at.fraction(a.at, b.at));
    Some(a.value + (b.value - a.value) * t)
  }
}

impl Project {
  pub fn animation<'a>(&'a self, motion: &'a Motion) -> Result<&'a Animation, Error> {
    match motion {
      Motion::Asset { id } => match &self.get(id)?.object {
        Object::Animation(a) => Ok(a),
        _ => Err(invalid(id, "expected an animation asset")),
      },
      Motion::Inline { animation } | Motion::Input { animation } => Ok(animation),
    }
  }

  pub(crate) fn check_motion(
    &self,
    id: &Id,
    motion: Option<&Motion>,
    layer: Option<&Layer>,
  ) -> Result<(), Error> {
    let Some(motion) = motion else { return Ok(()) };
    if matches!(motion, Motion::Input { .. }) {
      if layer.is_some() {
        return Err(invalid(id, "input-time animation needs a shot camera"));
      }
      self.clip(&self.shot(id)?.source)?;
    }
    let a = self.animation(motion)?;
    if motion.reference().is_none() {
      a.validate(id)?
    }
    for c in &a.channels {
      if c.target.is_some() {
        return Err(invalid(
          id,
          "bind named animation channels to scene layers before use",
        ));
      }
      let owner = &self.get(id)?.object;
      let spatial = match owner {
        Object::Scene3D(_) => true,
        Object::Shot(s) if layer.is_none() => self.get(&s.source)?.object.lighting().is_some(),
        _ => false,
      };
      if !c.property.compatible(layer) || (!spatial && c.property.needs_space(layer.is_none())) {
        return Err(invalid(
          id,
          format!("incompatible animation target {:?}", c.property),
        ));
      }
    }
    Ok(())
  }

  pub(crate) fn local_camera(&self, shot: &Shot, at: Time) -> Result<Camera, Error> {
    let mut camera = shot.camera;
    if let Some(motion) = &shot.motion {
      let at = if matches!(motion, Motion::Input { .. }) {
        shot.timing(at)?.input
      } else {
        at
      };
      for channel in &self.animation(motion)?.channels {
        let Some(value) = channel.sample(at) else {
          continue;
        };
        match channel.property {
          Property::X => camera.x = value,
          Property::Y => camera.y = value,
          Property::Z => camera.z = value,
          Property::Pitch => camera.pitch = value,
          Property::Yaw => camera.yaw = value,
          Property::Roll => camera.roll = value,
          Property::Zoom => camera.zoom = value,
          Property::FocusDistance => {
            if let Some(l) = &mut camera.lens {
              l.focus_distance = value;
            }
          }
          Property::Aperture => {
            if let Some(l) = &mut camera.lens {
              l.aperture = value;
            }
          }
          _ => continue,
        }
      }
    }
    Ok(camera)
  }

  pub fn layer_at(&self, layer: &Layer, at: Time) -> Result<(Transform, f64, Option<Mesh>), Error> {
    let mut transform = layer.transform;
    let mut opacity = layer.opacity;
    let mut mesh = layer.mesh.clone();
    if let Some(motion) = &layer.motion {
      for channel in &self.animation(motion)?.channels {
        let Some(value) = channel.sample(at) else {
          continue;
        };
        match channel.property {
          Property::X => transform.x = value,
          Property::Y => transform.y = value,
          Property::Z => transform.z = value,
          Property::Rotation => transform.rotation = value,
          Property::Pitch => transform.pitch = value,
          Property::Yaw => transform.yaw = value,
          Property::Depth => transform.depth = value,
          Property::Width => transform.width = value,
          Property::Height => transform.height = value,
          Property::Opacity => opacity = value,
          Property::Deformation => {
            if let Some(m) = &mut mesh {
              m.amount = value
            }
          }
          _ => continue,
        }
      }
    }
    Ok((transform, opacity, mesh))
  }
}
