use super::*;

/// Identifies a particular use of a controlled scene. Store only the
/// address and the clicked layer time. Each revision supplies its own
/// curves and timing, including any later changes to the same use.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerformanceLink {
  pub owner: Id,
  pub layer: Id,
  pub source: Id,
  pub scene: Id,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub opened: Option<Id>,
  pub local: Time,
}

/// A source sample with an unambiguous clock for the driving layer.
/// Keep the source canvas, without the parent's transform or framing.
pub struct PerformanceSample<'a> {
  project: &'a Project,
  source: &'a Id,
  controls: &'a SceneOverrides,
  input: Time,
  local: Time,
  scene_at: Time,
}

impl PerformanceLink {
  pub fn new(p: &Project, owner: &Id, id: &Id, at: Time) -> Result<Self, Error> {
    let layer = p
      .get(owner)?
      .object
      .layer(id)
      .ok_or_else(|| invalid(owner, format!("unknown layer '{id}'")))?;
    let local = layer
      .span
      .local(at)?
      .ok_or_else(|| invalid(owner, "time outside the layer"))?;
    let controls = layer
      .controls
      .as_ref()
      .ok_or_else(|| invalid(owner, "layer has no local controls"))?;
    Ok(Self {
      owner: owner.clone(),
      layer: id.clone(),
      source: layer.source.clone(),
      scene: controls.scene.clone(),
      opened: None,
      local,
    })
  }

  fn resolve<'a>(&self, p: &'a Project) -> Option<(&'a Layer, &'a SceneOverrides)> {
    let layer = p.get(&self.owner).ok()?.object.layer(&self.layer)?;
    let controls = layer.controls.as_ref()?;
    (layer.source == self.source && controls.scene == self.scene).then_some((layer, controls))
  }

  /// The source on the monitor. The placed source remains the identity
  /// of the occurrence when looking inside a filmed clip.
  pub fn target(&self) -> &Id {
    self.opened.as_ref().unwrap_or(&self.source)
  }

  fn clock<'a>(&self, p: &'a Project, layer: &'a Layer) -> Option<ViewClock<'a>> {
    let Some(opened) = &self.opened else {
      return Some(ViewClock::Placed);
    };
    let film = p.filmed_input(&layer.source)?;
    if film.shot.source != self.scene {
      return None;
    }
    if opened == film.id {
      Some(ViewClock::Camera(film))
    } else if opened == &self.scene {
      Some(ViewClock::Stage(film))
    } else {
      None
    }
  }

  /// Carry the exact selected local sample into the taking camera or
  /// the scene on that camera. Never attach a pose to a sibling.
  pub fn enter(&self, p: &Project, id: &Id, input: Time) -> Option<Self> {
    let mut view = self.clone();
    view.local = self.sample(p, input)?.local();
    view.opened = (id != &self.source).then(|| id.clone());
    view.input_time(p)?;
    Some(view)
  }

  pub fn input_time(&self, p: &Project) -> Option<Time> {
    let (layer, _) = self.resolve(p)?;
    self.clock(p, layer)?.forward(layer, self.local)
  }

  /// Scrubbing stays on the input clock. The shared motion applies
  /// outside the used range, or if a revision has a different input.
  pub fn sample<'a>(&self, p: &'a Project, input: Time) -> Option<PerformanceSample<'a>> {
    let (layer, controls) = self.resolve(p)?;
    let clock = self.clock(p, layer)?;
    let local = clock.local_at(layer, self.local, input)?;
    let (source, scene_at) = match clock {
      ViewClock::Placed => (&layer.source, p.scene_time(&layer.source, input).ok()?),
      ViewClock::Camera(film) => (film.id, film.shot.timing(input).ok()?.input),
      ViewClock::Stage(_) => (&controls.scene, input),
    };
    Some(PerformanceSample {
      project: p,
      source,
      controls,
      input,
      local,
      scene_at,
    })
  }
}

/// Keep the clip trim and the camera's time map intact when looking
/// through them. These clocks wind independently on a held frame.
#[derive(Clone, Copy)]
enum ViewClock<'a> {
  Placed,
  Camera(FilmedInput<'a>),
  Stage(FilmedInput<'a>),
}

impl ViewClock<'_> {
  fn forward(self, layer: &Layer, local: Time) -> Option<Time> {
    if local >= layer.span.duration {
      return None;
    }
    let input = layer.timing(local).ok()?.input;
    match self {
      Self::Placed => Some(input),
      Self::Camera(film) => film.shot_at(input).ok(),
      Self::Stage(film) => film
        .shot
        .timing(film.shot_at(input).ok()?)
        .ok()
        .map(|t| t.input),
    }
  }

  fn local_at(self, layer: &Layer, opened: Time, input: Time) -> Option<Time> {
    // Prefer the instant the user clicked, even inside a hold. If the
    // trim begins mid-hold, the earliest usable instant is its start.
    for local in [opened, Time::ZERO] {
      if self.forward(layer, local) == Some(input) {
        return Some(local);
      }
    }
    let placed = match self {
      Self::Placed => input,
      Self::Camera(film) => film.span.local(input).ok()??,
      Self::Stage(film) => {
        let relative = input.boundary_since(film.shot.offset).ok()?;
        let at = film.shot.time_map.first_at(relative).ok()??;
        film.span.local(at).ok()??
      }
    };
    let relative = placed.boundary_since(layer.offset).ok()?;
    let local = layer.time_map.first_at(relative).ok()??;
    (local < layer.span.duration).then_some(local)
  }
}

impl PerformanceSample<'_> {
  pub fn local(&self) -> Time {
    self.local
  }

  pub fn matches(&self, scene: &Id, at: Time) -> bool {
    self.controls.scene == *scene && self.scene_at == at
  }

  pub fn pose(&self) -> Result<ScenePose, Error> {
    self.project.pose_with_controls(
      &self.controls.scene,
      self.scene_at,
      Some((self.controls, self.local)),
    )
  }

  /// Inspection enters a filmed clip's camera for the canvas and observer.
  pub fn picture(&self, inspect: bool) -> Result<Picture, Error> {
    let pose = Some(Arc::new(self.pose()?));
    let source = self.source;
    if inspect && let Some(film) = self.project.filmed_input(source) {
      return Evaluator::new(self.project).picture(film.id, film.shot_at(self.input)?, pose);
    }
    self.project.input_picture(source, self.input, pose)
  }

  pub fn branch_picture(&self, layer: &Id) -> Result<Picture, Error> {
    self.project.posed_branch(
      &self.controls.scene,
      layer,
      self.scene_at,
      Some(Arc::new(self.pose()?)),
    )
  }

  pub fn instance_picture(&self, layer: &Id) -> Result<Picture, Error> {
    self.project.posed_instance(
      &self.controls.scene,
      layer,
      self.scene_at,
      Some(Arc::new(self.pose()?)),
    )
  }
}
