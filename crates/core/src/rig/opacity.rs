//! Query just the authored opacity channels on one part. Bindings and
//! expressions use the same order and clocks as the full pose solver.
use super::*;
use crate::{Channel, Layer, Project, Property};

pub(crate) struct OpacityTrack<'a> {
  layer: &'a Layer,
  direct: Option<&'a Channel>,
  roles: Vec<(&'a Binding, &'a Channel)>,
  expressions: Vec<(&'a Morph, f64)>,
}

impl<'a> OpacityTrack<'a> {
  pub(crate) fn new(p: &'a Project, owner: &Id, layer: &'a Layer) -> Result<Self, Error> {
    let direct = layer
      .motion
      .as_ref()
      .map(|motion| p.animation(motion))
      .transpose()?
      .and_then(|a| a.channels.iter().find(|c| c.property == Property::Opacity));
    let mut track = Self {
      layer,
      direct,
      roles: vec![],
      expressions: vec![],
    };
    if let Some(plan) = p.rigs.get(owner) {
      let i = plan.indices[&layer.id];
      let rig = &p.get(owner)?.object.stage().expect("compiled stage").rig;
      if plan.nodes[i].role {
        for (cue, indices) in rig.bindings.iter().zip(&plan.bindings) {
          for (c, &target) in p.animation(&cue.motion)?.channels.iter().zip(indices) {
            if target == i && c.property == Property::Opacity {
              track.roles.push((cue, c))
            }
          }
        }
      }
      if let Some(deltas) = plan.opacity.get(&i) {
        for &(index, gain) in deltas {
          track.expressions.push((&rig.morphs[index], gain))
        }
      }
    }
    Ok(track)
  }

  pub(crate) fn constant(&self) -> Option<f64> {
    (self.direct.is_none() && self.roles.is_empty() && self.expressions.is_empty())
      .then_some(self.layer.opacity)
  }

  pub(crate) fn at(
    &self,
    at: Time,
    local: Time,
    instance: Option<(&SceneOverrides, Time)>,
  ) -> Result<f64, Error> {
    let mut base = self
      .direct
      .and_then(|c| c.sample(local))
      .unwrap_or(self.layer.opacity);
    for (cue, channel) in &self.roles {
      if let Some(t) = cue.span.local(at)? {
        let value = channel
          .sample(t.sample_plus(cue.offset)?)
          .expect("validated channel");
        base = cue.mode.factor(base, value);
      }
    }
    let changes = self
      .expressions
      .iter()
      .map(|(morph, gain)| morph.value(at, instance) * morph.strength * gain)
      .sum::<f64>();
    Ok((base + changes).clamp(0., 1.))
  }
}
