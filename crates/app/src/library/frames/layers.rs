//! Resolve a drawing to the scene that owns it. A source row can pass
//! through a filmed clip. A layer or overlay starts a new composition.
use super::{FrameInput, Id, InputRole, Model, Serialize, Time, occurrence};

#[derive(Serialize)]
pub(crate) struct FrameLayer {
  pub row: usize,
  pub path: String,
  pub scene: Id,
  pub layer: Id,
  pub placement: Option<Id>,
  pub open: Option<Container>,
}

#[derive(Serialize)]
pub(crate) struct Container {
  #[serde(skip)]
  pub performance: Option<review_core::PerformanceLink>,
  pub id: Id,
  pub at: Time,
}

/// Everything through the first non-source parent belongs to one input.
/// Do not treat a second use of a shared shot as the inspected instance.
fn owner(rows: &[FrameInput], mut index: usize) -> usize {
  while let (InputRole::Source, Some(parent)) = (&rows[index].role, rows[index].parent) {
    index = parent;
  }
  index
}

impl FrameLayer {
  pub fn resolve(m: &Model, at: Time, rows: &[FrameInput], index: usize) -> Option<Self> {
    let row = rows.get(index)?;
    let InputRole::Layer { layer, .. } = &row.role else {
      return None;
    };
    if m.reference_only() {
      return None;
    }
    let parent = row.parent?;
    let scene = rows.get(parent)?;
    let part = m.project.scene_parts(&scene.id).ok()?.get(layer)?;
    if part.source != &row.id {
      return None;
    }
    let mut top = parent;
    while let Some(ancestor) = rows[top].parent {
      top = ancestor;
    }
    let root = &rows[top];
    let (subject, placement) = if let Some(source) = &m.source {
      if root.id != *source || root.at != Some(at) {
        return None;
      }
      (source, None)
    } else {
      let sequence = m.sequence.as_ref()?;
      let placement = match &root.role {
        InputRole::Shot { placement } => {
          let cut = m.project.placement(sequence, placement).ok()?;
          if cut.shot != root.id || cut.span.local(at).ok()?? != root.at? {
            return None;
          }
          Some(placement.clone())
        }
        InputRole::Overlay { .. } => None,
        _ => return None,
      };
      (sequence, placement)
    };
    let direct = top == owner(rows, parent)
      && (m.source.is_some() || placement.is_some())
      && m.input_scene(&root.id) == Some(&scene.id);
    let open = if direct {
      None
    } else {
      // Prefer the innermost taking camera over its clip. Its own
      // clock already accounts for the trim and every enclosing span.
      let container = scene
        .parent
        .filter(|_| matches!(scene.role, InputRole::Source))
        .and_then(|i| rows.get(i))
        .filter(|r| m.project.shot(&r.id).is_ok_and(|s| s.source == scene.id))
        .unwrap_or(scene);
      Some(Container {
        performance: container.performance(m, at, rows),
        id: container.id.clone(),
        at: container.at?,
      })
    };
    Some(Self {
      row: index,
      path: format!("{subject}{}", occurrence(rows, index)),
      scene: scene.id.clone(),
      layer: layer.clone(),
      placement,
      open,
    })
  }
}

pub(super) fn selected_layer(
  m: &Model,
  placement: Option<&Id>,
  rows: &[FrameInput],
) -> Option<usize> {
  // The requested cut may have advanced. Prove ownership on the
  // displayed rows before highlighting the retained selection.
  let (scene, layer) = m.expanded_layer.as_ref()?;
  rows.iter().position(|row| {
    let InputRole::Layer { layer: slot, .. } = &row.role else {
      return false;
    };
    let Some(parent) = row.parent else {
      return false;
    };
    if slot != layer || &rows[parent].id != scene {
      return false;
    }
    let top = &rows[owner(rows, parent)];
    match &top.role {
      InputRole::Source => m.source.as_ref() == Some(&top.id),
      InputRole::Shot { placement: id } => Some(id) == placement,
      _ => false,
    }
  })
}
