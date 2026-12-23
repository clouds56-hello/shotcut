//! Keep the project comparison in its original order. A film is a view
//! into those same rows, including inputs that only survive on one side.
use super::*;
use review_core::{Object, Part, Time};
mod inputs;
pub(crate) use inputs::{FrameChanges, FrameLevel};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeScope {
  Sequence,
  Project,
}

/// The scope is the selected object and its inputs. A use of that
/// object can still have a different camera, grade or placement.
#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceChange {
  OnlyInB,
  Changed,
  InputChanged,
  Unchanged,
}

/// An example that can be opened by its exact History address. The
/// count belongs to the owner of this example, never to its users.
#[derive(serde::Serialize)]
pub struct SourceDifference<'a> {
  pub at: &'a Address,
  pub label: &'static str,
  pub before: Option<&'a str>,
  pub after: Option<&'a str>,
  pub components: usize,
}

#[derive(Clone, Copy)]
struct Origin {
  index: usize,
  components: usize,
}

impl Origin {
  // Prefer a lens or a picture change over a note about the same
  // subject. Use the same order for a local occurrence and its owner.
  fn pick(rows: &[ComponentChange], indices: impl Iterator<Item = usize>) -> Option<Self> {
    let mut components = 0;
    let index = indices
      .inspect(|_| components += 1)
      .min_by_key(|&i| match rows[i].at.part {
        Part::Camera | Part::Lens | Part::Tracking => 0,
        Part::Name
        | Part::LayerName
        | Part::Description
        | Part::ImageQuality
        | Part::Moments
        | Part::SuggestedCamera => 2,
        _ => 1,
      })?;
    Some(Self { index, components })
  }
}

#[derive(Default)]
pub(super) struct Comparison {
  pub rows: Arc<[ComponentChange]>,
  pub cuts: BTreeMap<Id, Vec<usize>>,
  origins: BTreeMap<Id, Origin>,
  items: inputs::ItemIndex,
}

impl Comparison {
  pub fn between(a: &Project, b: &Project) -> Self {
    let rows = a.component_changes(b);
    if rows.is_empty() {
      return Self::default();
    }
    let mut owners = BTreeMap::<_, Vec<usize>>::new();
    let mut items = inputs::ItemIndex::default();
    for (i, row) in rows.iter().enumerate() {
      items.record(i, &row.at);
      owners.entry(&row.at.object).or_default().push(i);
    }
    let sequences: BTreeSet<_> = a
      .entries()
      .chain(b.entries())
      .filter_map(|(id, entry)| matches!(entry.object, Object::Sequence(_)).then_some(id))
      .collect();
    let mut cuts = BTreeMap::new();
    for id in sequences {
      let mut found = BTreeMap::<usize, Option<Time>>::new();
      // Prefer the live placement time. For removals keep the earlier
      // clock. These times only order the list. Exact addresses and visit
      // ranges still come from Project::change_uses on demand.
      for project in [b, a] {
        let Ok(sequence) = project.sequence(id) else {
          continue;
        };
        let mut seen = BTreeSet::new();
        let mut visit = |root, start| {
          let mut stack = vec![root];
          while let Some(object) = stack.pop() {
            if !seen.insert(object) {
              continue;
            }
            if let Some(indices) = owners.get(object) {
              for &i in indices {
                let time = if object == id {
                  placement_time(project, &rows[i].at)
                } else {
                  start
                };
                let slot = found.entry(i).or_default();
                *slot = slot.or(time);
              }
            }
            if let Ok(entry) = project.get(object) {
              stack.extend(entry.object.references());
            }
          }
        };
        if let Ok(shots) = project.cut_list(id) {
          for cut in shots {
            visit(&cut.shot, Some(cut.span.start));
          }
        }
        let mut audio = sequence.audio.iter().collect::<Vec<_>>();
        audio.sort_by_key(|s| s.span.start);
        for sound in audio {
          visit(&sound.source, Some(sound.span.start));
        }
        // This also reaches sequence-level overlays and grading tables.
        visit(id, None);
      }
      let mut sorted = found.into_iter().collect::<Vec<_>>();
      sorted.sort_by_key(|&(i, time)| (time.is_none(), time, rows[i].working.is_none(), i));
      cuts.insert(id.clone(), sorted.into_iter().map(|(i, _)| i).collect());
    }
    let origins = source_origins(b, &owners, &rows);
    Self {
      rows: rows.into(),
      cuts,
      origins,
      items,
    }
  }

  fn source_difference(&self, id: &Id) -> Option<SourceDifference<'_>> {
    Some(self.field(*self.origins.get(id)?))
  }

  fn field(&self, origin: Origin) -> SourceDifference<'_> {
    let row = &self.rows[origin.index];
    SourceDifference {
      at: &row.at,
      label: row.at.part.label(),
      before: row.base.as_deref(),
      after: row.working.as_deref(),
      components: origin.components,
    }
  }
}

/// Propagate one address from the nearest edited input. Seed all
/// directly edited owners first, then visit users in breadth-first
/// order. An unchanged object has the same references on both sides.
/// A removed reference therefore stops at its edited owner in B.
fn source_origins(
  working: &Project,
  owners: &BTreeMap<&Id, Vec<usize>>,
  rows: &[ComponentChange],
) -> BTreeMap<Id, Origin> {
  use std::collections::{VecDeque, btree_map::Entry};
  let mut parents = BTreeMap::<&Id, Vec<&Id>>::new();
  for (id, entry) in working.entries() {
    for input in entry.object.references() {
      parents.entry(input).or_default().push(id);
    }
  }
  let mut origins = BTreeMap::new();
  let mut pending = VecDeque::new();
  for (&id, indices) in owners {
    let Some(origin) = Origin::pick(rows, indices.iter().copied()) else {
      continue;
    };
    origins.insert(id.clone(), origin);
    pending.push_back((id, origin));
  }
  while let Some((id, origin)) = pending.pop_front() {
    if let Some(users) = parents.get(id) {
      for &parent in users {
        if let Entry::Vacant(slot) = origins.entry(parent.clone()) {
          slot.insert(origin);
          pending.push_back((parent, origin));
        }
      }
    }
  }
  origins
}

fn placement_time(project: &Project, at: &Address) -> Option<Time> {
  let item = at.item.as_ref()?;
  match at.part {
    Part::Placement | Part::PlacementSource | Part::Transition => {
      Some(project.placement(&at.object, item).ok()?.span.start)
    }
    Part::Sound | Part::SoundInput | Part::Gain | Part::Balance | Part::Envelope => {
      let index = project.sound_position(&at.object, item)?;
      Some(
        project
          .sequence(&at.object)
          .ok()?
          .audio
          .get(index)?
          .span
          .start,
      )
    }
    _ => None,
  }
}

/// Resolve the list and its detail navigation through the same row order.
#[derive(Clone, Copy)]
pub struct ChangeList<'a> {
  rows: &'a [ComponentChange],
  order: Option<&'a [usize]>,
}

impl<'a> ChangeList<'a> {
  pub fn len(&self) -> usize {
    self.order.map_or(self.rows.len(), <[usize]>::len)
  }
  pub fn iter(&self) -> impl Iterator<Item = &ComponentChange> {
    (0..self.len()).map(|i| &self[i])
  }
}

impl std::ops::Index<usize> for ChangeList<'_> {
  type Output = ComponentChange;
  fn index(&self, i: usize) -> &Self::Output {
    &self.rows[self.order.map_or(i, |rows| rows[i])]
  }
}

impl Versions {
  pub(super) fn current_comparison(&self, m: &Model) -> bool {
    self.proposal.is_none()
      && !m.preview_pair()
      && !m.reference_only()
      && !self.busy()
      && !self.comparing()
      && self.pair.as_ref().is_some_and(|p| p.matches(m))
  }

  pub fn source_change<'a>(
    &'a self,
    m: &'a Model,
  ) -> Option<(SourceChange, Option<SourceDifference<'a>>)> {
    Some(self.input_changes(m)?.source(m.source.as_ref()?))
  }

  pub fn available_sequence<'a>(&self, m: &'a Model) -> Option<&'a Id> {
    let id = m.sequence.as_ref()?;
    (self.proposal.is_none() && self.comparison.cuts.contains_key(id)).then_some(id)
  }

  pub fn scoped_sequence<'a>(&self, m: &'a Model) -> Option<&'a Id> {
    let id = self.available_sequence(m)?;
    let scoped = self.filtered_placement(m).is_some()
      || self.scope.map_or_else(
        || self.comparison.cuts.len() > 1 && m.source.is_none(),
        |scope| scope == ChangeScope::Sequence,
      );
    scoped.then_some(id)
  }

  pub fn sequence_count(&self, m: &Model) -> usize {
    self
      .available_sequence(m)
      .and_then(|id| self.comparison.cuts.get(id))
      .map_or(0, Vec::len)
  }

  pub fn change_list(&self, m: &Model) -> ChangeList<'_> {
    let order = if self.filtered_placement(m).is_some() {
      // During a live refresh keep the pending list empty instead of
      // briefly displaying components from a different scope.
      Some(self.filtered_changes(m).unwrap_or_default())
    } else {
      self
        .scoped_sequence(m)
        .and_then(|id| self.comparison.cuts.get(id))
        .map(Vec::as_slice)
    };
    ChangeList {
      rows: self.changes(),
      order,
    }
  }

  pub fn set_scope(&mut self, m: &Model, scope: ChangeScope) -> Result<()> {
    ensure!(
      self.proposal.is_none(),
      "Update decisions apply to the entire project"
    );
    ensure!(m.reference.is_some(), "Open a comparison first");
    ensure!(
      scope == ChangeScope::Project || self.available_sequence(m).is_some(),
      "Choose a sequence with a loaded comparison"
    );
    self.drop_shot_filter();
    let was_scoped = self.scoped_sequence(m).is_some();
    self.scope = Some(scope);
    self.focus(None, m)?;
    if was_scoped != self.scoped_sequence(m).is_some() {
      self.change_scroll = Default::default();
    }
    Ok(())
  }

  // A tab switch is explicit navigation. An unrelated focused component
  // should not leave the previous film's detail page on the new tab.
  pub fn follow_tab(&mut self, m: &Model) {
    if self.shot_filter.is_some() && self.filtered_placement(m).is_none() {
      self.drop_shot_filter();
    }
    if self.scoped_sequence(m).is_none() {
      return;
    }
    self.change_scroll = Default::default();
    if let Some(focus) = &self.focus
      && !self.change_list(m).iter().any(|c| &c.at == focus)
    {
      self.focus = None;
      self.load_destinations(m);
    }
  }

  // An explicit address can point outside the selected film. Agent
  // requests and a change that outlives its last placement stay visible.
  pub(super) fn reveal_focus(&mut self, m: &Model) {
    if let Some(focus) = &self.focus
      && self.filtered_placement(m).is_some()
    {
      if self.filtered_changes(m).is_none() {
        return;
      }
      if !self.change_list(m).iter().any(|c| &c.at == focus) {
        self.drop_shot_filter();
      }
    }
    if let Some(focus) = &self.focus
      && self.scoped_sequence(m).is_some()
      && !self.change_list(m).iter().any(|c| &c.at == focus)
    {
      self.scope = Some(ChangeScope::Project);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::Edit;

  fn id(name: &str) -> Id {
    name.parse().unwrap()
  }

  #[test]
  fn earlier_inputs_stay_in_scope_and_live_placements_set_the_order() -> Result<()> {
    let size = json!({"width":64,"height":36});
    let still = |key: &str| {
      json!({"op":"create","id":key,"name":key,
      "object":{"kind":"media","path":format!("{key}.png"),"media":{"kind":"image","size":size}}})
    };
    let shot = |key: &str, source: &str| {
      json!({"op":"create","id":key,"name":key,
      "object":{"kind":"shot","size":size,"duration":{"ticks":2,"scale":1},"source":source}})
    };
    let film = |key: &str, shots: Value| {
      json!({"op":"create","id":key,"name":key,
      "object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},"shots":shots}})
    };
    let rename = |key: &str| json!({"op":"rename","id":key,"name":format!("{key} changed")});
    let original: Vec<Edit> = serde_json::from_value(json!([
      still("blue"),
      still("red"),
      still("orphan"),
      shot("dawn", "blue"),
      shot("sunset", "red"),
      film(
        "first",
        json!([{"id":"one","shot":"dawn"},{"id":"two","shot":"sunset"},{"id":"three","shot":"dawn"}])
      ),
      film("discard", json!([{"id":"one","shot":"dawn"}]))
    ]))?;
    let a = Project::default().edit(&original)?;
    let edits: Vec<Edit> = serde_json::from_value(json!([
      rename("red"),rename("blue"),rename("orphan"),
      {"op":"reorder","id":"first","order":["two","one","three"]},
      {"op":"remove","id":"discard"}
    ]))?;
    let b = a.edit(&edits)?;
    for (base, working, ordered) in [(&a, &b, ["red", "blue"]), (&b, &a, ["blue", "red"])] {
      let comparison = Comparison::between(base, working);
      let list = |key: &str| {
        comparison.cuts[&id(key)]
          .iter()
          .map(|&i| comparison.rows[i].at.object.as_str())
          .collect::<Vec<_>>()
      };
      let first = list("first");
      assert_eq!(&first[..2], &ordered);
      assert_eq!(first.iter().filter(|&&k| k == "blue").count(), 1);
      assert!(!first.contains(&"orphan"));
      assert_eq!(list("discard"), ["blue", "discard"]);
      let cause = |key: &str| comparison.source_difference(&id(key)).unwrap().at;
      assert_eq!(cause("blue").object, id("blue"));
      assert_eq!(cause("dawn").object, id("blue"));
      assert_eq!(cause("first").object, id("first"));
      assert_eq!(cause("discard").object, id("discard"));
      assert!(
        Comparison::between(base, base)
          .source_difference(&id("dawn"))
          .is_none()
      );
      assert!(comparison.rows.iter().any(|c| c.at.object == id("orphan")));
      assert_eq!(comparison.rows.as_ref(), base.component_changes(working));
    }
    Ok(())
  }
}
