//! A suggested composition belongs to a selection. A shot only uses it
//! after an explicit copy into its own editable camera motion.
mod ranges;
use crate::{
  Animation, Camera, Channel, Clip, Easing, Error, Id, Key, MediaKind, Motion, Object, Project,
  Projection, Property, Size, Time, invalid,
};
pub use ranges::{FramingRange, FramingRanges};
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

/// Perpendicular clearance to each image edge in that image's pixels.
/// Negative values give the maximum extension past the corresponding edge.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FrameMargins {
  pub left: f64,
  pub top: f64,
  pub right: f64,
  pub bottom: f64,
}

impl FrameMargins {
  fn measure(corners: [[f64; 2]; 4], size: Size) -> Self {
    let edge = |axis: usize, far: bool, extent: u32| {
      let min = corners
        .iter()
        .map(|p| if far { 1. - p[axis] } else { p[axis] })
        .fold(f64::INFINITY, f64::min);
      // A corner on a rotated boundary can project just past zero.
      if min.abs() <= 1e-9 {
        0.
      } else {
        min * f64::from(extent)
      }
    };
    Self {
      left: edge(0, false, size.width),
      top: edge(1, false, size.height),
      right: edge(0, true, size.width),
      bottom: edge(1, true, size.height),
    }
  }

  pub fn outside(self) -> bool {
    [self.left, self.top, self.right, self.bottom]
      .into_iter()
      .any(|d| d < 0.)
  }
}

/// Where the evaluated output falls on a flat source. Keep points
/// outside the recording so the viewer can clip them to the image.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct SourceGate {
  /// Normalized source coordinates, clockwise from the output's top left.
  pub corners: [[f64; 2]; 4],
  pub source_margins_px: FrameMargins,
}

impl Camera {
  /// Intersect all four corner rays with the recording plane (world z = 0).
  /// There is no finite outline when the horizon crosses the image or
  /// a corner would land behind the perspective eye.
  pub fn source_gate(self, source: Size, gate: Size) -> Option<SourceGate> {
    if [source.width, source.height, gate.width, gate.height].contains(&0) {
      return None;
    }
    let fit = self.fit(source, gate);
    if !fit.is_finite() || fit <= 0. {
      return None;
    }
    let inverse_distance = match self.projection {
      Projection::Orthographic => 0.,
      Projection::Perspective { distance } if distance > 0. => distance.recip(),
      _ => return None,
    };
    let [right, down, eye] = self.axes();
    let mut corners = rectangle([0., 0., 1., 1.]);
    for point in &mut corners {
      let [x, y] = in_pixels(*point, gate).map(|v| v / fit);
      // At local depth z, a point on this ray has coordinates
      // [x * (1 - z / distance), y * (1 - z / distance), z].
      let height = x * right[2] + y * down[2];
      let slope = eye[2] - inverse_distance * height;
      if slope.abs() <= 1e-10 || slope.signum() != eye[2].signum() {
        return None;
      }
      let z = -(self.z + height) / slope;
      let scale = self.plane_scale(z)?;
      *point = normalized(self.world([x / scale, y / scale, z]), source);
      if !point.iter().all(|v| v.is_finite()) {
        return None;
      }
    }
    Some(SourceGate {
      corners,
      source_margins_px: FrameMargins::measure(corners, source),
    })
  }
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
  /// Signed clearances of the gate in source pixels.
  pub source_margins_px: FrameMargins,
  /// Signed clearances of the measured guide in output pixels.
  pub guide_margins_px: Option<FrameMargins>,
  pub subject: Option<[f64; 4]>,
  pub projected_subject: Option<[[f64; 2]; 4]>,
}

/// Two lenses on the same sample of the shot's direct input. The
/// proposal uses the shot's output size even when the selection suggests
/// another aspect. The authored lens includes all evaluated constraints.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ShotFraming {
  pub shot: Id,
  pub at: Time,
  pub authored: Camera,
  pub suggested: SuggestedFrame,
  /// Same source corners as suggested.projected_subject, in normalized
  /// authored gate coordinates. Keep off-frame points unclamped.
  pub authored_projected_subject: Option<[[f64; 2]; 4]>,
  /// No reading when the guide is absent or crosses the projection plane.
  pub authored_guide_margins_px: Option<FrameMargins>,
}

fn project_guide(
  camera: Camera,
  source: Size,
  gate: Size,
  subject: Option<[f64; 4]>,
) -> Option<[[f64; 2]; 4]> {
  let mut points = rectangle(subject?);
  for point in &mut points {
    let [x, y] = in_pixels(*point, source);
    *point = camera.project([x, y, 0.], source, gate)?;
  }
  Some(points)
}

impl Project {
  /// Return the single file or image sequence filmed by a shot, including
  /// a trim around that source. Never flatten a scene or a nested render.
  pub fn shot_original(&self, id: &Id) -> Option<&Id> {
    let source = &self.shot(id).ok()?.source;
    let id = self.clip(source).map_or(source, |clip| &clip.source);
    let Object::Media(media) = &self.get(id).ok()?.object else {
      return None;
    };
    matches!(
      media.media,
      MediaKind::Panorama { .. }
        | MediaKind::Video { .. }
        | MediaKind::Image { .. }
        | MediaKind::Frames(_)
    )
    .then_some(id)
  }

  /// Do not descend into a rendered shot inside a clip. Its camera is
  /// part of the input image, even when that shot has its own proposal.
  pub fn shot_has_suggestion(&self, id: &Id) -> bool {
    self
      .shot(id)
      .and_then(|s| self.clip(&s.source))
      .is_ok_and(|c| c.suggested_camera.is_some())
  }

  pub fn shot_framing_at(&self, id: &Id, at: Time) -> Result<Option<ShotFraming>, Error> {
    let shot = self.shot(id)?;
    if at >= shot.duration {
      return Err(invalid(id, "time outside the shot"));
    }
    if !self.shot_has_suggestion(id) {
      return Ok(None);
    }
    let input = shot.timing(at)?.input;
    let suggested = self.camera_suggestion_at(&shot.source, input, Some(shot.size))?;
    let authored = self.camera_at(shot, at)?;
    let authored_projected_subject =
      project_guide(authored, suggested.size, shot.size, suggested.subject);
    let authored_guide_margins_px =
      authored_projected_subject.map(|corners| FrameMargins::measure(corners, shot.size));
    Ok(Some(ShotFraming {
      shot: id.clone(),
      at,
      authored,
      suggested,
      authored_projected_subject,
      authored_guide_margins_px,
    }))
  }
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
    // Four adjacent keys suffice for tangents on either side of the
    // active interval. Never clone the whole proposal while scrubbing.
    let n = self.keys.partition_point(|k| k.at <= at);
    let window = &self.keys[n.saturating_sub(2)..(n + 2).min(self.keys.len())];
    let value = |i| {
      let mut keys = [window[0].key(size, i); 4];
      for (k, f) in keys.iter_mut().zip(window).skip(1) {
        *k = f.key(size, i);
      }
      Key::sample(&keys[..window.len()], at).unwrap_or(keys[0].value)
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

impl Camera {
  /// The rotated gate must fit on the source plane. Widen only the
  /// magnification that falls short, then move the center the least possible
  /// distance. Evaluate after sampling so the rule holds between keys too.
  pub(crate) fn cover(&mut self, source: Size, gate: Size) {
    let (s, c) = self.roll.to_radians().sin_cos();
    let (w, h) = (f64::from(gate.width), f64::from(gate.height));
    let (iw, ih) = (f64::from(source.width), f64::from(source.height));
    let width = w * c.abs() + h * s.abs();
    let height = h * c.abs() + w * s.abs();
    let fit = (w / iw).min(h / ih);
    self.zoom = self.zoom.max((width / iw).max(height / ih) / fit);
    let slack = |input: f64, extent: f64| 0.5 * (input - extent / (self.zoom * fit)).max(0.);
    let x = slack(iw, width);
    let y = slack(ih, height);
    self.x = self.x.clamp(-x, x);
    self.y = self.y.clamp(-y, y);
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
    self.flat_size(id, &clip.source)
  }

  pub(crate) fn flat_size(&self, id: &Id, source: &Id) -> Result<Size, Error> {
    let object = &self.get(source)?.object;
    let object = if let Object::Clip(c) = object {
      &self.get(&c.source)?.object
    } else {
      object
    };
    match object {
      Object::Media(m) => match m.media {
        MediaKind::Frames(ref frames) => return Ok(frames.size),
        MediaKind::Image { size } | MediaKind::Video { size, .. } => return Ok(size),
        _ => {}
      },
      Object::Title(t) => return Ok(t.size),
      Object::Shot(s) => return Ok(s.size),
      _ => {}
    }
    Err(invalid(id, "framing requires a flat image input"))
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
    let SourceGate {
      corners,
      source_margins_px,
    } = camera
      .source_gate(size, gate)
      .ok_or_else(|| invalid(id, "framing does not meet the source plane"))?;
    let subject = path.subject(at);
    let projected_subject = project_guide(camera, size, gate, subject);
    Ok(SuggestedFrame {
      clip: id.clone(),
      at,
      source: clip.source.clone(),
      source_at: clip.span.start.sample_plus(at)?,
      size,
      gate,
      camera,
      corners,
      outside: source_margins_px.outside(),
      source_margins_px,
      guide_margins_px: projected_subject.map(|corners| FrameMargins::measure(corners, gate)),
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
