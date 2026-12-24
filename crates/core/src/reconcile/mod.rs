//! Component-level comparisons and three-way reconciliation of validated
//! snapshots. Locations are semantic addresses, never indices into JSON.
mod components;
mod order;
mod summary;

use crate::{Entry, Error, Id, Project, invalid};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
  Object,
  Name,
  Media,
  Geometry,
  Animation,
  TitleText,
  Style,
  Selection,
  Description,
  Moments,
  ImageQuality,
  SuggestedCamera,
  Canvas,
  Duration,
  Rig,
  Environment,
  LayerOrder,
  Layer,
  LayerInput,
  LayerName,
  LayerControls,
  Transform,
  Motion,
  TimeMap,
  Mesh,
  Material,
  Blend,
  BlendSpace,
  Opacity,
  Visibility,
  LightOrder,
  Light,
  ShotInput,
  Camera,
  Lens,
  Tracking,
  Post,
  Grade,
  ShotOrder,
  Placement,
  PlacementSource,
  Transition,
  AudioOrder,
  Sound,
  SoundInput,
  Gain,
  Balance,
  LowCut,
  Envelope,
  FrameDuration,
}

impl Part {
  /// Addresses a single sound placement by its local ID.
  pub fn is_sound_placement(self) -> bool {
    matches!(
      self,
      Self::Sound | Self::SoundInput | Self::Gain | Self::Balance | Self::LowCut | Self::Envelope
    )
  }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Address {
  pub object: Id,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub item: Option<Id>,
  pub part: Part,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
  Working,
  Published,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resolution {
  pub at: Address,
  pub take: Side,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeSource {
  Working,
  Published,
  Both,
  Conflict,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ComponentChange {
  pub at: Address,
  pub source: ChangeSource,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub choice: Option<Side>,
  /// Bounded summaries for display. All comparisons and resolutions use
  /// the original typed data even when the summaries look identical.
  pub base: Option<String>,
  pub working: Option<String>,
  pub published: Option<String>,
  /// The participants of an order decision come from all versions.
  /// Summary strings are truncated and cannot be used to recover them.
  #[serde(skip)]
  pub(crate) ordered: Option<Arc<BTreeSet<Id>>>,
}

#[derive(Clone, Debug)]
pub struct Reconciliation {
  pub changes: Vec<ComponentChange>,
  pub unresolved: usize,
  pub problem: Option<String>,
  /// Available only after every decision and graph validation.
  pub preview: Option<Project>,
}

#[derive(Default)]
struct Review {
  choices: BTreeMap<Address, Side>,
  changes: Vec<ComponentChange>,
  unresolved: usize,
}

struct Owner<'a> {
  review: &'a mut Review,
  object: &'a Id,
  item: Option<&'a Id>,
}

impl Project {
  /// A two-way comparison uses the first snapshot as the base and the
  /// other as the working side. No history file or live pointer is needed.
  pub fn component_changes(&self, other: &Self) -> Vec<ComponentChange> {
    let mut review = Review::default();
    review.visit(self, other, self, None);
    review.changes
  }

  pub fn reconcile(
    &self,
    working: &Self,
    published: &Self,
    choices: &[Resolution],
  ) -> Result<Reconciliation, Error> {
    let mut review = Review::default();
    for choice in choices {
      if review
        .choices
        .insert(choice.at.clone(), choice.take)
        .is_some()
      {
        return Err(invalid(&choice.at.object, "duplicate conflict choice"));
      }
    }
    let mut preview = working.clone();
    review.visit(self, working, published, Some(&mut preview));
    if let Some((at, _)) = review.choices.first_key_value() {
      return Err(invalid(&at.object, "choice does not match a conflict"));
    }
    let problem = if review.unresolved == 0 {
      // A stable ID cannot change type in an overlay or an undo step.
      compatible(working, &preview)
        .and_then(|()| compatible(published, &preview))
        .and_then(|()| preview.validate())
        .err()
        .map(|e| e.to_string())
    } else {
      None
    };
    Ok(Reconciliation {
      changes: review.changes,
      unresolved: review.unresolved,
      preview: (review.unresolved == 0 && problem.is_none()).then_some(preview),
      problem,
    })
  }
}

fn compatible(before: &Project, after: &Project) -> Result<(), Error> {
  for (id, entry) in before.entries() {
    if let Ok(other) = after.get(id) {
      entry.object.check_replacement(id, &other.object)?;
    }
  }
  Ok(())
}

impl Review {
  fn visit(
    &mut self,
    base: &Project,
    working: &Project,
    published: &Project,
    mut out: Option<&mut Project>,
  ) {
    let projects = [base, working, published];
    let ids = projects
      .iter()
      .flat_map(|p| p.objects.keys())
      .collect::<BTreeSet<_>>();
    for id in ids {
      let values = projects.map(|p| p.objects.get(id).map(Arc::as_ref));
      let [a, b, c] = values;
      if a == b && a == c {
        continue;
      }
      let first = self.changes.len();
      let mut owner = Owner {
        review: self,
        object: id,
        item: None,
      };
      let entry = match values {
        [Some(a), Some(b), Some(c)] if same_kind(a, b) && same_kind(a, c) => {
          Some(owner.entry([a, b, c]))
        }
        _ => {
          let index = owner.pick(Part::Object, &values, |e| e.map(summary::entry));
          values[index].cloned()
        }
      };
      for change in &mut self.changes[first..] {
        summary::name_inputs(change, projects);
      }
      if let Some(out) = out.as_deref_mut() {
        match entry {
          Some(e) => {
            out.objects.insert(id.clone(), Arc::new(e));
          }
          None => {
            out.objects.remove(id);
          }
        }
      }
    }
  }
}

fn same_kind(a: &Entry, b: &Entry) -> bool {
  std::mem::discriminant(&a.object) == std::mem::discriminant(&b.object)
}

impl Owner<'_> {
  fn pick<T: PartialEq>(
    &mut self,
    part: Part,
    [base, work, head]: &[T; 3],
    describe: impl Fn(&T) -> Option<String>,
  ) -> usize {
    let origin = match (base != work, base != head, work == head) {
      (false, false, _) => return 0,
      (true, false, _) => ChangeSource::Working,
      (false, true, _) => ChangeSource::Published,
      (true, true, true) => ChangeSource::Both,
      (true, true, false) => ChangeSource::Conflict,
    };
    self.record(part, origin, [base, work, head].map(describe))
  }

  fn record(
    &mut self,
    part: Part,
    source: ChangeSource,
    descriptions: [Option<String>; 3],
  ) -> usize {
    self.record_with_order(part, source, descriptions, None)
  }

  fn record_with_order(
    &mut self,
    part: Part,
    source: ChangeSource,
    descriptions: [Option<String>; 3],
    ordered: Option<Arc<BTreeSet<Id>>>,
  ) -> usize {
    let [base, working, published] = summary::excerpts(descriptions);
    let at = Address {
      object: self.object.clone(),
      item: self.item.cloned(),
      part,
    };
    let choice = if source == ChangeSource::Conflict {
      let resolution = self.review.choices.remove(&at);
      if resolution.is_none() {
        self.review.unresolved += 1;
      }
      resolution
    } else {
      None
    };
    self.review.changes.push(ComponentChange {
      at,
      source,
      choice,
      base,
      working,
      published,
      ordered,
    });
    if source == ChangeSource::Published || choice == Some(Side::Published) {
      2
    } else {
      1
    }
  }

  fn field<T: Clone + PartialEq>(
    &mut self,
    part: Part,
    values: [&T; 3],
    label: impl Fn(&T) -> String,
  ) -> T {
    values[self.pick(part, &values, |v| Some(label(v)))].clone()
  }
}
