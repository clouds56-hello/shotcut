//! A reviewer tests a private set of controls. Reconcile the opened,
//! preview and current timeline values before writing anything back.
use super::*;
use crate::scene::Animation;
use placement::Origin;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Keep {
  Preview,
  Timeline,
}

pub(super) type Choices = BTreeMap<String, Keep>;

#[derive(Default)]
pub(super) struct Decisions {
  pub(super) token: String,
  pub(super) values: Choices,
}

#[derive(serde::Serialize)]
pub(super) struct Change {
  pub(super) key: String,
  pub(super) label: String,
  pub(super) base: Value,
  pub(super) preview: Value,
  pub(super) timeline: Value,
  pub(super) conflict: bool,
}

pub(super) struct Update {
  pub(super) token: String,
  pub(super) changes: Vec<Change>,
  latest: Draw,
}

pub(super) enum Sync {
  Current,
  Unavailable(&'static str),
  Changed(Update),
}

impl Sync {
  pub(super) fn state(&self) -> Value {
    match self {
      Self::Current => json!({"status":"current"}),
      Self::Unavailable(reason) => json!({"status":"unavailable","reason":reason}),
      Self::Changed(u) => json!({
        "status":if u.changes.iter().any(|c|c.conflict){"conflict"}else{"changed"},
        "token":u.token,"changes":u.changes,
      }),
    }
  }
}

impl Update {
  pub(super) fn ready(&self, choices: &Choices) -> bool {
    let conflicts = self.changes.iter().filter(|c| c.conflict);
    conflicts.clone().count() == choices.len()
      && conflicts.clone().all(|c| choices.contains_key(&c.key))
  }
}

fn merge<T: Copy + PartialEq>(base: T, preview: T, timeline: T, choice: Option<Keep>) -> T {
  if base == preview || choice == Some(Keep::Timeline) {
    timeline
  } else {
    preview
  }
}

impl Panel {
  fn merge_controls(&mut self, next: Draw, choices: &Choices) {
    let base = &self.stored[0];
    let shot = &self.book.shots[0];
    let d = &mut self.draw;
    for (i, p) in shot.parameters.iter().enumerate() {
      let choice = choices.get(&format!("strength:{}", p.id)).copied();
      d.strengths[i] = merge(base.strengths[i], d.strengths[i], next.strengths[i], choice);
    }
    for (i, v) in d.visible.iter_mut().enumerate() {
      // Visibility is binary. Two changes from the same base always agree.
      *v = merge(base.visible[i], *v, next.visible[i], None);
    }
    d.solo = merge(base.solo, d.solo, next.solo, choices.get("solo").copied());
    self.stored[0] = next;
    self.decisions = Default::default();
    self.error = None;
    self.notice = Some("Preview updated".into());
  }
}

impl Review {
  pub(super) fn timeline_draw(&self) -> Option<Draw> {
    let panel = self.mesh.as_ref()?;
    let origin = panel.origin.as_ref()?;
    let asset = self.latest_motion(origin)?;
    if !same_rig(&origin.asset, asset) {
      return None;
    }
    panel.shot().animation_controls(asset).ok()
  }

  // Refresh immediately on an edit, before the socket can report the
  // previous pair as settled. Both sides use the same animation frame.
  pub(in crate::review) fn follow_timeline_motion(&mut self) {
    let Some(p) = &mut self.mesh else { return };
    if p.draw.mode != Mode::Timeline {
      p.timeline = None;
      return;
    }
    let current = self.timeline_draw();
    let panel = self.mesh.as_mut().unwrap();
    panel.timeline = current;
    if panel.timeline.is_none() {
      panel.draw.mode = Mode::Animated;
      panel.notice = Some("Timeline animation unavailable".into());
    }
  }

  pub(super) fn animation_sync(&self, panel: &Panel, origin: &Origin) -> Sync {
    let Some(asset) = self.latest_motion(origin) else {
      return Sync::Unavailable("Placement moved or removed");
    };
    if asset == &origin.asset {
      return Sync::Current;
    }
    if !same_rig(&origin.asset, asset) {
      return Sync::Unavailable("Different artwork · Reopen the placement");
    }
    let shot = panel.shot();
    let Ok(latest) = shot.animation_controls(asset) else {
      return Sync::Unavailable("Invalid timeline controls");
    };
    let base = &panel.stored[0];
    let edited = &panel.draw;
    let token = control::fingerprint(&(
      &origin.sequence,
      &origin.track,
      &origin.id,
      origin.at,
      &origin.asset,
      asset,
      &edited.strengths,
      &edited.visible,
      edited.solo,
    ));
    let mut changes = Vec::new();
    let mut record = |key: String, label: &str, base: Value, preview: Value, timeline: Value| {
      if base != timeline {
        let conflict = base != preview && preview != timeline;
        changes.push(Change {
          key,
          label: label.to_owned(),
          base,
          preview,
          timeline,
          conflict,
        })
      }
    };
    for (i, p) in shot.parameters.iter().enumerate() {
      record(
        format!("strength:{}", p.id),
        &p.label,
        json!(base.strengths[i]),
        json!(edited.strengths[i]),
        json!(latest.strengths[i]),
      );
    }
    for (i, l) in shot.layers.iter().enumerate() {
      record(
        format!("visible:{}", l.id),
        &l.label,
        json!(base.visible[i]),
        json!(edited.visible[i]),
        json!(latest.visible[i]),
      );
    }
    let id = |d: &Draw| json!(d.solo.map(|i| &shot.layers[i].id));
    record("solo".into(), "Solo", id(base), id(edited), id(&latest));
    changes.sort_by_key(|c| !c.conflict);
    Sync::Changed(Update {
      token,
      changes,
      latest,
    })
  }

  pub(super) fn rebase_animation(
    &mut self,
    id: &str,
    token: &str,
    choices: &Choices,
  ) -> Result<(), String> {
    let panel = self.mesh.as_ref().ok_or("Inspect an animation first.")?;
    let origin = panel
      .origin
      .as_ref()
      .filter(|p| p.id == id)
      .ok_or("Choose the inspected placement.")?;
    let update = match self.animation_sync(panel, origin) {
      Sync::Current => return Err("Already reviewing the latest animation.".into()),
      Sync::Unavailable(reason) => return Err(reason.into()),
      Sync::Changed(update) => update,
    };
    if update.token != token {
      return Err("The preview or timeline changed again. Read the latest mesh state.".into());
    }
    if !update.ready(choices) {
      return Err("Choose preview or timeline once for each conflicting control.".into());
    }
    let latest = self.latest_motion(origin).unwrap().clone();
    let panel = self.mesh.as_mut().unwrap();
    panel.draw.frame = panel.current_frame();
    panel.start = None;
    panel.origin.as_mut().unwrap().asset = latest;
    panel.merge_controls(update.latest, choices);
    Ok(())
  }
}

fn same_rig(a: &Animation, b: &Animation) -> bool {
  a.manifest == b.manifest
    && a.id == b.id
    && a.images == b.images
    && a.fps == b.fps
    && a.frames == b.frames
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn separate_edits_and_explicit_conflicts_use_the_correct_side() {
    assert_eq!(merge(1., 1., 1.4, None), 1.4);
    assert_eq!(merge(1., 0.2, 1., None), 0.2);
    assert!(!merge(true, false, false, None));
    assert_eq!(merge(1., 0.2, 1.4, Some(Keep::Preview)), 0.2);
    assert_eq!(merge(Some(1), Some(2), None, Some(Keep::Timeline)), None);
  }
}
