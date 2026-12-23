//! Project a scene through the actual clocks of its filmed appearances.
//! The same route can place several independent layer inputs in time.
use super::{Occurrence, Project};
use crate::{Error, Id, Layer, Property, Span, Time, Timing, invalid};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SceneTracks {
  pub sequence: Id,
  pub scene: Id,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub branch: Option<Id>,
  /// Paths from the sequence to this scene, including repeated and
  /// simultaneous uses. Each layer interval refers to one path.
  pub routes: Vec<Occurrence>,
  pub layers: Vec<SceneTrack>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SceneTrack {
  pub layer: Id,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub name: Option<String>,
  pub source: Id,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub texture: Option<Id>,
  pub visible: bool,
  pub intervals: Vec<LayerInterval>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LayerInterval {
  pub route: usize,
  pub span: Span,
  pub enabled: bool,
  pub input_start: Time,
  pub keys: Vec<LayerKey>,
  pub bindings: Vec<BindingInterval>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BindingInterval {
  pub binding: Id,
  pub span: Span,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub animation: Option<Id>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct SceneSample {
  pub scene_at: Time,
  pub layer_at: Time,
  /// The input speed includes the shot and all enclosing edits.
  pub timing: Timing,
}

/// Keys at an exclusive endpoint describe the curve approaching that
/// boundary. The boundary itself is not a playable sample.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LayerKey {
  pub at: Time,
  pub terminal: bool,
  #[serde(flatten)]
  pub source: LayerKeySource,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LayerKeySource {
  Motion {
    property: Property,
  },
  Control {
    control: Id,
  },
  Morph {
    morph: Id,
  },
  Role {
    binding: Id,
    role: Id,
    property: Property,
  },
  Retime,
}

impl Occurrence {
  /// Channels are strictly ordered. Long reusable performances are
  /// often filmed in many short pieces, each showing just a few keys.
  fn in_view<'a, T>(&self, keys: &'a [T], time: impl Fn(&T) -> Time) -> Result<&'a [T], Error> {
    if keys.is_empty() {
      return Ok(keys);
    }
    let last = self.forward(self.span.end()?)?;
    let start = keys.partition_point(|k| time(k) < self.offset);
    let end = keys.partition_point(|k| time(k) <= last);
    Ok(&keys[start..end])
  }

  fn marker(&self, source: Time) -> Result<Option<(Time, bool)>, Error> {
    if let Some(at) = self.sequence_time(source)? {
      return Ok(Some((at, false)));
    }
    let end = self.span.end()?;
    Ok((source == self.forward(end)?).then_some((end, true)))
  }
}

impl SceneTracks {
  pub fn sample(
    &self,
    part: &LayerInterval,
    layer: &Layer,
    at: Time,
  ) -> Result<Option<SceneSample>, Error> {
    if part.span.local(at)?.is_none() {
      return Ok(None);
    }
    let route = self
      .routes
      .get(part.route)
      .ok_or_else(|| invalid(&self.scene, "invalid scene route"))?;
    let Some(stage) = route.input_timing(at)? else {
      return Ok(None);
    };
    let Some(local) = layer.span.local(stage.input)? else {
      return Ok(None);
    };
    let mut timing = layer.timing(local)?;
    timing.speed *= stage.speed;
    timing.holding |= stage.holding;
    // A layer-local timing interval would have the wrong coordinate
    // system for a result expressed on the sequence clock.
    timing.interval = None;
    Ok(Some(SceneSample {
      scene_at: stage.input,
      layer_at: local,
      timing,
    }))
  }
}

struct Budget(usize);

impl Budget {
  fn take(&mut self, scene: &Id) -> Result<(), Error> {
    self.0 = self
      .0
      .checked_sub(1)
      .ok_or_else(|| invalid(scene, "too many scene intervals or motion keys"))?;
    Ok(())
  }
}

impl Project {
  /// All uses of a scene in this sequence, expressed in sequence time.
  /// Hidden scene inputs and off-screen portions remain inspectable.
  pub fn scene_tracks(&self, sequence: &Id, scene: &Id) -> Result<SceneTracks, Error> {
    self.tracks_for(sequence, scene, None)
  }

  /// Resolve a connected set before expanding clocks and keys. Unrelated
  /// layers cannot exhaust the inspection budget of a single subject.
  pub fn tracks_for(
    &self,
    sequence: &Id,
    scene: &Id,
    branch: Option<&Id>,
  ) -> Result<SceneTracks, Error> {
    self.sequence(sequence)?;
    let stage = self
      .get(scene)?
      .object
      .stage()
      .ok_or_else(|| invalid(scene, "expected a scene"))?;
    let indices = if let Some(root) = branch {
      Some(
        self
          .scene_parts(scene)?
          .stack(root)
          .filter(|indices| indices.len() > 1)
          .ok_or_else(|| invalid(scene, format!("layer '{root}' has no attached parts")))?,
      )
    } else {
      None
    };
    let routes = self.trace_occurrences(scene, Some(sequence))?;
    let mut budget = Budget(131_072);
    let mut bound = BTreeMap::<&Id, Vec<_>>::new();
    for binding in &stage.rig.bindings {
      for channel in &self.animation(&binding.motion)?.channels {
        let role = channel
          .target
          .as_ref()
          .ok_or_else(|| invalid(scene, "expected a bound role"))?;
        let target = binding
          .targets
          .get(role)
          .ok_or_else(|| invalid(scene, "unassigned role"))?;
        bound
          .entry(target)
          .or_default()
          .push((binding, role, channel));
      }
    }
    let count = indices.as_ref().map_or(stage.layers.len(), Vec::len);
    let mut layers = Vec::with_capacity(count);
    for slot in 0..count {
      let layer = &stage.layers[indices.as_ref().map_or(slot, |rows| rows[slot])];
      let mut intervals = vec![];
      for (route, owner) in routes.iter().enumerate() {
        budget.take(scene)?;
        let Some(local) = owner.intersect(layer.span)? else {
          continue;
        };
        let mut keys = vec![];
        let mut mark =
          |clock: &Occurrence, at: Time, source: LayerKeySource| -> Result<(), Error> {
            budget.take(scene)?;
            if let Some((at, terminal)) = clock.marker(at)?
              && at >= local.span.start
              && at <= local.span.end()?
            {
              keys.push(LayerKey {
                at,
                terminal: terminal || at == local.span.end()?,
                source,
              });
            }
            Ok(())
          };
        if let Some(motion) = &layer.motion {
          for channel in &self.animation(motion)?.channels {
            for key in local.in_view(&channel.keys, |k| k.at)? {
              mark(
                &local,
                key.at,
                LayerKeySource::Motion {
                  property: channel.property,
                },
              )?;
            }
          }
        }
        if let Some(controls) = &layer.controls {
          for (control, value) in &controls.values {
            for key in local.in_view(value.keys(), |k| k.at)? {
              mark(
                &local,
                key.at,
                LayerKeySource::Control {
                  control: control.clone(),
                },
              )?;
            }
          }
        }
        for morph in &stage.rig.morphs {
          if morph.targets.contains_key(&layer.id) {
            for key in owner.in_view(&morph.keys, |k| k.at)? {
              if key.at >= layer.span.start && key.at <= layer.span.end()? {
                mark(
                  owner,
                  key.at,
                  LayerKeySource::Morph {
                    morph: morph.id.clone(),
                  },
                )?;
              }
            }
          }
        }
        for key in local.in_view(&layer.time_map.0, |k| k.at)? {
          mark(&local, key.at, LayerKeySource::Retime)?;
        }
        let mut bindings = vec![];
        let mut last = None;
        for &(binding, role, channel) in bound.get(&layer.id).into_iter().flatten() {
          let Some(mut clock) = owner.intersect(binding.span)? else {
            continue;
          };
          let start = clock.span.start.max(local.span.start);
          let end = clock.span.end()?.min(local.span.end()?);
          if start >= end {
            continue;
          }
          if last != Some(&binding.id) {
            bindings.push(BindingInterval {
              binding: binding.id.clone(),
              span: Span {
                start,
                duration: end.minus(start)?,
              },
              animation: binding.motion.reference().cloned(),
            });
            last = Some(&binding.id);
          }
          clock.translate(binding.offset)?;
          for key in clock.in_view(&channel.keys, |k| k.at)? {
            mark(
              &clock,
              key.at,
              LayerKeySource::Role {
                binding: binding.id.clone(),
                role: role.clone(),
                property: channel.property,
              },
            )?;
          }
        }
        keys.sort_by(|a, b| (a.at, &a.source).cmp(&(b.at, &b.source)));
        intervals.push(LayerInterval {
          route,
          span: local.span,
          enabled: local.enabled && layer.visible,
          input_start: layer.timing(local.offset)?.input,
          keys,
          bindings,
        });
      }
      intervals.sort_by_key(|i| i.span.start);
      layers.push(SceneTrack {
        layer: layer.id.clone(),
        name: layer.name.clone(),
        source: layer.source.clone(),
        texture: layer.material.as_ref().and_then(|m| m.texture.clone()),
        visible: layer.visible,
        intervals,
      });
    }
    Ok(SceneTracks {
      scene: scene.clone(),
      branch: branch.cloned(),
      sequence: sequence.clone(),
      routes,
      layers,
    })
  }
}
