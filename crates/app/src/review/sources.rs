//! An input and a sequence have separate clocks. The timeline header
//! and the inspector follow the same route back from the visible sample.
use super::*;
use crate::model::{UseTarget, UseTime};
use crate::versions::{SourceChange, SourceDifference};
use review_core::Id;
use serde::Serialize;

#[derive(Serialize)]
pub(crate) struct SourceContext<'a> {
  pub id: &'a Id,
  pub at: Time,
  pub change: Option<SourceChange>,
  pub difference: Option<SourceDifference<'a>>,
  pub sequence: Option<&'a Id>,
  pub matches: usize,
  pub first_match: Option<usize>,
  pub target: Option<ShotUse>,
}

#[derive(Serialize)]
pub(crate) struct ShotUse {
  #[serde(flatten)]
  pub destination: UseTarget,
  pub shot: Id,
  pub number: usize,
  pub changes: Option<usize>,
}

impl UseTarget {
  pub fn visit(&self) -> Action {
    Action::Visit {
      sequence: self.sequence.clone(),
      at: self.at,
      placement: self.placement.clone(),
      layer: self.layer.clone(),
      grade: self.grade.clone(),
      scene_lanes: None,
      scene_branch: None,
    }
  }
}

impl Review {
  /// A retained picture from an older document has no live layer links.
  pub(crate) fn frame_layer(
    &self,
    rows: &[crate::preview::FrameInput],
    index: usize,
  ) -> Option<crate::library::frames::FrameLayer> {
    if self.preview.held_token().is_some() {
      return None;
    }
    crate::library::frames::FrameLayer::resolve(
      &self.model,
      self.preview.monitor_slot(&self.model),
      rows,
      index,
    )
  }

  pub(crate) fn frame_changes(&self) -> Option<crate::versions::FrameChanges<'_>> {
    if self.preview.held_token().is_some() {
      return None;
    }
    self.versions.input_changes(&self.model)
  }

  /// Only a single enabled route through a working shot is unambiguous.
  /// Count from cached input windows. Invert clocks only for that route.
  pub(crate) fn source_context(&self) -> Option<SourceContext<'_>> {
    let m = &self.model;
    let id = m.source.as_ref()?;
    if m.reference_only() || self.preview.held_token().is_some() {
      return None;
    }
    let uses = m.occurrences.as_ref().ok()?;
    let sample = m.source_sample(self.preview.monitor_slot(m));
    let sequence = m.sequence.as_ref();
    let mut routes = uses
      .items
      .iter()
      .enumerate()
      .filter(|(_, item)| sample.matches_shot(item, sequence));
    let first = routes.next();
    let matches = usize::from(first.is_some()) + routes.count();
    let target = first.filter(|_| matches == 1).and_then(|(_, item)| {
      let route = &item.route;
      let destination = m.use_target(item, sample);
      if matches!(
        destination.timing,
        UseTime::Start | UseTime::Disabled | UseTime::Zero | UseTime::Unresolved
      ) {
        return None;
      }
      Some(ShotUse {
        destination,
        shot: route.shot.clone()?,
        number: 1 + m.project.shot_position(&route.sequence, &route.placement)?,
        changes: self.versions.placement_changes(m, &route.placement),
      })
    });
    let (change, difference) = self.versions.source_change(m).unzip();
    Some(SourceContext {
      id,
      at: sample.shown,
      change,
      difference: difference.flatten(),
      sequence,
      matches,
      first_match: first.map(|(index, _)| index),
      target,
    })
  }
}
