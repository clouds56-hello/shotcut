//! A projection over the working picture. Keep the complete walk and its
//! indices intact so opening a row always uses that occurrence's clock.
use crate::{
  model::Model,
  preview::{FrameInput, InputRole},
};
use review_core::{Id, Time};
use serde::{Deserialize, Serialize};
use std::{
  collections::{BTreeMap, BTreeSet},
  fmt::Write,
};

mod scroll;
pub(crate) use scroll::{Bookmark, FrameScroll, row_height};

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FrameTree(BTreeMap<Id, Disclosure>);

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Disclosure {
  expanded: bool,
  exceptions: BTreeSet<String>,
}

#[derive(Serialize)]
pub struct Outline {
  pub selected: Option<usize>,
  pub items: Vec<Item>,
}

#[derive(Clone, Copy, Serialize)]
pub struct Item {
  pub row: usize,
  pub nested: usize,
  pub folded: bool,
}

/// Public object and local slot IDs contain only ASCII letters, digits,
/// underscores and hyphens. Separate those namespaces and include every
/// ancestor, starting at the leaf. Never depend on a label, index or clock.
pub fn occurrence(rows: &[FrameInput], mut index: usize) -> String {
  let mut key = String::new();
  loop {
    let row = &rows[index];
    let (kind, slot) = match &row.role {
      InputRole::Shot { placement } => ("shot", Some(placement)),
      InputRole::Layer { layer, .. } => ("layer", Some(layer)),
      InputRole::Overlay { layer, .. } => ("overlay", Some(layer)),
      InputRole::Sound { placement } => ("sound", Some(placement)),
      InputRole::Motion { layer } => ("motion", Some(layer)),
      InputRole::Table { pass } => ("table", Some(pass)),
      InputRole::Binding { binding } => ("binding", Some(binding)),
      InputRole::Source => ("input", None),
      InputRole::Camera => ("camera", None),
      InputRole::Texture => ("texture", None),
    };
    write!(
      &mut key,
      "/{kind}:{}:{}",
      slot.map_or("", Id::as_str),
      row.id
    )
    .unwrap();
    let Some(parent) = row.parent else { return key };
    index = parent;
  }
}

impl FrameTree {
  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  pub fn expand(&mut self, subject: &Id, expanded: bool) {
    if expanded {
      self.0.insert(
        subject.clone(),
        Disclosure {
          expanded,
          ..Default::default()
        },
      );
    } else {
      self.0.remove(subject);
    }
  }

  pub fn toggle(&mut self, subject: &Id, key: &str) {
    let view = self.0.entry(subject.clone()).or_default();
    if !view.exceptions.remove(key) {
      view.exceptions.insert(key.to_owned());
    } else if !view.expanded && view.exceptions.is_empty() {
      self.0.remove(subject);
    }
  }

  pub fn outline(&self, m: &Model, at: Time, rows: &[FrameInput]) -> Outline {
    let subject = m.source.as_ref().or(m.sequence.as_ref());
    let selected = selected_layer(m, at, rows);
    self.project(subject, rows, selected)
  }

  fn project(&self, subject: Option<&Id>, rows: &[FrameInput], selected: Option<usize>) -> Outline {
    let settings = subject.and_then(|id| self.0.get(id));
    // The monitor writes a parent followed by its complete subtree.
    // Sum sizes once, then jump directly over closed branches.
    let mut sizes = vec![1usize; rows.len()];
    for (i, row) in rows.iter().enumerate().rev() {
      if let Some(parent) = row.parent {
        let size = sizes[i];
        sizes[parent] += size;
      }
    }
    let mut items = Vec::new();
    let mut row = 0;
    while row < rows.len() {
      // Keep the shot, the stage and simple Clip -> Original links in view.
      let nested = if sizes[row] > 2
        && matches!(
          rows[row].role,
          InputRole::Layer { .. } | InputRole::Overlay { .. }
        ) {
        sizes[row] - 1
      } else {
        0
      };
      let folded = nested > 0
        && !settings.is_some_and(|s| {
          s.expanded ^ (!s.exceptions.is_empty() && s.exceptions.contains(&occurrence(rows, row)))
        });
      items.push(Item {
        row,
        nested,
        folded,
      });
      row += if folded { sizes[row] } else { 1 };
    }
    Outline { selected, items }
  }
}

impl Outline {
  pub fn line(&self, row: usize) -> Option<usize> {
    self.items.binary_search_by_key(&row, |item| item.row).ok()
  }
}

/// Only the directly inspected scene owns the inspector selection. Two
/// placements in a dissolve can use the very same scene, layer and clip.
fn selected_layer(m: &Model, at: Time, rows: &[FrameInput]) -> Option<usize> {
  let (scene, layer) = m.selected_part()?;
  let placement = if m.source.is_none() {
    Some(&m.path_position(false, at)?.cut.placement)
  } else {
    None
  };
  rows.iter().position(|row| {
    let InputRole::Layer { layer: slot, .. } = &row.role else {
      return false;
    };
    let Some(mut index) = row.parent else {
      return false;
    };
    if slot != layer || &rows[index].id != scene {
      return false;
    }
    loop {
      let parent = &rows[index];
      match &parent.role {
        InputRole::Source => match parent.parent {
          Some(next) => index = next,
          None => return m.source.as_ref() == Some(&parent.id),
        },
        InputRole::Shot { placement: id } => return Some(id) == placement,
        _ => return false,
      }
    }
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  fn id(v: &str) -> Id {
    v.parse().unwrap()
  }

  fn branch(root: &str, slot: &str, overlay: bool) -> Vec<FrameInput> {
    let layer = id(slot);
    let input = if overlay {
      InputRole::Overlay { layer, name: None }
    } else {
      InputRole::Layer { layer, name: None }
    };
    let make = |key: &str, role, parent| FrameInput {
      id: id(key),
      at: Some(Time::millis(30)),
      role,
      parent,
    };
    vec![
      make(
        "view",
        InputRole::Shot {
          placement: id(root),
        },
        None,
      ),
      make("plate", input, Some(0)),
      make("take", InputRole::Source, Some(1)),
      make("set", InputRole::Source, Some(2)),
    ]
  }

  #[test]
  fn follow_the_same_use_across_clock_and_label_changes_only() {
    let film = id("cut");
    let mut tree = FrameTree::default();
    let mut rows = branch("wide", "sky", false);
    let path = occurrence(&rows, 1);
    tree.toggle(&film, &path);
    let open = |tree: &FrameTree, r: &[FrameInput], name: &Id| {
      let list = tree.project(Some(name), r, None);
      assert_eq!(list.items[1].nested, 2);
      list.items.len() == 4
    };
    rows[1].at = Some(Time::millis(80));
    if let InputRole::Layer { name, .. } = &mut rows[1].role {
      *name = Some("Morning".to_owned());
    }
    assert!(open(&tree, &rows, &film));
    assert!(!open(&tree, &rows, &id("other")));
    assert!(!open(&tree, &branch("next", "sky", false), &film));
    assert!(!open(&tree, &branch("wide", "sun", false), &film));
    assert!(!open(&tree, &branch("wide", "sky", true), &film));
    rows[1].id = id("another");
    assert!(!open(&tree, &rows, &film));
    tree.toggle(&film, &path);
    assert!(tree.is_empty());
  }

  #[test]
  fn retain_a_nested_fold_inside_a_closed_overlay_and_across_a_restart() {
    let film = id("film");
    let mut tree = FrameTree::default();
    let mut rows = branch("one", "pin", true);
    let mut inside = branch("two", "pin", false);
    inside.remove(0);
    for item in &mut inside {
      *item.parent.as_mut().unwrap() += 3;
    }
    rows.extend(inside);
    let project = |tree: &FrameTree| tree.project(Some(&film), &rows, None);
    assert_eq!(project(&tree).items[1].nested, 5);
    tree.expand(&film, true);
    assert_eq!(project(&tree).items.len(), 7);
    tree.toggle(&film, &occurrence(&rows, 4));
    assert_eq!(project(&tree).items.len(), 5);
    tree.toggle(&film, &occurrence(&rows, 1));
    let saved = serde_json::to_vec(&tree).unwrap();
    let mut reopened: FrameTree = serde_json::from_slice(&saved).unwrap();
    assert_eq!(project(&reopened).items.len(), 2);
    reopened.toggle(&film, &occurrence(&rows, 1));
    assert_eq!(project(&reopened).items.len(), 5);
    reopened.expand(&film, false);
    assert_eq!(project(&reopened).items.len(), 2);
    assert!(reopened.is_empty());
  }
}
