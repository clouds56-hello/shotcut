//! A scene owns its rig. Each placement can independently drive a selected
//! subset of morphs without copying artwork or changing other performances.
use super::*;
use crate::{Layer, Project, Scalar};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlRange {
  pub min: f64,
  pub max: f64,
}

impl ControlRange {
  pub(super) fn valid(self) -> bool {
    self.min >= -1. && self.max <= 1. && self.min < self.max
  }
}

/// Bind overrides to a specific definition. Replacing the input with a
/// different scene must never silently retarget identically named controls.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneOverrides {
  pub scene: Id,
  #[serde(deserialize_with = "crate::model::unique_ids")]
  pub values: BTreeMap<Id, Scalar>,
}

impl SceneOverrides {
  pub(super) fn sample(&self, control: &Id, local: Time) -> Option<f64> {
    self.values.get(control).map(|curve| curve.at(local))
  }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LayerControls {
  pub scene: Id,
  pub scene_at: Time,
  pub local: Time,
  pub controls: Vec<ControlSample>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ControlSample {
  pub id: Id,
  pub name: String,
  pub range: ControlRange,
  /// Default curve on the shared scene clock before applying any override.
  pub authored: f64,
  pub value: f64,
  pub strength: f64,
  pub weight: f64,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub custom: Option<Scalar>,
}

impl Layer {
  pub(crate) fn set_control(
    &mut self,
    owner: &Id,
    scene: &Id,
    control: &Id,
    value: Option<&Scalar>,
  ) -> Result<(), Error> {
    if self
      .controls
      .as_ref()
      .is_some_and(|set| set.scene != *scene)
    {
      return Err(invalid(
        owner,
        format!("wrong control scene for layer '{}'", self.id),
      ));
    }
    if let Some(value) = value {
      self
        .controls
        .get_or_insert_with(|| SceneOverrides {
          scene: scene.clone(),
          values: BTreeMap::new(),
        })
        .values
        .insert(control.clone(), value.clone());
    } else {
      let Some(set) = &mut self.controls else {
        return Err(invalid(owner, format!("no override for '{control}'")));
      };
      if set.values.remove(control).is_none() {
        return Err(invalid(owner, format!("no override for '{control}'")));
      }
      if set.values.is_empty() {
        self.controls = None;
      }
    }
    Ok(())
  }
}

impl Project {
  /// Only a directly placed scene or the scene filmed by a placed clip
  /// exposes controls. Never search descendants by a common morph ID.
  fn control_scene<'a>(&'a self, layer: &'a Layer) -> Option<&'a Id> {
    let id = self
      .filmed_input(&layer.source)
      .map_or(&layer.source, |film| &film.shot.source);
    self.get(id).ok()?.object.stage().map(|_| id)
  }

  pub(crate) fn validate_controls(
    &self,
    owner: &Id,
    layer: &Layer,
    controls: &SceneOverrides,
  ) -> Result<(), Error> {
    if controls.values.is_empty() || self.control_scene(layer) != Some(&controls.scene) {
      return Err(invalid(
        owner,
        format!("invalid controls for layer '{}'", layer.id),
      ));
    }
    let scene = self
      .get(&controls.scene)?
      .object
      .stage()
      .expect("direct scene");
    for (id, value) in &controls.values {
      let range = scene
        .rig
        .morphs
        .iter()
        .find(|m| m.id == *id)
        .and_then(|m| m.control)
        .ok_or_else(|| {
          invalid(
            owner,
            format!("control '{id}' is not exposed on '{}'", layer.id),
          )
        })?;
      if !value.valid(layer.span.duration, range.min..=range.max) {
        return Err(invalid(
          owner,
          format!("invalid value or keys for control '{id}' on '{}'", layer.id),
        ));
      }
    }
    Ok(())
  }

  pub(crate) fn control_time(&self, layer: &Layer, input: Time) -> Result<Time, Error> {
    Ok(match self.filmed_input(&layer.source) {
      Some(film) => film.shot.timing(film.shot_at(input)?)?.input,
      None => input,
    })
  }

  /// Read only public controls at a time on the owning scene, shot or
  /// sequence. Curves on a layer keep running while its input is held.
  pub fn layer_controls(
    &self,
    id: &Id,
    layer: &Id,
    at: Time,
  ) -> Result<Option<LayerControls>, Error> {
    let layer = self
      .get(id)?
      .object
      .layer(layer)
      .ok_or_else(|| invalid(id, format!("unknown layer '{layer}'")))?;
    let Some(scene) = self.control_scene(layer) else {
      return Ok(None);
    };
    let local = layer
      .span
      .local(at)?
      .ok_or_else(|| invalid(id, "time outside the layer"))?;
    let scene_at = self.control_time(layer, layer.timing(local)?.input)?;
    let rig = &self.get(scene)?.object.stage().expect("direct scene").rig;
    let controls = rig
      .morphs
      .iter()
      .filter_map(|m| {
        let range = m.control?;
        let authored = m.authored(scene_at);
        let custom = layer
          .controls
          .as_ref()
          .and_then(|c| c.values.get(&m.id))
          .cloned();
        let value = custom.as_ref().map_or(authored, |v| v.at(local));
        Some(ControlSample {
          id: m.id.clone(),
          name: m.label().to_owned(),
          range,
          authored,
          value,
          strength: m.strength,
          weight: value * m.strength,
          custom,
        })
      })
      .collect();
    Ok(Some(LayerControls {
      scene: scene.clone(),
      scene_at,
      local,
      controls,
    }))
  }
}
