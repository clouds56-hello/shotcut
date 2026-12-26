//! Signed scene curves are shared by any number of surfaces. A target
//! stores only a delta. The authored grid and its amount remain independent.
use super::*;
use crate::{Geometry, Key, Object, Project, Stage};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Morph {
  pub id: Id,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub name: Option<String>,
  #[serde(default = "unit")]
  pub strength: f64,
  /// Only explicitly exposed morphs can be driven by a containing layer.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub control: Option<ControlRange>,
  pub keys: Vec<Key>,
  #[serde(
    default,
    skip_serializing_if = "BTreeMap::is_empty",
    deserialize_with = "crate::model::unique_ids"
  )]
  pub targets: BTreeMap<Id, MorphTarget>,
  /// Model-local XYZ deltas indexed by the placed geometry's vertex order.
  #[serde(
    default,
    skip_serializing_if = "BTreeMap::is_empty",
    deserialize_with = "crate::model::unique_ids"
  )]
  pub vertex_targets: BTreeMap<Id, VertexTarget>,
  /// Signed changes to the opacity after layer and role animation.
  #[serde(
    default,
    skip_serializing_if = "BTreeMap::is_empty",
    deserialize_with = "crate::model::unique_ids"
  )]
  pub opacity_targets: BTreeMap<Id, f64>,
  /// Add signed offsets to a part's animated local transform.
  #[serde(
    default,
    skip_serializing_if = "BTreeMap::is_empty",
    deserialize_with = "crate::model::unique_ids"
  )]
  pub pose_targets: BTreeMap<Id, PoseTarget>,
}

fn unit() -> f64 {
  1.
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MorphTarget {
  pub columns: u16,
  pub rows: u16,
  pub offsets: Arc<[[f32; 2]]>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MorphSample {
  pub id: Id,
  pub value: f64,
  pub strength: f64,
  pub weight: f64,
}

/// Prepared by layer, with immutable deltas shared with the document.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Contribution<const N: usize> {
  index: usize,
  offsets: Arc<[[f32; N]]>,
}

impl Morph {
  fn peak(&self, id: &Id, duration: Time) -> Result<f64, Error> {
    if self.name.as_ref().is_some_and(|s| s.trim().is_empty())
      || !(0.0..=2.).contains(&self.strength)
      || (self.targets.is_empty()
        && self.vertex_targets.is_empty()
        && self.opacity_targets.is_empty()
        && self.pose_targets.is_empty())
      || !Key::in_range(&self.keys, duration, -1.0..=1.)
    {
      return Err(invalid(
        id,
        format!(
          "invalid morph '{}' name, strength, keys or targets",
          self.id
        ),
      ));
    }
    let peak = match self.control {
      Some(range) => {
        if !range.valid() || !Key::in_range(&self.keys, duration, range.min..=range.max) {
          return Err(invalid(
            id,
            format!("invalid control range for morph '{}'", self.id),
          ));
        }
        // A placement may reach values the default curve never visits.
        range.min.abs().max(range.max.abs())
      }
      None => self.keys.iter().map(|k| k.value.abs()).fold(0., f64::max),
    };
    Ok(peak * self.strength)
  }

  pub(super) fn authored(&self, at: Time) -> f64 {
    Key::sample(&self.keys, at).expect("validated morph keys")
  }

  pub(super) fn value(&self, at: Time, instance: Option<(&SceneOverrides, Time)>) -> f64 {
    instance
      .and_then(|(values, local)| values.sample(&self.id, local))
      .unwrap_or_else(|| self.authored(at))
  }

  pub fn drives(&self, id: &Id) -> bool {
    self.targets.contains_key(id)
      || self.vertex_targets.contains_key(id)
      || self.opacity_targets.contains_key(id)
      || self.pose_targets.contains_key(id)
  }

  pub fn part_count(&self) -> usize {
    self
      .targets
      .keys()
      .chain(self.vertex_targets.keys())
      .chain(self.opacity_targets.keys())
      .chain(self.pose_targets.keys())
      .collect::<std::collections::BTreeSet<_>>()
      .len()
  }

  pub fn label(&self) -> &str {
    self.name.as_deref().unwrap_or(self.id.as_str())
  }
}

impl Plan {
  pub(super) fn compile_morphs(
    &mut self,
    project: &Project,
    id: &Id,
    scene: &Stage,
    spatial: bool,
  ) -> Result<(), Error> {
    let mut names = std::collections::BTreeSet::new();
    let mut bounds = BTreeMap::new();
    let mut model_bounds = BTreeMap::new();
    let mut pose_bounds = BTreeMap::new();
    for (index, m) in scene.rig.morphs.iter().enumerate() {
      if !names.insert(&m.id) {
        return Err(invalid(id, format!("duplicate morph '{}'", m.id)));
      }
      let peak = m.peak(id, scene.duration)?;
      self.compile_pose(id, spatial, index, m, peak, &mut pose_bounds)?;
      for (layer, &delta) in &m.opacity_targets {
        let i = self.index(id, layer)?;
        if !(-1.0..=1.).contains(&delta) || delta == 0. {
          return Err(invalid(
            id,
            format!("invalid opacity target on '{layer}' for morph '{}'", m.id),
          ));
        }
        self.opacity.entry(i).or_default().push((index, delta));
      }
      for (layer, target) in &m.vertex_targets {
        let i = self.index(id, layer)?;
        let source = &project.get(&scene.layers[i].source)?.object;
        let vertices = match source {
          Object::Geometry(model) => match model.as_ref() {
            Geometry::Indexed { vertices, .. } => Some(vertices),
            _ => None,
          },
          _ => None,
        }
        .ok_or_else(|| {
          invalid(
            id,
            format!("morph '{}' requires indexed geometry on '{layer}'", m.id),
          )
        })?;
        if target.offsets.len() != vertices.len() {
          return Err(invalid(
            id,
            format!(
              "morph '{}' does not match the vertex count of '{layer}'",
              m.id
            ),
          ));
        }
        let limit = model_bounds.entry(i).or_insert_with(|| {
          vertices
            .iter()
            .flat_map(|v| v.position.map(|x| f64::from(x.abs())))
            .collect::<Vec<_>>()
        });
        for (bound, delta) in limit.iter_mut().zip(target.offsets.iter().flatten()) {
          *bound += f64::from(delta.abs()) * peak;
          if !delta.is_finite() || *bound > f64::from(Geometry::POSITION_LIMIT) {
            return Err(invalid(
              id,
              format!("morph displacement exceeds the model limit on '{layer}'"),
            ));
          }
        }
        self.vertices.entry(i).or_default().push(Contribution {
          index,
          offsets: target.offsets.clone(),
        });
      }
      for (layer, target) in &m.targets {
        let i = self.index(id, layer)?;
        let mesh = scene.layers[i]
          .mesh
          .as_ref()
          .ok_or_else(|| invalid(id, format!("morph '{}' requires a mesh on '{layer}'", m.id)))?;
        if target.columns != mesh.columns
          || target.rows != mesh.rows
          || target.offsets.len() != mesh.offsets.len()
        {
          return Err(invalid(
            id,
            format!("morph '{}' does not match the grid of '{layer}'", m.id),
          ));
        }
        // Curves interpolate within their key extrema. Reserve the entire
        // rest shape since another animation can drive its amount to one.
        let limit = bounds.entry(i).or_insert_with(|| {
          mesh
            .offsets
            .iter()
            .flatten()
            .map(|v| f64::from(v.abs()))
            .collect::<Vec<_>>()
        });
        for (bound, delta) in limit.iter_mut().zip(target.offsets.iter().flatten()) {
          *bound += f64::from(delta.abs()) * peak;
          if !(0.0..=Mesh::MAX_OFFSET).contains(&delta.abs())
            || *bound > f64::from(Mesh::MAX_OFFSET)
          {
            return Err(invalid(
              id,
              format!("morph displacement exceeds the mesh limit on '{layer}'"),
            ));
          }
        }
        self.morphs.entry(i).or_default().push(Contribution {
          index,
          offsets: target.offsets.clone(),
        });
      }
    }
    Ok(())
  }

  pub(super) fn apply_morphs(
    &self,
    rig: &Rig,
    pose: &mut ScenePose,
    instance: Option<(&SceneOverrides, Time)>,
  ) {
    for m in &rig.morphs {
      let value = m.value(pose.at, instance);
      pose.morphs.push(MorphSample {
        id: m.id.clone(),
        value,
        strength: m.strength,
        weight: value * m.strength,
      });
    }
    for (&layer, targets) in &self.poses {
      let part = &mut pose.layers[layer];
      for &(index, delta) in targets {
        delta.apply(&mut part.animated, pose.morphs[index].weight);
      }
      part.world = part.animated;
    }
    // Saturate only once so opposing controls are independent of order.
    for (&layer, deltas) in &self.opacity {
      let delta = deltas
        .iter()
        .map(|&(index, gain)| pose.morphs[index].weight * gain)
        .sum::<f64>();
      let p = &mut pose.layers[layer];
      p.opacity = (p.opacity + delta).clamp(0., 1.);
    }
    for (&layer, targets) in &self.vertices {
      for t in targets {
        let weight = pose.morphs[t.index].weight;
        if weight != 0. {
          pose.layers[layer].vertex_blends.push(vertices::Blend {
            weight,
            offsets: t.offsets.clone(),
          });
        }
      }
    }
    for (&layer, targets) in &self.morphs {
      let mesh = pose.layers[layer]
        .mesh
        .as_mut()
        .expect("validated morph grid");
      if targets.iter().all(|t| pose.morphs[t.index].weight == 0.) {
        continue;
      }
      // Detach the shared grid only once. Accumulate in full precision
      // before converting to the same vertex format as the renderer.
      for (index, vertex) in Arc::make_mut(&mut mesh.offsets).iter_mut().enumerate() {
        let mut xy = vertex.map(|v| f64::from(v) * mesh.amount);
        for t in targets {
          let weight = pose.morphs[t.index].weight;
          let [dx, dy] = t.offsets[index];
          xy[0] += weight * f64::from(dx);
          xy[1] += weight * f64::from(dy);
        }
        *vertex = xy.map(|v| v as f32);
      }
      mesh.amount = 1.;
    }
  }
}
