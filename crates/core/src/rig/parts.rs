//! Inspect the positional hierarchy independently of painter order and time.
//! A goal or a look target may belong to another subject. They contribute to
//! the solve, but never pull the target into the other subject's limb.
use super::{Constraint, Plan};
use crate::{Error, Id, Project, Stage, invalid};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Attachment {
  Parent,
  Follow,
  IkRoot,
  IkJoint,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Branch {
  pub parent: Option<(usize, Attachment)>,
  order: usize,
  root: usize,
  depth: usize,
  descendants: usize,
}

impl Plan {
  /// The dependency order is already acyclic and includes every positional
  /// edge. Accumulate sizes in reverse, then flatten in stack order within
  /// each sibling set. Deeply nested chains never need the call stack.
  pub(super) fn arrange_parts(&mut self) {
    for &i in &self.order {
      let (root, depth) = self.nodes[i].part.parent.map_or((i, 0), |(p, _)| {
        let part = &self.nodes[p].part;
        (part.root, part.depth + 1)
      });
      self.nodes[i].part.root = root;
      self.nodes[i].part.depth = depth;
    }
    for &i in self.order.iter().rev() {
      if let Some((p, _)) = self.nodes[i].part.parent {
        self.nodes[p].part.descendants += self.nodes[i].part.descendants + 1;
      }
    }
    let mut children = vec![Vec::new(); self.nodes.len()];
    let mut pending = vec![];
    for (i, node) in self.nodes.iter().enumerate() {
      match node.part.parent {
        Some((p, _)) => children[p].push(i),
        None => pending.push(i),
      }
    }
    self.grouped = pending.len() < self.nodes.len();
    while let Some(i) = pending.pop() {
      self.nodes[i].part.order = self.tree_order.len();
      self.tree_order.push(i);
      pending.append(&mut children[i]);
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ScenePart<'a> {
  /// Index in the stage and in its sampled pose, valid for this snapshot only.
  #[serde(skip)]
  pub index: usize,
  /// Display position in the complete, unfolded hierarchy.
  #[serde(skip)]
  pub order: usize,
  pub layer: &'a Id,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub name: Option<&'a str>,
  pub source: &'a Id,
  pub visible: bool,
  pub parent: Option<&'a Id>,
  pub via: Option<Attachment>,
  pub root: &'a Id,
  pub depth: usize,
  pub descendants: usize,
  pub goal: Option<&'a Id>,
  pub look_at: Option<&'a Id>,
}

impl ScenePart<'_> {
  /// The part and its attached descendants in the complete hierarchy.
  /// Only compare these positions within the same scene snapshot.
  pub fn branch_range(self) -> std::ops::Range<usize> {
    self.order..self.order + 1 + self.descendants
  }
}

#[derive(Clone, Copy)]
pub struct SceneParts<'a> {
  stage: &'a Stage,
  plan: Option<&'a Plan>,
}

impl Project {
  pub fn scene_parts(&self, scene: &Id) -> Result<SceneParts<'_>, Error> {
    let stage = self
      .get(scene)?
      .object
      .stage()
      .ok_or_else(|| invalid(scene, "expected a scene"))?;
    Ok(SceneParts {
      stage,
      plan: self.rigs.get(scene),
    })
  }
}

impl<'a> SceneParts<'a> {
  pub fn bindings(self) -> &'a [super::Binding] {
    &self.stage.rig.bindings
  }

  pub fn grouped(self) -> bool {
    self.plan.is_some_and(|p| p.grouped)
  }

  pub fn get(self, layer: &Id) -> Option<ScenePart<'a>> {
    let i = match self.plan {
      Some(p) => *p.indices.get(layer)?,
      None => self.stage.layers.iter().position(|l| l.id == *layer)?,
    };
    Some(self.part(i))
  }

  /// The requested part and every layer attached through its position.
  pub fn branch(self, layer: &Id) -> Option<impl ExactSizeIterator<Item = ScenePart<'a>>> {
    let range = self.get(layer)?.branch_range();
    Some(self.rows().skip(range.start).take(range.len()))
  }

  /// Return this branch in authored stack order, independent of its
  /// disclosure order and the animated depths of the current pose.
  pub(crate) fn stack(self, layer: &Id) -> Option<Vec<usize>> {
    let mut indices = self
      .branch(layer)?
      .map(|part| part.index)
      .collect::<Vec<_>>();
    indices.sort_unstable();
    Some(indices)
  }

  /// Parents precede their descendants. Siblings follow the front to back
  /// order of the inspector even when their animated depths cross.
  pub fn rows(self) -> impl ExactSizeIterator<Item = ScenePart<'a>> {
    let count = self.stage.layers.len();
    (0..count).map(move |i| self.part(self.plan.map_or(count - 1 - i, |p| p.tree_order[i])))
  }

  fn part(self, i: usize) -> ScenePart<'a> {
    let stage = self.stage;
    let layer = &stage.layers[i];
    let node = self.plan.map(|p| &p.nodes[i]);
    let parent = node.and_then(|n| n.part.parent);
    let target = |index| match &stage.rig.constraints[index] {
      Constraint::LookAt { target, .. } => Some(&target.layer),
      Constraint::TwoBoneIk { goal, .. } => Some(&goal.layer),
      _ => None,
    };
    ScenePart {
      index: i,
      order: node.map_or_else(|| stage.layers.len() - 1 - i, |n| n.part.order),
      layer: &layer.id,
      name: layer.name.as_deref(),
      source: &layer.source,
      visible: layer.visible,
      parent: parent.map(|(p, _)| &stage.layers[p].id),
      via: parent.map(|(_, kind)| kind),
      root: &stage.layers[node.map_or(i, |n| n.part.root)].id,
      depth: node.map_or(0, |n| n.part.depth),
      descendants: node.map_or(0, |n| n.part.descendants),
      goal: node.and_then(|n| n.arm).and_then(target),
      look_at: node.and_then(|n| n.aim).and_then(target),
    }
  }
}
