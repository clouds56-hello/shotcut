use crate::*;
use serde::Serialize;
use std::{collections::BTreeMap, sync::Arc};

mod performance;
pub use performance::{PerformanceLink, PerformanceSample};

/// A complete sample in sequence time. Renderers consume only resolved data.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Frame {
  pub sequence: Id,
  pub at: Time,
  pub size: Size,
  pub placement: Id,
  pub picture: Picture,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub transition: Option<Outgoing>,
  /// Sequence finishing happens once after both shot clocks are combined.
  pub post: Vec<ResolvedEffect>,
  pub audio: Vec<AudioSample>,
}

/// A shot inspected independently, or the window into one selected
/// by a clip. Times on the window start at zero in both cases.
#[derive(Clone, Copy)]
pub struct FilmedInput<'a> {
  pub id: &'a Id,
  pub shot: &'a Shot,
  pub span: Span,
}

impl FilmedInput<'_> {
  pub fn shot_at(&self, at: Time) -> Result<Time, Error> {
    if at >= self.span.duration {
      return Err(invalid(self.id, "time outside the filmed input"));
    }
    Ok(self.span.start.sample_plus(at)?)
  }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Picture {
  pub shot: Id,
  pub at: Time,
  pub size: Size,
  pub camera: Camera,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub target: Option<[f64; 3]>,
  pub content: Content,
  pub post: Vec<ResolvedEffect>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Content {
  /// An empty input with no media dependencies. A monitor can isolate
  /// one contribution without changing the geometry or timing of a cut.
  Transparent {
    size: Size,
  },
  /// A library-only reference chart generated and graded in the same transfer space.
  Chart {
    input: Sample,
    space: TableSpace,
  },
  Panorama {
    input: Sample,
    #[serde(skip_serializing_if = "Option::is_none")]
    water: Option<WaterCalibration>,
    #[serde(skip_serializing_if = "Option::is_none")]
    readout: Option<crate::PanoramaReadout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tracking: Option<Box<FollowFrame>>,
  },
  Media {
    input: Sample,
    size: Size,
  },
  Geometry {
    asset: Id,
    // Indexed buffers remain available via the object API. A frame response
    // carries the stable asset reference instead of every vertex.
    #[serde(skip)]
    geometry: Arc<Geometry>,
    #[serde(skip)]
    bounds: Bounds3,
    material: Material,
    #[serde(skip_serializing_if = "Option::is_none")]
    texture: Option<Box<Content>>,
  },
  Scene {
    #[serde(skip_serializing_if = "Option::is_none")]
    lighting: Option<SampledLighting>,
    scene: Id,
    at: Time,
    size: Size,
    layers: Vec<Plane>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    links: Vec<RigLink>,
  },
  Filmed {
    clip: Id,
    picture: Box<Picture>,
  },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Plane {
  #[serde(skip_serializing_if = "crate::BlendMode::normal")]
  pub blend: crate::BlendMode,
  #[serde(skip_serializing_if = "crate::BlendSpace::linear")]
  pub blend_space: crate::BlendSpace,
  pub layer: Id,
  pub mesh: Option<Mesh>,
  pub transform: Transform,
  pub opacity: f64,
  pub content: Content,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Sample {
  pub media: Id,
  pub clip: Option<Id>,
  pub at: Time,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AudioSample {
  pub placement: Id,
  pub input: Sample,
  pub local: Time,
  pub gain: f64,
  pub balance: f64,
  #[serde(skip_serializing_if = "crate::sound::no_low_cut")]
  pub low_cut_hz: u16,
  pub channels: [f64; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SoundRegion {
  pub placement: Id,
  pub span: Span,
  pub source: Sample,
  pub gain: f64,
  pub balance: f64,
  #[serde(skip_serializing_if = "crate::sound::no_low_cut")]
  pub low_cut_hz: u16,
  pub envelope: Envelope,
}

impl Content {
  pub fn size(&self) -> Size {
    match self {
      Self::Panorama { .. } => Panorama::GATE,
      Self::Chart { .. } => Size {
        width: 960,
        height: 540,
      },
      Self::Transparent { size } | Self::Media { size, .. } | Self::Scene { size, .. } => *size,
      Self::Geometry { .. } => Size {
        width: 1,
        height: 1,
      },
      Self::Filmed { picture, .. } => picture.size,
    }
  }

  fn collect<'a>(&'a self, inputs: &mut Vec<&'a Sample>) {
    match self {
      Self::Transparent { .. } => {}
      Self::Panorama { input, .. } | Self::Media { input, .. } | Self::Chart { input, .. } => {
        inputs.push(input)
      }
      Self::Geometry { texture, .. } => {
        if let Some(t) = texture {
          t.collect(inputs)
        }
      }
      Self::Scene { layers, .. } => {
        for layer in layers {
          layer.content.collect(inputs)
        }
      }
      Self::Filmed { picture, .. } => picture.collect(inputs),
    }
  }
}

fn collect_post<'a>(post: &'a [ResolvedEffect], inputs: &mut Vec<&'a Sample>) {
  for effect in post {
    if let Some(plane) = effect.overlay() {
      plane.content.collect(inputs);
    }
    if let Some((_, grade)) = effect.grade()
      && let Some(table) = grade.active_table()
    {
      inputs.push(&table.source);
    }
  }
}

impl Picture {
  fn collect<'a>(&'a self, inputs: &mut Vec<&'a Sample>) {
    self.content.collect(inputs);
    collect_post(&self.post, inputs);
  }

  pub fn sources(&self) -> Vec<&Sample> {
    let mut inputs = Vec::new();
    self.collect(&mut inputs);
    inputs
  }
}

/// During an overlap the incoming placement owns the sequence cursor.
/// The outgoing clock continues from the tail of its original full span.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Outgoing {
  pub placement: Id,
  pub picture: Picture,
  pub blend: Blend,
  pub duration: Time,
  pub progress: f64,
}

// Read and preview traversals must agree with the compositor at both
// exact endpoints, even though the incoming cut already owns the cursor.
pub(crate) fn contributing<T>(outgoing: Option<(f64, T)>, incoming: T) -> impl Iterator<Item = T> {
  let progress = outgoing.as_ref().map_or(1., |(v, _)| *v);
  let previous = outgoing.filter(|(v, _)| *v < 1.).map(|(_, t)| t);
  previous
    .into_iter()
    .chain((progress > 0.).then_some(incoming))
}

impl Frame {
  /// Visible shots in compositing order, before the sequence post stack.
  pub fn pictures(&self) -> impl Iterator<Item = (&Id, &Picture)> {
    contributing(
      self
        .transition
        .as_ref()
        .map(|t| (t.progress, (&t.placement, &t.picture))),
      (&self.placement, &self.picture),
    )
  }

  /// Apply monitor overrides to the same contributing shots as pictures().
  pub fn pictures_mut(&mut self) -> impl Iterator<Item = (&Id, &mut Picture)> {
    contributing(
      self
        .transition
        .as_mut()
        .map(|t| (t.progress, (&t.placement, &mut t.picture))),
      (&self.placement, &mut self.picture),
    )
  }

  pub fn sources(&self) -> Vec<&Sample> {
    let mut sources = vec![];
    for (_, picture) in self.pictures() {
      picture.collect(&mut sources);
    }
    collect_post(&self.post, &mut sources);
    sources
  }
}

impl Project {
  pub fn frame(&self, sequence: &Id, at: Time) -> Result<Frame, Error> {
    let seq = self.sequence(sequence)?;
    let current = self.cut_at(sequence, at)?;
    let local = at.sample_since(current.span.start)?;
    let mut evaluator = Evaluator::new(self);
    let transition = if let Some((t, progress)) = current.transition_at(at) {
      let previous = self.placement(sequence, &t.from)?;
      Some(Outgoing {
        placement: t.from.clone(),
        picture: evaluator.picture(&previous.shot, at.sample_since(previous.span.start)?, None)?,
        blend: t.blend,
        duration: t.duration,
        progress,
      })
    } else {
      None
    };
    Ok(Frame {
      sequence: sequence.clone(),
      at,
      size: seq.size,
      placement: current.placement.clone(),
      picture: evaluator.picture(&current.shot, local, None)?,
      transition,
      post: evaluator.post(&seq.post, at)?,
      audio: self.audio(sequence, at)?,
    })
  }

  pub fn audio(&self, sequence: &Id, at: Time) -> Result<Vec<AudioSample>, Error> {
    let mut result = vec![];
    let tracks = &self.sequence(sequence)?.audio;
    for i in self.sound_index(sequence)?.at(at) {
      let sound = &tracks[i];
      if let Some(local) = sound.span.local(at)? {
        let input = self.sample(&sound.source, sound.offset.sample_plus(local)?)?;
        let gain = sound.gain * sound.envelope.at(local, input.at);
        result.push(AudioSample {
          placement: sound.id.clone(),
          input,
          local,
          gain,
          balance: sound.balance,
          low_cut_hz: sound.low_cut_hz,
          channels: channel_gains(gain, sound.balance),
        });
      }
    }
    Ok(result)
  }

  /// Resolve one placement without walking the rest of a long sequence.
  pub fn sound_region(&self, sequence: &Id, placement: &Id) -> Result<SoundRegion, Error> {
    let audio = &self.sequence(sequence)?.audio;
    let i = self
      .sound_position(sequence, placement)
      .ok_or_else(|| invalid(sequence, format!("unknown audio placement '{placement}'")))?;
    self.resolve_sound(&audio[i])
  }

  pub fn sound_regions(&self, sequence: &Id) -> Result<Vec<SoundRegion>, Error> {
    self
      .sequence(sequence)?
      .audio
      .iter()
      .map(|a| self.resolve_sound(a))
      .collect()
  }

  fn resolve_sound(&self, a: &Sound) -> Result<SoundRegion, Error> {
    Ok(SoundRegion {
      placement: a.id.clone(),
      span: a.span,
      source: self.sample(&a.source, a.offset)?,
      gain: a.gain,
      balance: a.balance,
      low_cut_hz: a.low_cut_hz,
      envelope: a.envelope.clone(),
    })
  }

  /// Inspect an individual asset or selection without adding a synthetic
  /// shot to the document. Source inspection has its own local clock.
  pub fn source_at(&self, id: &Id, at: Time) -> Result<Content, Error> {
    self.input_content(id, at, None)
  }

  fn input_content(
    &self,
    id: &Id,
    at: Time,
    pose: Option<Arc<ScenePose>>,
  ) -> Result<Content, Error> {
    if self.duration(id)?.is_some_and(|end| at >= end) {
      return Err(invalid(id, "outside source duration"));
    }
    if let Object::Geometry(geometry) = &self.get(id)?.object {
      return Ok(geometry.preview(id, at, self.bounds[id]));
    }
    if !matches!(
      &self.get(id)?.object,
      Object::Media(_)
        | Object::Title(_)
        | Object::Scene2D(_)
        | Object::Scene3D(_)
        | Object::Clip(_)
    ) {
      return Err(invalid(
        id,
        "expected visual media, a title, geometry, a clip or a scene",
      ));
    }
    Evaluator::new(self).content(id, at, pose)
  }

  /// Resolve the exposed stage of an input, crossing at most one taking
  /// camera and its optional trim. A filmed insert is a separate use.
  pub fn input_scene<'a>(&'a self, source: &'a Id) -> Option<&'a Id> {
    let id = self
      .filmed_input(source)
      .map_or(source, |film| &film.shot.source);
    self.get(id).ok()?.object.stage().map(|_| id)
  }

  /// Map the input clock to the stage clock, including the clip trim
  /// and the camera's time map. Use after resolving the input scene.
  pub fn scene_time(&self, source: &Id, input: Time) -> Result<Time, Error> {
    Ok(match self.filmed_input(source) {
      Some(film) => film.shot.timing(film.shot_at(input)?)?.input,
      None => input,
    })
  }

  /// Only the outermost filming belongs to this input. Do not walk
  /// through a second shot or through a filmed insert in a scene.
  pub fn filmed_input<'a>(&'a self, id: &'a Id) -> Option<FilmedInput<'a>> {
    let (id, span) = match &self.get(id).ok()?.object {
      Object::Shot(shot) => (
        id,
        Span {
          start: Time::ZERO,
          duration: shot.duration,
        },
      ),
      Object::Clip(clip) => (&clip.source, clip.span),
      _ => return None,
    };
    Some(FilmedInput {
      id,
      shot: self.shot(id).ok()?,
      span,
    })
  }

  /// Enter the selected filming for canvas and observer inspection.
  /// Ordinary playback and export keep the rendered clip as a flat input.
  pub fn inspection_picture(&self, id: &Id, at: Time) -> Result<Picture, Error> {
    if let Some(film) = self.filmed_input(id) {
      self.picture(film.id, film.shot_at(at)?)
    } else {
      self.source_picture(id, at)
    }
  }

  /// Inspect any visual source at its own local time. Both thumbnail and
  /// full-size renders use this view, independent of any containing shot.
  pub fn source_picture(&self, id: &Id, at: Time) -> Result<Picture, Error> {
    self.input_picture(id, at, None)
  }

  fn input_picture(
    &self,
    id: &Id,
    at: Time,
    pose: Option<Arc<ScenePose>>,
  ) -> Result<Picture, Error> {
    let entry = self.get(id)?;
    if matches!(entry.object, Object::Shot(_)) {
      return Evaluator::new(self).picture(id, at, pose);
    }
    let content = self.input_content(id, at, pose)?;
    let mut camera = Camera::default();
    if let Content::Panorama { water, .. } = &content {
      camera = camera.for_panorama(water.is_some());
      if content.panorama_frame().is_some() {
        camera = camera
          .with_follow(Some(PanoramaFollow::Ahead))
          .with_auto_zoom(Some(PanoramaProfile::preview().zoom(ZoomResponse::Smooth)));
        camera = self.panorama_view(camera, &content)?;
      }
    }
    if matches!(entry.object, Object::Geometry(_)) {
      camera.pitch = 18.;
      camera.yaw = 28.;
    }
    Ok(Picture {
      shot: id.clone(),
      target: None,
      at,
      size: content.size(),
      camera,
      content,
      post: vec![],
    })
  }

  /// Fit the connected artwork into a square without the shot's crop.
  /// Evaluate the whole rig, including goals outside the branch. Only
  /// the selected descendants contribute pictures and framing bounds.
  /// For a single scene placement, identify its artwork through a fade
  /// without overriding any visibility inside the nested performance.
  pub fn branch_picture(&self, scene: &Id, layer: &Id, at: Time) -> Result<Picture, Error> {
    self.posed_branch(scene, layer, at, None)
  }

  fn posed_branch(
    &self,
    scene: &Id,
    layer: &Id,
    at: Time,
    instance: Option<Arc<ScenePose>>,
  ) -> Result<Picture, Error> {
    let stage = self
      .get(scene)?
      .object
      .stage()
      .ok_or_else(|| invalid(scene, "expected a scene"))?;
    if at >= stage.duration {
      return Err(invalid(scene, "time outside the scene"));
    }
    let indices = self
      .scene_parts(scene)?
      .stack(layer)
      .ok_or_else(|| invalid(scene, format!("unknown layer '{layer}'")))?;
    let view = match indices.as_slice() {
      [i] if self.input_scene(&stage.layers[*i].source).is_some() => StageView::Portrait,
      _ => StageView::Branch,
    };
    let mut content =
      Evaluator::new(self).stage_content(scene, stage, at, indices.into_iter(), view, instance)?;
    // For a single photographed scene show the drawing before the
    // camera and finishing pass. Preserve a group's internal crops,
    // including when only one member happens to be visible.
    if view == StageView::Portrait
      && let Content::Scene { layers, .. } = &mut content
      && let Some(mut plane) = layers.pop()
    {
      match plane.content {
        Content::Filmed { picture, .. } if matches!(picture.content, Content::Scene { .. }) => {
          content = picture.content;
        }
        other => {
          // Retain the placement's orientation and deformation. Its
          // strength and interaction with neighbours belong to the shot.
          plane.content = other;
          plane.opacity = 1.;
          plane.blend = BlendMode::Normal;
          layers.push(plane);
        }
      }
    }
    let size = Size {
      width: 512,
      height: 512,
    };
    let mut camera = Camera::default();
    if let Content::Scene { layers, .. } = &content
      && !layers.is_empty()
    {
      let bounds = Bounds3::placed(layers);
      [camera.x, camera.y, camera.z] =
        std::array::from_fn(|i| 0.5 * (bounds.low[i] + bounds.high[i]));
      let length = (bounds.high[0] - bounds.low[0]).max(bounds.high[1] - bounds.low[1]);
      camera.zoom =
        0.92 * f64::from(size.width) / (length.max(1e-10) * camera.fit(content.size(), size));
    }
    Ok(Picture {
      shot: scene.clone(),
      at,
      size,
      camera,
      target: None,
      content,
      post: vec![],
    })
  }

  /// Frame a single placed model at a scene instant. Its own lighting,
  /// rig, material, deformation and alpha still apply. Leave disabled
  /// instances inspectable without rendering their neighbours.
  pub fn instance_picture(&self, scene: &Id, layer: &Id, at: Time) -> Result<Picture, Error> {
    self.posed_instance(scene, layer, at, None)
  }

  fn posed_instance(
    &self,
    scene: &Id,
    layer: &Id,
    at: Time,
    instance: Option<Arc<ScenePose>>,
  ) -> Result<Picture, Error> {
    let Object::Scene3D(set) = &self.get(scene)?.object else {
      return Err(invalid(scene, "expected a 3D scene"));
    };
    let stage = &set.stage;
    let Some(item) = stage.layers.iter().find(|l| l.id == *layer) else {
      return Err(invalid(scene, format!("unknown layer '{layer}'")));
    };
    if !matches!(self.get(&item.source)?.object, Object::Geometry(_)) {
      return Err(invalid(scene, "expected a geometry layer"));
    }
    let mut eval = Evaluator::new(self);
    let pose = match instance {
      Some(pose) => Some(pose),
      None if self.rig_drives(scene, layer) => Some(eval.pose(scene, at)?),
      None => None,
    };
    let sample = pose.as_deref().and_then(|p| p.get(layer));
    let plane = eval
      .plane(item, at, sample, PlaneMode::Isolated)?
      .ok_or_else(|| invalid(scene, "time outside the layer"))?;

    // Frame the placed bounds, including displaced vertices and off-centre
    // pivots. Do not undo the apparent narrowing of a card as it turns.
    let bounds = plane.inspection_box();
    let size = Size {
      width: 1280,
      height: 720,
    };
    let mut w = bounds.width;
    let mut h = bounds.height;
    for point in plane.model_bounds().corners() {
      let [x, y, _] = plane.transform.point3(point.map(|v| v + 0.5));
      w = w.max(2. * (x - bounds.x).abs());
      h = h.max(2. * (y - bounds.y).abs());
    }
    let mut camera = Camera {
      x: bounds.x,
      y: bounds.y,
      z: bounds.z,
      ..Default::default()
    };
    let extent = (w / f64::from(size.width)).max(h / f64::from(size.height));
    camera.zoom = 0.91 / (extent.max(1e-10) * camera.fit(stage.size, size));
    Ok(Picture {
      shot: scene.clone(),
      at,
      size,
      camera,
      target: None,
      content: Content::Scene {
        scene: scene.clone(),
        at,
        size: stage.size,
        lighting: Some(set.lighting.sample(at)),
        layers: vec![plane],
        links: vec![],
      },
      post: vec![],
    })
  }

  /// Preview an optional gate without writing a shot or applying its post.
  pub fn suggested_picture(&self, id: &Id, at: Time, gate: Option<Size>) -> Result<Picture, Error> {
    let proposal = self.camera_suggestion_at(id, at, gate)?;
    Ok(Picture {
      camera: proposal.camera,
      size: proposal.gate,
      ..self.source_picture(id, at)?
    })
  }

  /// Select the sound in a single recording or saved selection.
  pub fn source_sound(&self, id: &Id) -> Result<Option<SoundRegion>, Error> {
    let input = self.sample(id, Time::ZERO)?;
    if !matches!(
      &self.get(&input.media)?.object,
      Object::Media(Media {
        media: MediaKind::Audio { .. }
          | MediaKind::Panorama {
            has_audio: true,
            ..
          }
          | MediaKind::Video {
            has_audio: true,
            ..
          },
        ..
      })
    ) {
      return Ok(None);
    }
    Ok(Some(SoundRegion {
      placement: id.clone(),
      span: Span {
        start: Time::ZERO,
        duration: self
          .duration(id)?
          .ok_or_else(|| invalid(id, "missing sound duration"))?,
      },
      source: input,
      gain: 1.,
      balance: 0.,
      low_cut_hz: 0,
      envelope: Envelope::default(),
    }))
  }

  pub(crate) fn sample(&self, id: &Id, at: Time) -> Result<Sample, Error> {
    if let Object::Clip(c) = &self.get(id)?.object {
      Ok(Sample {
        media: c.source.clone(),
        clip: Some(id.clone()),
        at: c.span.start.sample_plus(at)?,
      })
    } else {
      Ok(Sample {
        media: id.clone(),
        clip: None,
        at,
      })
    }
  }

  pub fn picture(&self, shot: &Id, at: Time) -> Result<Picture, Error> {
    // Bound expansion of graphs in which repeated placements share inputs.
    Evaluator::new(self).picture(shot, at, None)
  }
}

#[derive(Clone, Copy, PartialEq)]
enum PlaneMode {
  Composited,
  Isolated,
}

#[derive(Clone, Copy, PartialEq)]
enum StageView {
  Full,
  Branch,
  Portrait,
}

struct Evaluator<'a> {
  project: &'a Project,
  remaining: usize,
  poses: BTreeMap<(Id, Time), Arc<ScenePose>>,
}

impl<'a> Evaluator<'a> {
  fn new(project: &'a Project) -> Self {
    Self {
      project,
      remaining: 65_536,
      poses: BTreeMap::new(),
    }
  }

  // The taking camera, contents and repeated views at the same instant
  // share a solution. Nothing survives a frame or a project change.
  fn pose(&mut self, id: &Id, at: Time) -> Result<Arc<ScenePose>, Error> {
    let key = (id.clone(), at);
    if let Some(pose) = self.poses.get(&key) {
      return Ok(pose.clone());
    }
    let pose = self.solve(id, at, None)?;
    self.poses.insert(key, pose.clone());
    Ok(pose)
  }

  fn solve(
    &mut self,
    id: &Id,
    at: Time,
    controls: Option<(&SceneOverrides, Time)>,
  ) -> Result<Arc<ScenePose>, Error> {
    let pose = Arc::new(self.project.pose_with_controls(id, at, controls)?);
    self.remaining = self
      .remaining
      .checked_sub(pose.layers.len())
      .ok_or_else(|| invalid(id, "too many posed layers in one frame"))?;
    Ok(pose)
  }

  fn picture(
    &mut self,
    id: &Id,
    at: Time,
    instance: Option<Arc<ScenePose>>,
  ) -> Result<Picture, Error> {
    let shot = self.project.shot(id)?;
    if at >= shot.duration {
      return Err(invalid(id, "time outside the shot"));
    }
    let source_at = shot.timing(at)?.input;
    let pose = match instance {
      Some(pose) => Some(pose),
      None if shot.needs_pose() => Some(self.pose(&shot.source, source_at)?),
      None => None,
    };
    let target = pose
      .as_deref()
      .zip(shot.tracking.as_ref())
      .map(|(pose, t)| pose.point(&t.target))
      .transpose()?;
    Ok(Picture {
      shot: id.clone(),
      at,
      size: shot.size,
      camera: self.project.camera_with_pose(shot, at, pose.as_deref())?,
      target,
      content: self.content(&shot.source, source_at, pose)?,
      post: self.post(&shot.post, at)?,
    })
  }

  fn post(&mut self, effects: &[Effect], at: Time) -> Result<Vec<ResolvedEffect>, Error> {
    let mut out = Vec::new();
    for effect in effects {
      out.push(match *effect {
        Effect::Grade { ref id, ref grade } => Effect::Grade {
          id: id.clone(),
          grade: Box::new(grade.resolve(at)),
        },
        Effect::Exposure { ref stops } => Effect::Exposure {
          stops: stops.at(at),
        },
        Effect::Saturation { ref amount } => Effect::Saturation {
          amount: amount.at(at),
        },
        Effect::Contrast { ref amount } => Effect::Contrast {
          amount: amount.at(at),
        },
        Effect::Blur { ref sigma } => Effect::Blur {
          sigma: sigma.at(at),
        },
        Effect::Overlay { ref layer } => {
          let Some(plane) = self.plane(layer, at, None, PlaneMode::Composited)? else {
            continue;
          };
          Effect::Overlay {
            layer: Box::new(plane),
          }
        }
      })
    }
    Ok(out)
  }

  fn plane(
    &mut self,
    layer: &Layer,
    at: Time,
    pose: Option<&LayerPose>,
    mode: PlaneMode,
  ) -> Result<Option<Plane>, Error> {
    if !layer.visible && mode == PlaneMode::Composited {
      return Ok(None);
    }
    let Some(local) = layer.span.local(at)? else {
      return Ok(None);
    };
    let (transform, opacity, mesh) = if let Some(p) = pose {
      (p.world, p.opacity, p.mesh.clone())
    } else {
      self.project.layer_at(layer, local)?
    };
    if opacity == 0. && mode == PlaneMode::Composited {
      return Ok(None);
    }
    let time = layer.timing(local)?.input;
    // A controlled placement can share the exact same scene clock with
    // another performance. Solve once outside the default pose cache and
    // pass this solution to both the taking camera and the scene contents.
    let instance = if let Some(controls) = &layer.controls {
      let scene_at = self.project.scene_time(&layer.source, time)?;
      Some(self.solve(&controls.scene, scene_at, Some((controls, local)))?)
    } else {
      None
    };
    let mut content = self.content(&layer.source, time, instance)?;
    if let Content::Geometry {
      material,
      texture,
      geometry,
      bounds,
      ..
    } = &mut content
    {
      if let Some(posed) = pose.and_then(|p| p.deform(geometry)) {
        *bounds = posed.bounds();
        *geometry = Arc::new(posed);
      }
      if let Some(surface) = &layer.material {
        *material = surface.clone();
        if let Some(source) = &surface.texture {
          *texture = Some(Box::new(self.content(source, time, None)?));
        }
      }
    }
    Ok(Some(Plane {
      blend: layer.blend,
      blend_space: layer.blend_space,
      layer: layer.id.clone(),
      transform,
      opacity,
      mesh,
      content,
    }))
  }

  fn stage_content(
    &mut self,
    id: &Id,
    s: &Stage,
    at: Time,
    indices: impl Iterator<Item = usize>,
    view: StageView,
    instance: Option<Arc<ScenePose>>,
  ) -> Result<Content, Error> {
    let posed = match instance {
      Some(pose) => {
        debug_assert!(pose.scene == *id && pose.at == at);
        Some(pose)
      }
      None if s.rig.is_empty() => self.poses.get(&(id.clone(), at)).cloned(),
      None => Some(self.pose(id, at)?),
    };
    let mode = match view {
      StageView::Portrait => PlaneMode::Isolated,
      StageView::Full | StageView::Branch => PlaneMode::Composited,
    };
    let mut layers = Vec::new();
    for i in indices {
      let layer = &s.layers[i];
      if let Some(plane) = self.plane(layer, at, posed.as_ref().map(|p| &p.layers[i]), mode)? {
        layers.push(plane);
      }
    }
    // Stable sort preserves the authored paint order at equal depth.
    layers.sort_by(|a, b| {
      a.transform
        .z
        .partial_cmp(&b.transform.z)
        .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(Content::Scene {
      lighting: self
        .project
        .get(id)?
        .object
        .lighting()
        .map(|l| l.sample(at)),
      scene: id.clone(),
      at,
      size: s.size,
      links: posed
        .filter(|_| view == StageView::Full)
        .map_or_else(Vec::new, |p| p.links.clone()),
      layers,
    })
  }

  fn content(
    &mut self,
    id: &Id,
    at: Time,
    instance: Option<Arc<ScenePose>>,
  ) -> Result<Content, Error> {
    self.remaining = self
      .remaining
      .checked_sub(1)
      .ok_or_else(|| invalid(id, "too many inputs in one frame"))?;
    let input = self.project.sample(id, at)?;
    match &self.project.get(&input.media)?.object {
      Object::Title(title) => Ok(Content::Media {
        input,
        size: title.size,
      }),
      Object::Media(m) => {
        let size = match m.media {
          MediaKind::Lut3d { .. } => {
            return Ok(Content::Chart {
              input,
              space: TableSpace::Srgb,
            });
          }
          MediaKind::Frames(ref frames) => frames.size,
          MediaKind::Panorama {
            water,
            readout,
            ref tracking,
            ..
          } => {
            let tracking = tracking
              .as_ref()
              .and_then(|track| track.sample(input.at))
              .map(Box::new);
            return Ok(Content::Panorama {
              input,
              water,
              readout,
              tracking,
            });
          }
          MediaKind::Video { size, .. } => size,
          MediaKind::Image { size } => size,
          MediaKind::Audio { .. } => return Err(invalid(id, "expected picture input")),
        };
        Ok(Content::Media { input, size })
      }
      Object::Geometry(geometry) => Ok(Content::Geometry {
        asset: id.clone(),
        geometry: geometry.clone(),
        bounds: self.project.bounds[id],
        material: Material::default(),
        texture: None,
      }),
      Object::Scene2D(s) | Object::Scene3D(Scene3D { stage: s, .. }) => {
        self.stage_content(id, s, at, 0..s.layers.len(), StageView::Full, instance)
      }
      Object::Shot(_) => Ok(Content::Filmed {
        clip: id.clone(),
        picture: Box::new(self.picture(&input.media, input.at, instance)?),
      }),
      _ => Err(invalid(id, "unsupported picture input")),
    }
  }
}
