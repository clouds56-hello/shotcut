//! Signed scene curves are shared by any number of surfaces. A target
//! stores only a delta. The authored grid and its amount remain independent.
use super::*;
use crate::{Key, Stage};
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
  #[serde(deserialize_with = "crate::model::unique_ids")]
  pub targets: BTreeMap<Id, MorphTarget>,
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
pub(super) struct Contribution {
  index: usize,
  offsets: Arc<[[f32; 2]]>,
}

impl Morph {
  fn peak(&self, id: &Id, duration: Time) -> Result<f64, Error> {
    if self.name.as_ref().is_some_and(|s| s.trim().is_empty())
      || !(0.0..=2.).contains(&self.strength)
      || self.targets.is_empty()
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

  pub fn label(&self) -> &str {
    self.name.as_deref().unwrap_or(self.id.as_str())
  }
}

impl Plan {
  pub(super) fn compile_morphs(&mut self, id: &Id, scene: &Stage) -> Result<(), Error> {
    let mut names = std::collections::BTreeSet::new();
    let mut bounds = BTreeMap::new();
    for (index, m) in scene.rig.morphs.iter().enumerate() {
      if !names.insert(&m.id) {
        return Err(invalid(id, format!("duplicate morph '{}'", m.id)));
      }
      let peak = m.peak(id, scene.duration)?;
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
      let value = instance
        .and_then(|(values, local)| values.sample(&m.id, local))
        .unwrap_or_else(|| m.authored(pose.at));
      pose.morphs.push(MorphSample {
        id: m.id.clone(),
        value,
        strength: m.strength,
        weight: value * m.strength,
      });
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
