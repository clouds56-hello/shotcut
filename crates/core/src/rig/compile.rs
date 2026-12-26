use super::*;
use crate::{Project, Property, Shot, Stage};
use std::collections::{BTreeSet, VecDeque};

/// Indices reference the owning scene's immutable layer and constraint arrays.
/// Compute the schedule once on validation and after each accepted edit.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Plan {
  pub(super) nodes: Vec<Node>,
  pub(super) indices: BTreeMap<Id, usize>,
  pub(super) order: Vec<usize>,
  pub(super) tree_order: Vec<usize>,
  pub(super) grouped: bool,
  pub(super) morphs: BTreeMap<usize, Vec<super::morph::Contribution<2>>>,
  pub(super) vertices: BTreeMap<usize, Vec<super::morph::Contribution<3>>>,
  pub(super) opacity: BTreeMap<usize, Vec<(usize, f64)>>,
  pub(super) poses: BTreeMap<usize, Vec<(usize, PoseTarget)>>,
  pub(super) bindings: Vec<Vec<usize>>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Node {
  pub role: bool,
  pub part: super::parts::Branch,
  pub attachment: Option<usize>,
  pub aim: Option<usize>,
  pub arm: Option<usize>,
}

impl Tracking {
  pub(crate) fn validate(&self, project: &Project, id: &Id, shot: &Shot) -> Result<(), Error> {
    unit_square(id, self.screen)?;
    self.target.check(project, id, shot, "tracking")
  }
}

type Drivers = BTreeMap<(usize, Property), Vec<(Time, Time, Id)>>;

impl Plan {
  pub(crate) fn compile(project: &Project, id: &Id, scene: &Stage) -> Result<Self, Error> {
    let n = scene.layers.len();
    let mut result = Self {
      indices: scene
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| (l.id.clone(), i))
        .collect(),
      nodes: vec![Node::default(); n],
      ..Self::default()
    };
    let mut drivers = Drivers::new();
    let mut names = BTreeSet::new();
    for (i, layer) in scene.layers.iter().enumerate() {
      names.insert(&layer.id);
      if let Some(motion) = &layer.motion {
        for channel in &project.animation(motion)?.channels {
          drivers.entry((i, channel.property)).or_default().push((
            Time::ZERO,
            scene.duration,
            layer.id.clone(),
          ));
        }
      }
    }
    for b in &scene.rig.bindings {
      if !names.insert(&b.id) {
        return Err(invalid(
          id,
          format!("duplicate binding or layer '{}'", b.id),
        ));
      }
      result
        .bindings
        .push(result.bind(project, id, scene, b, &mut drivers)?);
    }
    for &index in result.bindings.iter().flatten() {
      result.nodes[index].role = true;
    }
    for (&(i, p), spans) in drivers.iter_mut() {
      spans.sort_unstable();
      for pair in spans.windows(2) {
        if pair[0].1 > pair[1].0 {
          return Err(invalid(
            id,
            format!(
              "overlapping drivers '{}' and '{}' for {:?} on '{}'",
              pair[0].2, pair[1].2, p, scene.layers[i].id
            ),
          ));
        }
      }
    }
    let spatial = project.get(id)?.object.lighting().is_some();
    result.compile_morphs(project, id, scene, spatial)?;
    result.constraints(id, scene, &drivers, spatial)?;
    result.arrange_parts();
    Ok(result)
  }

  pub(super) fn index(&self, id: &Id, key: &Id) -> Result<usize, Error> {
    self
      .indices
      .get(key)
      .copied()
      .ok_or_else(|| invalid(id, format!("missing rig layer '{key}'")))
  }

  fn bind(
    &self,
    project: &Project,
    id: &Id,
    scene: &Stage,
    binding: &Binding,
    drivers: &mut Drivers,
  ) -> Result<Vec<usize>, Error> {
    let issue = |message: &str| invalid(id, format!("binding '{}': {message}", binding.id));
    let end = binding.span.end()?;
    if binding.span.duration == Time::ZERO || end > scene.duration {
      return Err(issue("cue must fit the scene"));
    }
    if matches!(binding.motion, crate::Motion::Input { .. }) {
      return Err(issue("input-time animation needs a shot camera"));
    }
    let a = project.animation(&binding.motion)?;
    a.validate(id)?;
    if binding.offset >= a.duration {
      return Err(issue("offset must lie inside the animation"));
    }
    let mut used = BTreeSet::new();
    let mut indices = vec![];
    for c in &a.channels {
      let role = c
        .target
        .as_ref()
        .ok_or_else(|| issue("expected a named target on every channel"))?;
      let target = binding
        .targets
        .get(role)
        .ok_or_else(|| issue(&format!("missing target for role '{role}'")))?;
      let i = self.index(id, target)?;
      let layer = &scene.layers[i];
      if !c.property.compatible(Some(layer))
        || (c.property.needs_space(false) && project.get(id)?.object.lighting().is_none())
      {
        return Err(issue(&format!(
          "cannot drive {:?} on layer '{target}'",
          c.property
        )));
      }
      if binding.mode == BindingMode::Relative {
        for k in &c.keys {
          let extent = match c.property {
            Property::Width => Some(layer.transform.width),
            Property::Height => Some(layer.transform.height),
            Property::Depth => Some(layer.transform.depth),
            _ => None,
          };
          if extent.is_some_and(|base| k.value * base > 1e7 || k.value * base <= 0.) {
            return Err(issue(&format!("relative size out of range on '{target}'")));
          }
        }
      }
      drivers.entry((i, c.property)).or_default().push((
        binding.span.start,
        end,
        binding.id.clone(),
      ));
      indices.push(i);
      used.insert(role);
    }
    if let Some(extra) = binding.targets.keys().find(|k| !used.contains(k)) {
      return Err(issue(&format!("unused role '{extra}'")));
    }
    Ok(indices)
  }

  fn constraints(
    &mut self,
    id: &Id,
    scene: &Stage,
    drivers: &Drivers,
    spatial: bool,
  ) -> Result<(), Error> {
    let mut parents = vec![vec![]; self.nodes.len()];
    let conflict = |i: usize| {
      invalid(
        id,
        format!("conflicting constraints on layer '{}'", scene.layers[i].id),
      )
    };
    let driven = |i: usize, property| -> Result<(), Error> {
      let shifted = self.poses.get(&i).is_some_and(|targets| {
        targets
          .iter()
          .any(|(_, target)| target.channels().any(|(axis, _)| axis == property))
      });
      if drivers.contains_key(&(i, property)) || shifted {
        return Err(invalid(
          id,
          format!(
            "constraint and animation both control {:?} on '{}'",
            property, scene.layers[i].id
          ),
        ));
      }
      Ok(())
    };
    for (k, link) in scene.rig.constraints.iter().enumerate() {
      let resolve = |a: &Anchor| -> Result<usize, Error> {
        let index = self.index(id, &a.layer)?;
        a.check_position(id, spatial, &scene.layers[index])?;
        Ok(index)
      };
      match link {
        Constraint::Parent {
          layer,
          target,
          pivot,
        }
        | Constraint::Follow {
          layer,
          target,
          pivot,
        } => {
          let i = self.index(id, layer)?;
          unit_square(id, *pivot)?;
          let p = resolve(target)?;
          parents[i].push(p);
          let node = &mut self.nodes[i];
          let via = if matches!(link, Constraint::Parent { .. }) {
            Attachment::Parent
          } else {
            Attachment::Follow
          };
          node.part.parent = Some((p, via));
          if node.attachment.replace(k).is_some() || node.arm.is_some() {
            return Err(conflict(i));
          }
        }
        Constraint::LookAt {
          layer,
          target,
          offset,
        } => {
          let i = self.index(id, layer)?;
          parents[i].push(resolve(target)?);
          driven(i, Property::Rotation)?;
          if spatial {
            driven(i, Property::Yaw)?;
          }
          let node = &mut self.nodes[i];
          if node.aim.replace(k).is_some() || node.arm.is_some() {
            return Err(conflict(i));
          }
          if !(-1e7..=1e7).contains(offset) {
            return Err(invalid(id, "invalid look-at offset"));
          }
        }
        Constraint::TwoBoneIk {
          upper,
          lower,
          root,
          goal,
          ..
        } => {
          let a = self.index(id, upper)?;
          let b = self.index(id, lower)?;
          let from = resolve(root)?;
          let to = resolve(goal)?;
          // Both world transforms are computed as a unit when the upper
          // segment is visited. Descendants wait for their own segment.
          parents[a].extend([from, to]);
          parents[b].push(a);
          self.nodes[a].part.parent = Some((from, Attachment::IkRoot));
          self.nodes[b].part.parent = Some((a, Attachment::IkJoint));
          for i in [a, b] {
            for p in [Property::X, Property::Y, Property::Rotation] {
              driven(i, p)?;
            }
            if spatial {
              driven(i, Property::Pitch)?;
              driven(i, Property::Yaw)?;
              let transform = scene.layers[i].transform;
              if transform.pitch != 0. || transform.yaw != 0. {
                return Err(invalid(id, "two-bone IK uses the XY plane"));
              }
            }
            let node = &mut self.nodes[i];
            if node.arm.replace(k).is_some() || node.attachment.is_some() || node.aim.is_some() {
              return Err(conflict(i));
            }
          }
        }
      }
    }
    let mut pending = VecDeque::new();
    let mut children = vec![vec![]; parents.len()];
    let mut degree = Vec::with_capacity(parents.len());
    for (i, deps) in parents.iter().enumerate() {
      if deps.is_empty() {
        pending.push_back(i)
      }
      degree.push(deps.len());
      for &parent in deps {
        children[parent].push(i);
      }
    }
    while let Some(i) = pending.pop_front() {
      self.order.push(i);
      for &child in &children[i] {
        degree[child] -= 1;
        if degree[child] == 0 {
          pending.push_back(child)
        }
      }
    }
    if let Some(mut i) = degree.iter().position(|&d| d != 0) {
      let mut visited = BTreeMap::new();
      let mut path = vec![];
      loop {
        if let Some(index) = visited.insert(i, path.len()) {
          path.push(scene.layers[i].id.as_str());
          return Err(invalid(
            id,
            format!("rig cycle: {}", path[index..].join(" -> ")),
          ));
        }
        path.push(scene.layers[i].id.as_str());
        i = *parents[i]
          .iter()
          .find(|&&p| degree[p] > 0)
          .expect("unresolved dependency");
      }
    }
    Ok(())
  }
}

impl Plan {
  /// Controllers whose transforms can affect this world point. Both IK
  /// lengths contribute to both segments even though solve visits the
  /// upper segment first. No recursion on long attachment chains.
  pub(crate) fn pose_inputs<'a>(&self, stage: &'a Stage, target: &'a Id) -> BTreeSet<&'a Id> {
    let mut affected = BTreeSet::new();
    let mut pending = vec![target];
    while let Some(id) = pending.pop() {
      if !affected.insert(id) {
        continue;
      }
      let node = &self.nodes[self.indices[id]];
      for index in [node.attachment, node.aim, node.arm].into_iter().flatten() {
        match &stage.rig.constraints[index] {
          Constraint::Parent { target, .. }
          | Constraint::Follow { target, .. }
          | Constraint::LookAt { target, .. } => pending.push(&target.layer),
          Constraint::TwoBoneIk {
            upper,
            lower,
            root,
            goal,
            ..
          } => pending.extend([upper, lower, &root.layer, &goal.layer]),
        }
      }
    }
    affected
  }
}
