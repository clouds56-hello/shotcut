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
  pub local: Time,
}

/// A source sample with an unambiguous clock for the driving layer.
/// Keep the source canvas, without the parent's transform or framing.
pub struct PerformanceSample<'a> {
  project: &'a Project,
  layer: &'a Layer,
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
      local,
    })
  }

  fn resolve<'a>(&self, p: &'a Project) -> Option<(&'a Layer, &'a SceneOverrides)> {
    let layer = p.get(&self.owner).ok()?.object.layer(&self.layer)?;
    let controls = layer.controls.as_ref()?;
    (layer.source == self.source && controls.scene == self.scene).then_some((layer, controls))
  }

  /// A hold has more than one possible layer time. Prefer the exact
  /// instant that opened this source, even after seeking away and back.
  pub fn input_time(&self, p: &Project) -> Option<Time> {
    let (layer, _) = self.resolve(p)?;
    if self.local >= layer.span.duration {
      return None;
    }
    Some(layer.timing(self.local).ok()?.input)
  }

  /// Scrubbing stays on the input clock. The shared motion applies
  /// outside the used range, or if a revision has a different input.
  pub fn sample<'a>(&self, p: &'a Project, input: Time) -> Option<PerformanceSample<'a>> {
    let (layer, controls) = self.resolve(p)?;
    let local = if self.local < layer.span.duration && layer.timing(self.local).ok()?.input == input
    {
      self.local
    } else {
      let relative = input.boundary_since(layer.offset).ok()?;
      layer.time_map.first_at(relative).ok()??
    };
    if local >= layer.span.duration {
      return None;
    }
    let scene_at = p.control_time(layer, input).ok()?;
    Some(PerformanceSample {
      project: p,
      layer,
      controls,
      input,
      local,
      scene_at,
    })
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
    let source = &self.layer.source;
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
