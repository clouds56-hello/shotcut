//! Keep the overlap that actually reached each surface alongside its
//! camera values. The two panes can have unrelated placements and clocks.
use super::*;
use review_core::{Blend, Frame};

/// Canvas and Scene resolve a single placement at a possibly remapped
/// sequence time. A raw input has no sequence position.
pub(super) struct Inspected {
  pub id: Id,
  pub at: Time,
}

#[derive(serde::Serialize, PartialEq)]
pub(crate) struct ShownTransition {
  pub from: Id,
  pub to: Id,
  pub blend: Blend,
  pub progress: f64,
  /// None for the complete result. A spatial inspection shows one shot.
  pub inspecting: Option<Id>,
}

impl ShownTransition {
  pub(super) fn frame(frame: &Frame) -> Option<Box<Self>> {
    let outgoing = frame.transition.as_ref()?;
    Some(Box::new(Self {
      from: outgoing.placement.clone(),
      to: frame.placement.clone(),
      blend: outgoing.blend,
      progress: outgoing.progress,
      inspecting: None,
    }))
  }

  pub(super) fn picture(
    project: &Project,
    request: &Request,
    inspected: Option<&Inspected>,
  ) -> Option<Box<Self>> {
    let Subject::Sequence(sequence) = &request.subject else {
      return None;
    };
    let shot = inspected?;
    let incoming = project.cut_at(sequence, shot.at).ok()?;
    let (join, progress) = incoming.transition_at(shot.at)?;
    Some(Box::new(Self {
      from: join.from.clone(),
      to: incoming.placement.clone(),
      blend: join.blend,
      progress,
      inspecting: Some(shot.id.clone()),
    }))
  }
}

impl Preview {
  pub(crate) fn showing_transition(&self) -> bool {
    self.shown_transition(false).is_some() || self.shown_transition(true).is_some()
  }

  pub(crate) fn shown_transition(&self, reference: bool) -> Option<&ShownTransition> {
    self.details(reference)?.transition.as_deref()
  }
}
