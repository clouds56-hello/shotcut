//! A suggested composition belongs to a selection. A shot only uses it
//! after an explicit copy into its own editable camera motion.
use crate::{
  Animation, Camera, Channel, Clip, Easing, Error, Id, Key, MediaKind, Motion, Object, Project,
  Property, Size, Time, invalid,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraSuggestion {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub gate: Option<Size>,
  pub keys: Vec<FramingKey>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub guides: Vec<SubjectGuide>,
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub note: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FramingKey {
  /// Relative to the start of the selection. A key can sit at its end.
  pub at: Time,
  /// Normalized coordinates from the upper left of the source.
  pub center: [f64; 2],
  pub zoom: f64,
  #[serde(default)]
  pub roll: f64,
  #[serde(default)]
  pub easing: Easing,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubjectGuide {
  pub at: Time,
  /// Left, top, right and bottom in source coordinates. None starts a gap.
  pub bounds: Option<[f64; 4]>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SuggestedFrame {
  pub clip: Id,
  pub at: Time,
  pub source: Id,
  pub source_at: Time,
  pub size: Size,
  pub gate: Size,
  pub camera: Camera,
  /// Normalized source positions in output order, starting at top left.
  pub corners: [[f64; 2]; 4],
  pub outside: bool,
  pub subject: Option<[f64; 4]>,
  pub projected_subject: Option<[[f64; 2]; 4]>,
}

fn unit(v: f64) -> bool {
  (0.0..=1.0).contains(&v)
}

fn rectangle([left, top, right, bottom]: [f64; 4]) -> [[f64; 2]; 4] {
  [[left, top], [right, top], [right, bottom], [left, bottom]]
}

fn in_pixels([u, v]: [f64; 2], size: Size) -> [f64; 2] {
  [
    (u - 0.5) * f64::from(size.width),
    (v - 0.5) * f64::from(size.height),
  ]
}

fn normalized([x, y, _]: [f64; 3], size: Size) -> [f64; 2] {
  [
    0.5 + x / f64::from(size.width),
    0.5 + y / f64::from(size.height),
  ]
}

impl CameraSuggestion {
  pub(crate) fn validate(&self, id: &Id, duration: Time) -> Result<(), Error> {
    if self.gate.is_some_and(|s| s.width == 0 || s.height == 0) {
      return Err(invalid(id, "empty suggested frame size"));
    }
    if self.keys.is_empty()
      || self.keys.windows(2).any(|w| w[0].at >= w[1].at)
      || self.keys.iter().any(|k| {
        k.at > duration
          || !k.center.into_iter().all(unit)
          || !(0.0001..=10_000.).contains(&k.zoom)
          || !(-1e7..=1e7).contains(&k.roll)
      })
    {
      return Err(invalid(
        id,
        "expected ordered framing keys within the clip and image",
      ));
    }
    if self.guides.windows(2).any(|w| w[0].at >= w[1].at)
      || self.guides.iter().any(|g| {
        g.at > duration
          || g
            .bounds
            .is_some_and(|b| !b.into_iter().all(unit) || b[0] >= b[2] || b[1] >= b[3])
      })
    {
      return Err(invalid(
        id,
        "expected ordered subject bounds within the clip and image",
      ));
    }
    Ok(())
  }

  fn subject(&self, at: Time) -> Option<[f64; 4]> {
    let n = self.guides.partition_point(|g| g.at <= at);
    let a = self.guides.get(n.checked_sub(1)?)?;
    let from = a.bounds?;
    let Some(SubjectGuide {
      at: end,
      bounds: Some(to),
    }) = self.guides.get(n)
    else {
      return Some(from);
    };
    let t = at.fraction(a.at, *end);
    Some(std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t))
  }
}

impl FramingKey {
  fn key(self, size: Size, index: usize) -> Key {
    let [x, y] = in_pixels(self.center, size);
    Key {
      at: self.at,
      value: [x, y, self.zoom, self.roll][index],
      easing: self.easing,
    }
  }
}

impl CameraSuggestion {
  fn animation(&self, size: Size, duration: Time) -> Animation {
    let channels = [Property::X, Property::Y, Property::Zoom, Property::Roll]
      .into_iter()
      .enumerate()
      .map(|(index, property)| Channel {
        property,
        target: None,
        keys: self.keys.iter().map(|k| k.key(size, index)).collect(),
      })
      .collect();
    Animation { duration, channels }
  }

  fn camera(&self, at: Time, size: Size) -> Camera {
    // Use the same scalar interpolation as the adopted animation with
    // only the two surrounding keys. A whole path can be hours long.
    let n = self.keys.partition_point(|k| k.at <= at);
    let a = self.keys[n.saturating_sub(1)];
    let b = self.keys.get(n).copied();
    let value = |i| {
      let first = a.key(size, i);
      if let Some(next) = b.filter(|_| n != 0) {
        Key::sample(&[first, next.key(size, i)], at).unwrap_or(first.value)
      } else {
        first.value
      }
    };
    Camera {
      x: value(0),
      y: value(1),
      zoom: value(2),
      roll: value(3),
      ..Default::default()
    }
  }
}

impl Project {
  pub fn clip(&self, id: &Id) -> Result<&Clip, Error> {
    match &self.get(id)?.object {
      Object::Clip(c) => Ok(c),
      _ => Err(invalid(id, "expected a clip")),
    }
  }

  pub(crate) fn clip_image(&self, id: &Id, clip: &Clip) -> Result<Size, Error> {
    match &self.get(&clip.source)?.object {
      Object::Media(m) => match m.media {
        MediaKind::Frames(ref frames) => return Ok(frames.size),
        MediaKind::Image { size } | MediaKind::Video { size, .. } => return Ok(size),
        _ => {}
      },
      Object::Title(t) => return Ok(t.size),
      Object::Shot(s) => return Ok(s.size),
      _ => {}
    }
    Err(invalid(id, "framing requires a clip with an image"))
  }

  fn suggested(&self, id: &Id) -> Result<(&Clip, &CameraSuggestion, Size), Error> {
    let clip = self.clip(id)?;
    let path = clip
      .suggested_camera
      .as_ref()
      .ok_or_else(|| invalid(id, "no camera suggestion on this clip"))?;
    Ok((clip, path, self.clip_image(id, clip)?))
  }

  /// Evaluate at a time in the selection. Override the proposed gate to
  /// inspect the same path with another output aspect before copying.
  pub fn camera_suggestion_at(
    &self,
    id: &Id,
    at: Time,
    gate: Option<Size>,
  ) -> Result<SuggestedFrame, Error> {
    let (clip, path, size) = self.suggested(id)?;
    if at >= clip.span.duration {
      return Err(invalid(id, "time outside the clip"));
    }
    let gate = gate.or(path.gate).unwrap_or(size);
    if gate.width == 0 || gate.height == 0 {
      return Err(invalid(id, "empty frame size"));
    }
    let camera = path.camera(at, size);
    let scale = camera.fit(size, gate);
    let corners = rectangle([0., 0., 1., 1.]).map(|uv| {
      let [x, y] = in_pixels(uv, gate);
      normalized(camera.world([x / scale, y / scale, 0.]), size)
    });
    let outside = corners
      .iter()
      .flatten()
      .any(|p| !(-1e-9..=1.000000001).contains(p));
    let subject = path.subject(at);
    let projected_subject = subject.map(|rect| {
      rectangle(rect).map(|uv| {
        let [x, y] = in_pixels(uv, size);
        camera
          .project([x, y, 0.], size, gate)
          .expect("flat image at the camera pivot")
      })
    });
    Ok(SuggestedFrame {
      clip: id.clone(),
      at,
      source: clip.source.clone(),
      source_at: clip.span.start.sample_plus(at)?,
      size,
      gate,
      camera,
      corners,
      outside,
      subject,
      projected_subject,
    })
  }

  pub(crate) fn copy_camera(&self, id: &Id, clip_id: &Id, replace: bool) -> Result<Motion, Error> {
    let shot = self.shot(id)?;
    if shot.source != *clip_id {
      return Err(invalid(
        id,
        "choose a shot filming the selected clip directly",
      ));
    }
    let (clip, path, size) = self.suggested(clip_id)?;
    let c = shot.camera;
    if !replace && (shot.motion.is_some() || c.x != 0. || c.y != 0. || c.zoom != 1. || c.roll != 0.)
    {
      return Err(invalid(
        id,
        "set replace to overwrite the current framing or camera motion",
      ));
    }
    path.validate(clip_id, clip.span.duration)?;
    Ok(Motion::Input {
      animation: path.animation(size, clip.span.duration),
    })
  }
}
