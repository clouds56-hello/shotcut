//! Match the displayed occurrence first. Reusing an unchanged drawing in
//! two places can produce different local changes and different clocks.
use super::*;
use crate::preview::{FrameInput, InputRole};

/// A local ID may be reused for a different role in another revision.
/// Only a small number of fields can belong to one named member.
#[derive(Default)]
pub(super) struct ItemIndex(BTreeMap<Id, BTreeMap<Id, Vec<usize>>>);

impl ItemIndex {
  pub(super) fn record(&mut self, index: usize, at: &Address) {
    if let Some(item) = &at.item {
      self
        .0
        .entry(at.object.clone())
        .or_default()
        .entry(item.clone())
        .or_default()
        .push(index);
    }
  }

  fn get(&self, owner: &Id, id: &Id) -> Option<&[usize]> {
    Some(self.0.get(owner)?.get(id)?)
  }
}

#[derive(Clone, Copy, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FrameLevel {
  Placement,
  Sound,
  Layer,
  Grade,
  Source,
  Input,
  OnlyInB,
}

#[derive(Clone, Copy)]
pub(crate) struct FrameChanges<'a> {
  comparison: &'a Comparison,
  reference: &'a Project,
  sequence: Option<&'a Id>,
}

impl Versions {
  pub fn input_changes<'a>(&'a self, m: &'a Model) -> Option<FrameChanges<'a>> {
    if !self.current_comparison(m) {
      return None;
    }
    Some(FrameChanges {
      comparison: &self.comparison,
      reference: &m.reference.as_ref()?.project,
      sequence: m.sequence.as_ref(),
    })
  }
}

impl<'a> FrameChanges<'a> {
  pub(super) fn source(self, id: &Id) -> (SourceChange, Option<SourceDifference<'a>>) {
    let difference = self.comparison.source_difference(id);
    let change = match &difference {
      None => SourceChange::Unchanged,
      Some(field) if field.at.object != *id => SourceChange::InputChanged,
      Some(_) if self.reference.get(id).is_err() => SourceChange::OnlyInB,
      Some(_) => SourceChange::Changed,
    };
    (change, difference)
  }

  pub fn link(self, rows: &[FrameInput], row: usize) -> Option<(FrameLevel, SourceDifference<'a>)> {
    let input = rows.get(row)?;
    if let Some((level, origin)) = self.local(rows, input) {
      return Some((level, self.comparison.field(origin)));
    }
    let (change, detail) = self.source(&input.id);
    let level = match change {
      SourceChange::OnlyInB => FrameLevel::OnlyInB,
      SourceChange::Changed => FrameLevel::Source,
      SourceChange::InputChanged => FrameLevel::Input,
      SourceChange::Unchanged => return None,
    };
    Some((level, detail?))
  }

  fn local(self, rows: &[FrameInput], input: &FrameInput) -> Option<(FrameLevel, Origin)> {
    let owner = input.parent.map(|i| &rows[i].id).or(self.sequence)?;
    let (level, item) = match &input.role {
      InputRole::Shot { placement } => (FrameLevel::Placement, placement),
      InputRole::Sound { placement } => (FrameLevel::Sound, placement),
      InputRole::Layer { layer, .. } => (FrameLevel::Layer, layer),
      InputRole::Table { pass } => (FrameLevel::Grade, pass),
      // Overlays share a post stack. There is no individual item
      // address for that stack, so keep the link on its owner.
      _ => return None,
    };
    let fields = self.comparison.items.get(owner, item)?;
    let matching = fields.iter().copied().filter(|&i| {
      let part = self.comparison.rows[i].at.part;
      match level {
        FrameLevel::Placement => matches!(
          part,
          Part::Placement | Part::PlacementSource | Part::Transition
        ),
        FrameLevel::Sound => matches!(
          part,
          Part::Sound | Part::SoundInput | Part::Gain | Part::Balance | Part::Envelope
        ),
        FrameLevel::Grade => part == Part::Grade,
        FrameLevel::Layer => matches!(
          part,
          Part::Layer
            | Part::LayerInput
            | Part::LayerName
            | Part::LayerControls
            | Part::Transform
            | Part::Motion
            | Part::TimeMap
            | Part::Mesh
            | Part::Material
            | Part::Blend
            | Part::BlendSpace
            | Part::Opacity
            | Part::Visibility
        ),
        _ => false,
      }
    });
    Some((level, Origin::pick(&self.comparison.rows, matching)?))
  }
}
