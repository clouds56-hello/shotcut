use crate::*;
use std::collections::{BTreeMap, BTreeSet};

const MAX_DEPTH: usize = 64;
pub(crate) const SPACE_LIMIT: f64 = 1e7;

fn layers<'a>(items: impl Iterator<Item = &'a Layer>) -> impl Iterator<Item = &'a Id> {
  items.flat_map(|l| {
    std::iter::once(&l.source)
      .chain(l.motion.as_ref().and_then(Motion::reference))
      .chain(l.material.as_ref().and_then(|m| m.texture.as_ref()))
  })
}

fn post_sources(post: &[Effect]) -> impl Iterator<Item = &Id> {
  layers(post.iter().filter_map(Effect::overlay)).chain(
    post
      .iter()
      .filter_map(Effect::grade)
      .filter_map(|(_, g)| g.lut.as_ref().map(|l| &l.source)),
  )
}

impl Object {
  pub fn references(&self) -> Vec<&Id> {
    match self {
      Self::Geometry(_) | Self::Media(_) | Self::Title(_) | Self::Animation(_) => vec![],
      Self::Clip(c) => vec![&c.source],
      Self::Scene2D(s) | Self::Scene3D(Scene3D { stage: s, .. }) => layers(s.layers.iter())
        .chain(s.rig.bindings.iter().filter_map(|b| b.motion.reference()))
        .collect(),
      Self::Shot(s) => std::iter::once(&s.source)
        .chain(s.motion.as_ref().and_then(Motion::reference))
        .chain(post_sources(&s.post))
        .collect(),
      Self::Sequence(s) => s
        .shots
        .iter()
        .map(|p| &p.shot)
        .chain(s.audio.iter().map(|p| &p.source))
        .chain(post_sources(&s.post))
        .collect(),
    }
  }
}

impl Project {
  pub(crate) fn validate(&mut self) -> Result<(), Error> {
    let mut depths = BTreeMap::new();
    for (id, e) in self.entries() {
      ensure(id, !e.name.trim().is_empty(), "empty object name")?;
      self.visit(id, &mut vec![], &mut depths)?;
    }
    // The overview samples shot and layer clocks. Validate those clocks
    // before building schedules, even for a film loaded from disk.
    for (id, e) in self.entries() {
      if !matches!(e.object, Object::Sequence(_)) {
        self.validate_object(id, &e.object)?;
      }
    }
    let mut schedules = BTreeMap::new();
    for (id, entry) in self.entries() {
      if let Object::Sequence(s) = &entry.object {
        schedules.insert(id.clone(), crate::schedule::Schedule::compile(self, id, s)?);
      }
    }
    self.schedules = std::sync::Arc::new(schedules);
    let mut rigs = BTreeMap::new();
    let mut bounds = BTreeMap::new();
    for (id, e) in self.entries() {
      if matches!(e.object, Object::Sequence(_)) {
        self.validate_object(id, &e.object)?;
      }
      if let Object::Geometry(g) = &e.object {
        bounds.insert(id.clone(), g.bounds());
      }
      if let Some(s) = e.object.stage()
        && !s.rig.is_empty()
      {
        rigs.insert(id.clone(), crate::rig::Plan::compile(self, id, s)?);
      }
    }
    self.rigs = std::sync::Arc::new(rigs);
    self.bounds = std::sync::Arc::new(bounds);
    Ok(())
  }

  /// Follow identity across scene instances and flattened shot clips. Memoize
  /// heights as well as visits, so a shared subtree cannot bypass the limit.
  fn visit<'a>(
    &'a self,
    id: &'a Id,
    path: &mut Vec<&'a Id>,
    depths: &mut BTreeMap<&'a Id, usize>,
  ) -> Result<usize, Error> {
    if let Some(&n) = depths.get(id) {
      return Ok(n);
    }
    if let Some(i) = path.iter().position(|v| *v == id) {
      let cycle = path[i..]
        .iter()
        .copied()
        .chain([id])
        .map(Id::as_str)
        .collect::<Vec<_>>();
      return Err(Error::Cycle(cycle.join(" -> ")));
    }
    ensure(
      id,
      path.len() < MAX_DEPTH,
      "composition is too deeply nested",
    )?;
    path.push(id);
    let mut depth = 1;
    for dep in self.get(id)?.object.references() {
      if !self.objects.contains_key(dep) {
        return Err(invalid(id, format!("missing input '{dep}'")));
      }
      depth = depth.max(1 + self.visit(dep, path, depths)?);
    }
    ensure(id, depth <= MAX_DEPTH, "composition is too deeply nested")?;
    path.pop();
    depths.insert(id, depth);
    Ok(depth)
  }

  pub fn duration(&self, id: &Id) -> Result<Option<Time>, Error> {
    Ok(match &self.get(id)?.object {
      Object::Geometry(_) | Object::Title(_) => None,
      Object::Media(m) => match m.media {
        MediaKind::Frames(ref frames) => Some(frames.duration()?),
        MediaKind::Image { .. } | MediaKind::Lut3d { .. } => None,
        MediaKind::Audio { duration }
        | MediaKind::Panorama { duration, .. }
        | MediaKind::Video { duration, .. } => Some(duration),
      },
      Object::Clip(c) => Some(c.span.duration),
      Object::Animation(a) => Some(a.duration),
      Object::Shot(s) => Some(s.duration),
      Object::Scene2D(s) | Object::Scene3D(Scene3D { stage: s, .. }) => Some(s.duration),
      Object::Sequence(_) => Some(self.schedule(id)?.end),
    })
  }

  pub fn shot(&self, id: &Id) -> Result<&Shot, Error> {
    match &self.get(id)?.object {
      Object::Shot(s) => Ok(s),
      _ => Err(invalid(id, "expected a shot")),
    }
  }

  pub fn sequence(&self, id: &Id) -> Result<&Sequence, Error> {
    match &self.get(id)?.object {
      Object::Sequence(s) => Ok(s),
      _ => Err(invalid(id, "expected a sequence")),
    }
  }

  /// Return every direct and indirect user, once per identity. The starting
  /// ID is omitted. A sequence can contain many occurrences of the same shot.
  pub fn dependents(&self, source: &Id) -> Result<BTreeSet<Id>, Error> {
    self.get(source)?;
    let mut affected = self.affected_by([source.clone()]);
    affected.remove(source);
    Ok(affected)
  }

  /// Expand a batch of changes through the current graph in one traversal.
  /// Keep removed IDs so clients can also retire their own cached values.
  pub fn affected_by(&self, changes: impl IntoIterator<Item = Id>) -> BTreeSet<Id> {
    let mut seen: BTreeSet<_> = changes.into_iter().collect();
    if seen.is_empty() {
      return seen;
    }
    let mut parents = BTreeMap::<&Id, Vec<&Id>>::new();
    for (id, entry) in self.entries() {
      for reference in entry.object.references() {
        parents.entry(reference).or_default().push(id);
      }
    }
    let mut pending = seen.iter().cloned().collect::<Vec<_>>();
    while let Some(id) = pending.pop() {
      if let Some(users) = parents.get(&id) {
        for &parent in users {
          if seen.insert(parent.clone()) {
            pending.push(parent.clone());
          }
        }
      }
    }
    seen
  }

  pub fn users(&self, source: &Id) -> Vec<&Id> {
    self
      .entries()
      .filter(|(_, e)| e.object.references().contains(&source))
      .map(|(id, _)| id)
      .collect()
  }

  /// A clip can sample a shot as a flat image. Spatial nesting uses scenes.
  fn source(
    &self,
    id: &Id,
    source: &Id,
    offset: Time,
    duration: Time,
    mapping: Option<&crate::TimeMap>,
  ) -> Result<(), Error> {
    let audio = mapping.is_none();
    let mut object = &self.get(source)?.object;
    let from_clip = if let Object::Clip(c) = object {
      object = &self.get(&c.source)?.object;
      true
    } else {
      false
    };
    let ok = match object {
      Object::Media(m) => match m.media {
        MediaKind::Audio { .. } => audio,
        MediaKind::Panorama { has_audio, .. } | MediaKind::Video { has_audio, .. } => {
          !audio || has_audio
        }
        MediaKind::Image { .. } | MediaKind::Frames(_) => !audio,
        MediaKind::Lut3d { .. } => false,
      },
      Object::Title(_) => !audio,
      Object::Shot(_) => from_clip && !audio,
      Object::Scene2D(_) | Object::Scene3D(_) => !from_clip && !audio,
      _ => false,
    };
    if !ok {
      let expected = if audio { "audio" } else { "visual" };
      return Err(invalid(
        id,
        format!("'{source}' is not a valid {expected} input"),
      ));
    }
    let available = self.duration(source)?;
    let Some(map) = mapping else {
      return input_range(id, offset, duration, available);
    };
    let extent = map.extent(duration);
    if map.ends_in_hold()
      && let Some(end) = available
      && offset.plus(extent)? >= end
    {
      return Err(invalid(
        id,
        "a held frame must be inside the input, before its end",
      ));
    }
    if extent == Time::ZERO {
      // A whole shot can hold a single valid source frame.
      ensure(
        id,
        duration > Time::ZERO && map.ends_in_hold(),
        "input duration must be positive",
      )
    } else {
      input_range(id, offset, extent, available)
    }
  }

  fn validate_object(&self, id: &Id, object: &Object) -> Result<(), Error> {
    match object {
      Object::Animation(a) => a.validate(id)?,
      Object::Title(title) => title.validate(id)?,
      Object::Media(m) => {
        ensure(
          id,
          m.identity.as_ref().is_none_or(SourceIdentity::valid),
          "invalid media identity",
        )?;
        ensure(
          id,
          !m.path.contains(['\\', ':'])
            && !m.path.chars().any(char::is_control)
            && m.path.split('/').all(|s| !matches!(s, "" | "." | "..")),
          "use a relative media path",
        )?;
        if let MediaKind::Frames(frames) = &m.media {
          check_size(id, frames.size)?;
          frames.validate(id, m)?;
        }
        if let MediaKind::Lut3d { cube } = m.media {
          ensure(
            id,
            cube.valid(),
            "invalid color table dimensions or input domain",
          )?;
          ensure(
            id,
            m.identity.as_ref().is_some_and(|source| {
              source.sha256.is_some() && source.bytes <= crate::CubeInfo::MAX_BYTES
            }),
            "a color table needs a full file digest",
          )?;
        }
        if let MediaKind::Panorama {
          eye_size,
          water,
          ref tracking,
          readout,
          frame_duration,
          duration,
          ..
        } = m.media
        {
          check_size(
            id,
            Size {
              width: eye_size,
              height: eye_size,
            },
          )?;
          ensure(
            id,
            frame_duration > Time::ZERO && frame_duration <= duration,
            "invalid panorama frame duration",
          )?;
          ensure(
            id,
            water.is_none_or(WaterCalibration::valid),
            "invalid underwater lens fit or margin",
          )?;
          ensure(
            id,
            readout.is_none_or(|v| v.valid(frame_duration)),
            "panorama row times must lie within the frame period",
          )?;
          if let Some(track) = tracking {
            track.validate(id, duration)?;
          }
        }
        if let MediaKind::Image { size } | MediaKind::Video { size, .. } = m.media {
          check_size(id, size)?
        }
        ensure(id, self.duration(id)? != Some(Time::ZERO), "empty medium")?;
      }
      Object::Clip(c) => {
        ensure(
          id,
          matches!(
            self.get(&c.source)?.object,
            Object::Media(_) | Object::Title(_) | Object::Shot(_)
          ),
          "a clip selects media, a title or a filmed shot",
        )?;
        ensure(
          id,
          !matches!(
            &self.get(&c.source)?.object,
            Object::Media(Media {
              media: MediaKind::Lut3d { .. },
              ..
            })
          ),
          "a color table is a grade input",
        )?;
        input_range(id, c.span.start, c.span.duration, self.duration(&c.source)?)?;
        if let Some(path) = &c.suggested_camera {
          self.clip_image(id, c)?;
          path.validate(id, c.span.duration)?;
        }
        ensure(
          id,
          c.image_quality.is_none_or(|v| v <= 100),
          "image quality must be between 0 and 100",
        )?;
        ensure(
          id,
          c.moments
            .iter()
            .all(|m| m.at < c.span.duration && !m.text.trim().is_empty()),
          "moment outside selection or missing description",
        )?;
      }
      Object::Geometry(geometry) => geometry.validate(id)?,
      Object::Scene2D(s) | Object::Scene3D(Scene3D { stage: s, .. }) => {
        if let Some(lighting) = object.lighting() {
          lighting.validate(id, s.duration)?;
        }
        check_size(id, s.size)?;
        ensure(id, s.duration > Time::ZERO, "empty scene duration")?;
        let mut seen = BTreeSet::new();
        for layer in &s.layers {
          ensure(id, seen.insert(&layer.id), "duplicate layer ID")?;
          self.validate_layer(id, layer, s.duration)?;
        }
      }
      Object::Shot(s) => {
        check_size(id, s.size)?;
        s.time_map.check(id, s.duration)?;
        self.source(id, &s.source, s.offset, s.duration, Some(&s.time_map))?;
        self.check_motion(id, s.motion.as_ref(), None)?;
        if let Some(tracking) = &s.tracking {
          tracking.validate(self, id, s)?;
        }
        s.validate_lens(self, id)?;
        let c = s.camera;
        let panorama = self.is_panorama(&s.source);
        c.validate_panorama(id, panorama)?;
        if c.panorama().is_some_and(|p| p.auto_zoom.is_some()) {
          ensure(
            id,
            c.zoom == 1.,
            "panorama auto zoom replaces the fixed zoom. Omit zoom or disable auto zoom",
          )?;
        }
        if let Some(follow) = c.panorama().and_then(|p| p.follow) {
          ensure(
            id,
            self
              .panorama_media(&s.source)
              .and_then(MediaKind::panorama_tracking)
              .is_some_and(|t| t.supports(follow)),
            "panorama follow needs a matching track on the original recording",
          )?;
        }
        if c.keep_covered {
          ensure(
            id,
            c.projection == Projection::Orthographic,
            "edge coverage requires an orthographic camera",
          )?;
          self.flat_size(id, &s.source)?;
        }
        c.validate_position(id)?;
        ensure(
          id,
          panorama
            || (c.z == 0. && c.pitch == 0. && c.yaw == 0.)
            || self.get(&s.source)?.object.lighting().is_some(),
          "camera Z requires a 3D scene, orbit requires a 3D scene or panorama",
        )?;
        if let Projection::Perspective { distance } = c.projection {
          ensure(
            id,
            (0.001..=SPACE_LIMIT).contains(&distance),
            "invalid perspective distance",
          )?;
        }
        self.validate_post(id, &s.post, s.duration, &mut BTreeSet::new())?;
      }
      Object::Sequence(s) => {
        check_size(id, s.size)?;
        ensure(id, s.frame_duration > Time::ZERO, "empty frame duration")?;
        let picture_end = self.schedule(id)?.end;
        let mut seen = s.shots.iter().map(|p| &p.id).collect::<BTreeSet<_>>();
        for a in &s.audio {
          ensure(id, seen.insert(&a.id), "duplicate placement ID")?;
          let end = a.span.end()?;
          if end > picture_end {
            return Err(invalid(
              id,
              format!(
                "audio placement '{}' ends at {end} beyond picture end {picture_end}. Adjust it with set_audio in the same edit batch",
                a.id
              ),
            ));
          }
          self.source(id, &a.source, a.offset, a.span.duration, None)?;
          self.check_sound(id, a)?;
        }
        self.validate_post(id, &s.post, picture_end, &mut seen)?;
      }
    }
    Ok(())
  }
}

fn input_range(id: &Id, start: Time, duration: Time, available: Option<Time>) -> Result<(), Error> {
  ensure(id, duration > Time::ZERO, "input duration must be positive")?;
  let end = start.plus(duration)?;
  if let Some(limit) = available
    && end > limit
  {
    return Err(invalid(id, format!("input ends at {end} beyond {limit}")));
  }
  Ok(())
}

impl Camera {
  pub(crate) fn validate_position(self, id: &Id) -> Result<(), Error> {
    let c = self;
    ensure(
      id,
      coordinates(&[c.x, c.y, c.z, c.pitch, c.yaw, c.roll]) && (0.0001..=10_000.).contains(&c.zoom),
      "invalid shot camera",
    )
  }
}

fn coordinates(values: &[f64]) -> bool {
  values.iter().all(|v| v.abs() <= SPACE_LIMIT)
}

fn check_size(id: &Id, size: Size) -> Result<(), Error> {
  ensure(id, size.width > 0 && size.height > 0, "empty image size")
}

fn ensure(id: &Id, ok: bool, why: &str) -> Result<(), Error> {
  if ok { Ok(()) } else { Err(invalid(id, why)) }
}

impl Project {
  fn validate_layer(&self, id: &Id, layer: &Layer, duration: Time) -> Result<(), Error> {
    if let Some(name) = &layer.name {
      ensure(id, !name.trim().is_empty(), "empty layer name")?;
    }
    input_range(id, layer.span.start, layer.span.duration, Some(duration))?;
    let spatial = self.get(id)?.object.lighting().is_some();
    let object = &self.get(&layer.source)?.object;
    let geometry = matches!(object, Object::Geometry(_));
    let t = layer.transform;
    if !spatial {
      ensure(
        id,
        !geometry && object.lighting().is_none() && t.pitch == 0. && t.yaw == 0. && t.depth == 1.,
        "place solid geometry and tilted layers in a 3D scene or film them before use",
      )?;
    }
    if !layer.blend.normal() || !layer.blend_space.linear() {
      ensure(
        id,
        !spatial && object.stage().is_none(),
        "blend flat pictures in a 2D scene or a screen overlay. Film a scene before blending its image",
      )?;
    }
    layer.time_map.check(id, layer.span.duration)?;
    if let Some(controls) = &layer.controls {
      self.validate_controls(id, layer, controls)?;
    }
    if geometry {
      layer
        .offset
        .plus(layer.time_map.extent(layer.span.duration))?;
    } else {
      self.source(
        id,
        &layer.source,
        layer.offset,
        layer.span.duration,
        Some(&layer.time_map),
      )?;
    }
    if let Some(material) = &layer.material {
      ensure(id, geometry, "apply a material to geometry")?;
      material.validate(id)?;
      if let Some(texture) = &material.texture {
        ensure(
          id,
          self.get(texture)?.object.stage().is_none(),
          "film a scene before using it as a texture",
        )?;
        self.source(
          id,
          texture,
          layer.offset,
          layer.span.duration,
          Some(&layer.time_map),
        )?;
      }
    }
    if let Some(mesh) = &layer.mesh {
      ensure(id, mesh.valid(), "invalid deformation grid")?;
      ensure(
        id,
        (!geometry || matches!(object,Object::Geometry(g) if matches!(g.as_ref(),Geometry::Panel)))
          && object.stage().is_none(),
        "a grid can deform a flat image or a panel. Film a scene or a solid before deforming its image",
      )?;
    }
    self.check_motion(id, layer.motion.as_ref(), Some(layer))?;
    ensure(
      id,
      coordinates(&[
        t.x, t.y, t.z, t.rotation, t.pitch, t.yaw, t.width, t.height, t.depth,
      ]) && t.width > 0.
        && t.height > 0.
        && t.depth > 0.,
      "invalid layer transform",
    )?;
    ensure(
      id,
      (0.0..=1.0).contains(&layer.opacity),
      "opacity must be between 0 and 1",
    )?;
    Ok(())
  }

  fn validate_post<'a>(
    &self,
    id: &Id,
    effects: &'a [Effect],
    duration: Time,
    seen: &mut BTreeSet<&'a Id>,
  ) -> Result<(), Error> {
    for effect in effects {
      let valid = match effect {
        Effect::Grade { id: pass, grade } => {
          ensure(
            id,
            seen.insert(pass),
            "duplicate grade, overlay or placement ID",
          )?;
          grade.validate(self, id, pass, duration)?;
          true
        }
        Effect::Exposure { stops } => stops.valid(duration, -16.0..=16.0),
        Effect::Saturation { amount } | Effect::Contrast { amount } => {
          amount.valid(duration, 0.0..=8.0)
        }
        Effect::Blur { sigma } => sigma.valid(duration, 0.0..=256.0),
        Effect::Overlay { layer } => {
          ensure(
            id,
            seen.insert(&layer.id),
            "duplicate overlay or placement ID",
          )?;
          self.validate_layer(id, layer, duration)?;
          ensure(
            id,
            self.get(&layer.source)?.object.stage().is_none(),
            "film a scene before using it as a screen overlay",
          )?;
          let z_motion = layer
            .motion
            .as_ref()
            .map(|m| self.animation(m))
            .transpose()?
            .is_some_and(|a| a.channels.iter().any(|c| c.property == Property::Z));
          ensure(
            id,
            layer.transform.z == 0. && !z_motion,
            "use post order for screen overlays and use a scene for Z motion",
          )?;
          true
        }
      };
      ensure(id, valid, "invalid post-processing value")?;
    }
    Ok(())
  }
}
