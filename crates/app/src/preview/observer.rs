//! Scheduling for Scene inspection. One pair is on screen while the
//! worker draws its replacement. The model holds the newest input, so
//! later mouse moves need neither a queue of their own nor a cancellation.
use super::{Id, Model, Observer, Project};
use std::time::{Duration, Instant};

/// A shot can have been rebuilt on another stage. Pair its retained
/// layers by identity and input. Names and local IDs alone are ambiguous.
pub(crate) fn matching_layer(
  from: &Project,
  to: &Project,
  shot: &Id,
  part: &(Id, Id),
) -> Option<(Id, Id)> {
  let (scene, id) = part;
  if from.shot(shot).ok()?.source != *scene {
    return None;
  }
  let other = &to.shot(shot).ok()?.source;
  let previous = from.get(scene).ok()?.object.layer(id)?;
  let next = to.get(other).ok()?.object.layer(id)?;
  if scene != other && previous.source != next.source {
    return None;
  }
  Some((other.clone(), id.clone()))
}

/// A rebuilt stage can preserve a layer with the same ID and input.
/// Use the same identity for its outline and its numeric readout.
pub(crate) fn displayed_part(
  m: &Model,
  guides: &review_render::Guides,
  reference: bool,
) -> Option<(Id, Id)> {
  let part = m.expanded_layer.as_ref()?;
  if reference
    && let Some(other) = &m.reference
    && let Some(link) = matching_layer(&m.project, &other.project, &guides.shot, part)
  {
    return Some(link);
  }
  Some(part.clone())
}

#[derive(serde::Serialize)]
pub(crate) struct LayerDepth {
  pub scene: Id,
  pub layer: Id,
  pub spatial: bool,
  #[serde(flatten)]
  pub point: review_core::PointDepth,
}

impl super::Preview {
  pub(crate) fn layer_depth(&self, m: &Model, reference: bool) -> Option<LayerDepth> {
    if !m.observing() || (reference && m.reference.is_none()) {
      return None;
    }
    let frame = self.image(reference)?.as_ref().ok()?;
    let super::Overlay::Scene(guides, _) = &frame.overlay else {
      return None;
    };
    let (scene, layer) = displayed_part(m, guides, reference)?;
    let point = guides.layer_depth(&scene, &layer)?;
    Some(LayerDepth {
      scene,
      layer,
      point,
      spatial: guides.spatial,
    })
  }
}

/// The controls shared by both panes. Focus and motion bounds are
/// evaluated independently in the pictures for each side.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct ViewAngle {
  pub yaw: f64,
  pub pitch: f64,
  pub zoom: f64,
  pub spread: f32,
  pub include_camera: bool,
}

impl From<Observer> for ViewAngle {
  fn from(pose: Observer) -> Self {
    Self {
      yaw: pose.yaw,
      pitch: pose.pitch,
      zoom: pose.zoom,
      spread: pose.spread,
      include_camera: pose.include_camera,
    }
  }
}

impl ViewAngle {
  pub(super) fn requested(model: &Model) -> Option<Self> {
    model.observing().then(|| model.pose().into())
  }
}

// Wheel and socket input have no mouse-up. A short quiet period avoids
// rebuilding 400 ms of projections between successive changes. It never
// delays the current image or changes the user's resolution.
const QUIET: Duration = Duration::from_millis(120);

#[derive(Default)]
pub(super) struct Orbit {
  pub scheduled: Option<ViewAngle>,
  pub look: Option<crate::model::Look>,
  pub rendering: bool,
  last_move: Option<Instant>,
}

impl Orbit {
  pub fn schedule(&mut self, next: Option<ViewAngle>, look: Option<&crate::model::Look>) -> bool {
    debug_assert!(!self.rendering);
    let reframed = self.look.as_ref() != look;
    if reframed {
      self.look = look.cloned();
    }
    let changed = reframed || self.scheduled.is_some() && self.scheduled != next;
    self.scheduled = next;
    self.rendering = reframed || changed && next.is_some();
    if self.rendering {
      self.last_move = Some(Instant::now());
    }
    changed
  }

  pub fn active(&self) -> bool {
    self.rendering || self.last_move.is_some_and(|t| t.elapsed() < QUIET)
  }

  pub fn lookahead(&self, limit: u64) -> u64 {
    if self.rendering {
      0
    } else if self.active() {
      limit.min(1)
    } else {
      limit
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_same_shot_can_retain_a_layer_when_rebuilt_on_a_new_stage() -> anyhow::Result<()> {
    use review_core::{Edit, Time};
    use serde_json::json;
    let make = |stage: &str, input: &str| -> anyhow::Result<Project> {
      let size = json!({"width":64,"height":32});
      let duration = Time::seconds(1);
      let edits: Vec<Edit> = serde_json::from_value(json!([
        {"op":"create","id":input,"name":"Illustration","object":{"kind":"media","path":"panel.png","media":{"kind":"image","size":size}}},
        {"op":"create","id":stage,"name":"Room","object":{"kind":"scene_2d","size":size,"duration":duration,
          "layers":[{"id":"panel","source":input,"span":{"start":Time::ZERO,"duration":duration},"transform":size}]}},
        {"op":"create","id":"view","name":"Through the doorway","object":{"kind":"shot","source":stage,"size":size,"duration":duration}}
      ]))?;
      Ok(Project::default().edit(&edits)?)
    };
    let a = make("flat", "art")?;
    let b = make("set", "art")?;
    let c = make("set", "other")?;
    let shot = "view".parse::<Id>().unwrap();
    let old = ("flat".parse().unwrap(), "panel".parse().unwrap());
    let new = ("set".parse().unwrap(), "panel".parse().unwrap());
    assert_eq!(matching_layer(&a, &b, &shot, &old).as_ref(), Some(&new));
    assert_eq!(matching_layer(&b, &a, &shot, &new).as_ref(), Some(&old));
    assert_eq!(matching_layer(&a, &c, &shot, &old), None);
    assert_eq!(matching_layer(&a, &b, &shot, &new), None);
    assert_eq!(
      matching_layer(&a, &b, &"different".parse().unwrap(), &old),
      None
    );
    Ok(())
  }

  #[test]
  fn only_the_next_playback_slot_is_needed_between_turns() {
    let mut orbit = Orbit::default();
    let mut angle = ViewAngle::from(Observer::default());
    assert!(!orbit.schedule(Some(angle), None));
    assert_eq!(orbit.lookahead(10), 10);
    angle.yaw += 12.;
    assert!(orbit.schedule(Some(angle), None));
    assert_eq!(orbit.lookahead(10), 0);
    orbit.rendering = false;
    assert!(!orbit.schedule(Some(angle), None));
    assert_eq!(orbit.lookahead(10), 1);
    assert_eq!(orbit.lookahead(0), 0);
    orbit.last_move = Some(Instant::now() - QUIET);
    assert_eq!(orbit.lookahead(10), 10);
    assert!(!orbit.active());
  }
}
