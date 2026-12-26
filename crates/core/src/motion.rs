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
  Monotone,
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
  /// Thin strips can travel several times their short side when folded.
  /// The bound covers the total posed displacement on either axis.
  pub const MAX_OFFSET: f32 = 16.;

  pub fn valid(&self) -> bool {
    (2..=64).contains(&self.columns)
      && (2..=64).contains(&self.rows)
      && usize::from(self.columns) * usize::from(self.rows) == self.offsets.len()
      && self
        .offsets
        .iter()
        .flatten()
        .all(|v| v.abs() <= Self::MAX_OFFSET)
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
      Self::Smooth | Self::Monotone => t * t * (3. - 2. * t),
    }
  }
}

/// Progress on one outgoing interval. Monotone cubic tangents use the two
/// adjacent secants. A reversal, a pause or an endpoint has a flat tangent.
/// Precomputing this shape also keeps the audio loop free of key searches.
#[derive(Clone, Copy, Debug)]
pub struct KeyCurve {
  easing: Easing,
  incoming: f64,
  outgoing: f64,
}

impl KeyCurve {
  pub fn at(keys: &[Key], index: usize) -> Option<Self> {
    let a = keys.get(index)?;
    let mut curve = Self {
      easing: a.easing,
      incoming: 0.,
      outgoing: 0.,
    };
    if a.easing != Easing::Monotone || index + 1 == keys.len() {
      return Some(curve);
    }
    let b = &keys[index + 1];
    let slope = |l: &Key, r: &Key| (r.value - l.value) / r.at.interval_seconds(l.at);
    let current = slope(a, b);
    // The harmonic mean divided by this interval's secant is in [0, 2].
    // This preserves direction even when key times are very uneven.
    let tangent = |adjacent: f64| {
      if (current > 0. && adjacent > 0.) || (current < 0. && adjacent < 0.) {
        2. * adjacent / (current + adjacent)
      } else {
        0.
      }
    };
    if index > 0 && keys[index - 1].easing == Easing::Monotone {
      curve.outgoing = tangent(slope(&keys[index - 1], a));
    }
    if b.easing == Easing::Monotone
      && let Some(c) = keys.get(index + 2)
    {
      curve.incoming = tangent(slope(b, c));
    }
    Some(curve)
  }

  pub fn progress(self, fraction: f64) -> f64 {
    let t = fraction.clamp(0., 1.);
    let basic = self.easing.progress(t);
    if self.easing == Easing::Monotone {
      (basic + t * (1. - t) * ((1. - t) * self.outgoing - t * self.incoming)).clamp(0., 1.)
    } else {
      basic
    }
  }
}

/// A constant or a keyed value on its owner's clock. The owner supplies
/// the duration and allowed range during project validation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Scalar {
  Constant(f64),
  Curve { keys: Arc<[Key]> },
}

impl From<f64> for Scalar {
  fn from(value: f64) -> Self {
    Self::Constant(value)
  }
}

impl Scalar {
  pub fn at(&self, at: Time) -> f64 {
    match self {
      Self::Constant(x) => *x,
      Self::Curve { keys } => Key::sample(keys, at).unwrap_or_default(),
    }
  }

  pub(crate) fn valid(&self, duration: Time, range: std::ops::RangeInclusive<f64>) -> bool {
    match self {
      Self::Constant(x) => range.contains(x),
      Self::Curve { keys } => Key::in_range(keys, duration, range),
    }
  }

  pub fn keys(&self) -> &[Key] {
    match self {
      Self::Constant(_) => &[],
      Self::Curve { keys } => keys,
    }
  }
}

impl Channel {
  pub fn sample(&self, at: Time) -> Option<f64> {
    Key::sample(&self.keys, at)
  }
}

impl Key {
  pub(crate) fn in_range(
    keys: &[Self],
    duration: Time,
    range: std::ops::RangeInclusive<f64>,
  ) -> bool {
    !keys.is_empty()
      && keys.windows(2).all(|pair| pair[0].at < pair[1].at)
      && keys
        .iter()
        .all(|k| k.at <= duration && range.contains(&k.value))
  }

  pub fn sample(keys: &[Self], at: Time) -> Option<f64> {
    let n = keys.partition_point(|k| k.at <= at);
    if n == 0 {
      return keys.first().map(|k| k.value);
    }
    let a = keys[n - 1];
    let Some(b) = keys.get(n) else {
      return Some(a.value);
    };
    let t = KeyCurve::at(keys, n - 1)?.progress(at.fraction(a.at, b.at));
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
        Object::Shot(s) if layer.is_none() && self.is_panorama(&s.source) => {
          if s.camera.panorama().is_some_and(|p| p.auto_zoom.is_some())
            && c.property == Property::Zoom
          {
            return Err(invalid(
              id,
              "panorama auto zoom controls zoom. Remove the zoom channel or disable auto zoom",
            ));
          }
          if s.camera.panorama().is_some_and(|p| p.follow.is_some())
            && matches!(c.property, Property::Pitch | Property::Yaw)
          {
            return Err(invalid(
              id,
              "panorama follow controls yaw and pitch. Remove those channels or disable follow",
            ));
          }
          if !matches!(
            c.property,
            Property::Pitch | Property::Yaw | Property::Zoom | Property::Roll
          ) {
            return Err(invalid(
              id,
              "a panorama motion must animate yaw, pitch, roll or zoom",
            ));
          }
          true
        }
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
    let mut camera = if let Some(source) = self.panorama_media(&shot.source) {
      shot
        .camera
        .recorded_panorama(source.water_calibration().is_some())
    } else {
      shot.camera
    };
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
    if camera.panorama().is_some_and(|p| p.follow.is_some()) {
      let input = self.sample(&shot.source, shot.timing(at)?.input)?;
      camera = self
        .panorama_media(&input.media)
        .and_then(|m| m.panorama_tracking())
        .and_then(|pass| pass.camera_in(camera, input.at, shot.size))
        .ok_or_else(|| invalid(&input.media, "no matching panorama track"))?;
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

/// One group of authored camera properties reached at the same instant.
/// Times are shot-local. A terminal key may be at the exclusive out point.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CameraCue {
  pub at: Time,
  pub authored_at: Time,
  pub properties: Vec<Property>,
}

impl Project {
  /// Resolve only the keys in this shot's trim. A freeze reaches a key
  /// when the hold starts, irrespective of playback or sampling cadence.
  pub fn camera_keys(&self, id: &Id) -> Result<Vec<CameraCue>, Error> {
    let shot = self.shot(id)?;
    let Some(motion) = &shot.motion else {
      return Ok(Vec::new());
    };
    let animation = self.animation(motion)?;
    let input = matches!(motion, Motion::Input { .. });
    let start = if input { shot.offset } else { Time::ZERO };
    let length = if input {
      shot.time_map.extent(shot.duration)
    } else {
      shot.duration
    };
    let end = start.boundary_plus(length)?;
    let mut keys = std::collections::BTreeMap::<Time, Vec<Property>>::new();
    for channel in &animation.channels {
      let left = channel.keys.partition_point(|k| k.at < start);
      let right = channel.keys.partition_point(|k| k.at <= end);
      for key in &channel.keys[left..right] {
        keys.entry(key.at).or_default().push(channel.property);
      }
    }
    let mut result = Vec::with_capacity(keys.len());
    for (authored_at, mut properties) in keys {
      let at = if input {
        let relative = authored_at.boundary_since(start)?;
        let Some(time) = shot.time_map.first_at(relative)? else {
          continue;
        };
        time
      } else {
        authored_at
      };
      if at <= shot.duration {
        properties.sort_unstable();
        result.push(CameraCue {
          at,
          authored_at,
          properties,
        });
      }
    }
    Ok(result)
  }
}
