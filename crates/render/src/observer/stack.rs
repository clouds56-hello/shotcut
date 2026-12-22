//! Visual spacing for the root cards of a flat scene. The render graph still
//! samples the original picture and uses its authored paint order.
use super::{Observer, Orbit};
use review_core::{
  Constraint, Content, Id, LinkKind, Object, Picture, Project, RigLink, Size, Stage,
};
use std::collections::BTreeMap;

type Point3 = [f64; 3];

#[derive(Clone, Debug, Default)]
pub(crate) struct Stack {
  scene: Option<Id>,
  slots: usize,
  tracked: Option<Id>,
  offsets: BTreeMap<Id, Point3>,
  // Attachment and aim can coexist on the same layer.
  attachments: BTreeMap<Id, Id>,
  aims: BTreeMap<Id, Id>,
  goals: BTreeMap<Id, Id>,
}

impl Observer {
  /// Display distance between the first and last plates. Keep a small
  /// oblique fan in the face-on view, where pure depth has no projection.
  fn span(self, size: Size) -> Point3 {
    let [right, down, _] = review_core::Camera {
      yaw: self.yaw,
      pitch: self.pitch,
      ..Default::default()
    }
    .axes();
    let length = f64::from(size.width) * f64::from(self.spread) * 1.28;
    let face = (1. - right[2].hypot(down[2]) / 0.45).max(0.);
    let mut v = std::array::from_fn(|i| length * face * (0.32 * right[i] + 0.16 * down[i]));
    v[2] += length;
    v
  }

  /// The part can be hidden or outside its active span. Resolve its slot
  /// from the same authored list as the visible cards.
  pub fn focus_layer(
    self,
    project: &Project,
    scene: &Id,
    id: &Id,
    mut focus: review_core::Transform,
  ) -> review_core::Transform {
    if self.spread > 0.
      && let Ok(entry) = project.get(scene)
      && let Object::Scene2D(stage) = &entry.object
      && let Some(i) = stage.layers.iter().position(|l| l.id == *id)
    {
      let [dx, dy, dz] = offset(self.span(stage.size), i, stage.layers.len());
      focus.x += dx;
      focus.y += dy;
      focus.z += dz;
    }
    focus
  }
}

fn offset(span: Point3, index: usize, count: usize) -> Point3 {
  if count < 2 {
    return [0.; 3];
  }
  let t = index as f64 / (count - 1) as f64 - 0.5;
  span.map(|n| n * t)
}

impl Stack {
  pub fn count(&self) -> usize {
    self.slots
  }

  /// A detached renderer may have only the evaluated picture. Project
  /// playback always includes the full declaration, even after hide or solo.
  pub fn new(picture: &Picture, pose: Observer, project: Option<&Project>) -> Self {
    let Content::Scene {
      scene,
      lighting: None,
      size,
      layers,
      ..
    } = &picture.content
    else {
      return Self::default();
    };
    let stage = project
      .and_then(|p| p.get(scene).ok())
      .and_then(|entry| entry.object.stage());
    let mut stack = Self {
      slots: stage.map_or(layers.len(), |s| s.layers.len()),
      ..Self::default()
    };
    if pose.spread == 0. || stack.count() < 2 {
      return stack;
    }
    let span = pose.span(*size);
    if let Some(stage) = stage {
      stack.populate(stage.layers.iter().map(|l| &l.id), span);
      stack.constraints(stage);
    } else {
      stack.populate(layers.iter().map(|l| &l.layer), span);
    }
    if let Some(project) = project
      && let Ok(entry) = project.get(&picture.shot)
      && let Object::Shot(shot) = &entry.object
    {
      stack.tracked = shot.tracking.as_ref().map(|t| t.target.layer.clone());
    }
    stack.scene = Some(scene.clone());
    stack
  }

  fn populate<'a>(&mut self, layers: impl ExactSizeIterator<Item = &'a Id>, span: Point3) {
    let n = layers.len();
    for (i, id) in layers.enumerate() {
      self.offsets.insert(id.clone(), offset(span, i, n));
    }
  }

  fn constraints(&mut self, stage: &Stage) {
    for c in &stage.rig.constraints {
      let (dest, layer, target) = match c {
        Constraint::Parent { layer, target, .. } | Constraint::Follow { layer, target, .. } => {
          (&mut self.attachments, layer, target)
        }
        Constraint::LookAt { layer, target, .. } => (&mut self.aims, layer, target),
        Constraint::TwoBoneIk { lower, goal, .. } => (&mut self.goals, lower, goal),
      };
      dest.insert(layer.clone(), target.layer.clone());
    }
  }

  pub fn applies(&self, scene: &Id) -> bool {
    self.scene.as_ref() == Some(scene)
  }

  pub fn delta(&self, id: &Id) -> Point3 {
    self.offsets.get(id).copied().unwrap_or_default()
  }

  pub(super) fn tracked(&self, point: Point3) -> Point3 {
    self
      .tracked
      .as_ref()
      .map_or(point, |id| self.shift(id, point))
  }

  pub fn shift(&self, id: &Id, world: Point3) -> Point3 {
    let d = self.delta(id);
    std::array::from_fn(|i| world[i] + d[i])
  }

  pub fn link(&self, link: &RigLink) -> [Point3; 2] {
    let layer = &link.layer;
    let (from, to) = match link.kind {
      LinkKind::Parent | LinkKind::Follow => (self.attachments.get(layer).unwrap_or(layer), layer),
      LinkKind::LookAt => (layer, self.aims.get(layer).unwrap_or(layer)),
      LinkKind::Bone => (layer, layer),
      LinkKind::Unreachable => (layer, self.goals.get(layer).unwrap_or(layer)),
    };
    [self.shift(from, link.from), self.shift(to, link.to)]
  }

  /// Include all reserved slots. Fading, trimming or soloing one card
  /// cannot change the scale of the others.
  pub(super) fn padding(&self, pose: Observer, size: Size, orbit: &Orbit) -> [f64; 2] {
    if self.scene.is_none() {
      return [0.; 2];
    }
    orbit.raw(pose.span(size)).map(|d| d.abs() * 0.5)
  }
}
