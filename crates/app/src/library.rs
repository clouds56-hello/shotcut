//! Browser ordering follows the document. Scrolling and the corresponding
//! thumbnail working set are independent for each browsing scope.
use crate::model::{Model, Scope};
use gpui::{ScrollStrategy, UniformListScrollHandle};
use review_core::{Id, Project, SearchTerms, SourceIndex, SourceMatch, Time};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
mod counts;
pub mod frames;
mod ranges;
pub use ranges::ClipRanges;
mod order;
pub use order::{BrowserPage, CARD_HEIGHT, ShotList, ShotSide};
mod places;
mod resume;
pub use places::ROW_HEIGHT;
use places::{Anchor, Departure};
pub use resume::Browsing;
mod selection;
pub use selection::{Drawer, Score, Selection};

#[derive(Default)]
pub struct Group {
  pub ids: Vec<Id>,
  pub total: usize,
  pub selection: Selection,
  pub drawer: Drawer,
  pub loading: bool,
  pub error: Option<String>,
  pending_anchor: Option<Anchor>,
  pub scroll: UniformListScrollHandle,
  pub visible: Range<usize>,
  bookmark: Option<Anchor>,
}

impl Group {
  /// Never expose stale IDs or an apparent empty result while counting.
  fn unavailable(&mut self, problem: Option<String>) {
    self.pending_anchor = self.anchor();
    self.ids.clear();
    self.visible = 0..0;
    self.loading = problem.is_none();
    self.error = problem;
  }

  fn replace(&mut self, ids: Vec<Id>) {
    let row = self
      .pending_anchor
      .take()
      .or_else(|| self.anchor().filter(|r| r.scrolled()));
    self.loading = false;
    self.error = None;
    self.ids = ids;
    if let Some(row) = row {
      self.position_at(row);
    } else {
      let first = self.visible.start.min(self.ids.len().saturating_sub(1));
      self.visible = first..(first + self.visible.len().max(1)).min(self.ids.len());
    }
  }

  fn refilter(&mut self, empty: bool) {
    if !empty && self.bookmark.is_none() {
      self.bookmark = self.anchor();
    }
    self.pending_anchor = None;
    self.scroll = Default::default();
    self.visible = 0..0;
  }

  fn restore(&mut self) {
    if let Some(row) = self.bookmark.take() {
      self.position_at(row);
    }
  }

  fn preload(&self) -> Range<usize> {
    // Keep a margin on both sides and change the batch only every few rows.
    const PAGE: usize = 8;
    let first = self.visible.start / PAGE;
    let after = self.visible.end.div_ceil(PAGE);
    first.saturating_sub(1) * PAGE..((after + 1) * PAGE).min(self.ids.len())
  }
}

/// A search can point at an observation or a specific held PNG. Both
/// the thumbnail and the selected source should land at that local time.
pub struct Cue {
  pub at: Time,
  pub member: Option<review_core::FrameMember>,
}

/// Authored uses across the project and under the selected sequence tab.
/// Missing counts mean the walk is unfinished or unavailable.
#[derive(Clone, Copy, Default)]
pub struct UseCounts {
  pub project: Option<usize>,
  pub sequence: Option<usize>,
}

#[derive(Default)]
pub struct Library {
  /// Ordered placements and frame inputs never reorder the four
  /// collections, change their filters or share their scroll handles.
  pub page: BrowserPage,
  pub order: order::OrderScroll,
  pub frame_scroll: frames::FrameScroll,
  pub frame_tree: frames::FrameTree,
  groups: [Group; Scope::ALL.len()],
  departures: Vec<Departure>,
  index: SourceIndex,
  counts: counts::Counts,
  pub sequences: Vec<Id>,
  pub query: String,
  pub cues: BTreeMap<Id, Cue>,
  pub parts: BTreeMap<Id, SourceMatch>,
  pub ambiguous: BTreeSet<Id>,
  pub clip_inputs: BTreeMap<Id, ClipRanges>,
  pub shot_inputs: BTreeSet<Id>,
  scheduled: Option<(Scope, Range<usize>)>,
}

impl Library {
  pub fn open(m: &Model, root: &review_media::MediaRoot) -> Self {
    let mut browser = Self::default();
    browser.counts.poll(m);
    browser.refresh(&m.project, root, false);
    browser.reveal(m);
    browser
  }

  pub fn refresh(
    &mut self,
    project: &Project,
    root: &review_media::MediaRoot,
    changed_routes: bool,
  ) {
    // Rating, note and name edits have no bearing on usage. Keep the
    // current walk and scroll handle when only metadata changed.
    if changed_routes {
      self.counts.invalidate();
    }
    self.sequences = project
      .entries()
      .filter(|(_, entry)| matches!(entry.object, review_core::Object::Sequence(_)))
      .map(|(id, _)| id.clone())
      .collect();
    self.index = SourceIndex::with_folder_labels(project, |id| root.folder_label(id));
    self.ambiguous.clear();
    self.clip_inputs.clear();
    self.shot_inputs.clear();
    for group in &mut self.groups {
      group.total = 0;
    }
    let mut names = BTreeMap::new();
    for hit in self.index.find(&SearchTerms::default()) {
      self.groups[hit.scope as usize].total += 1;
      if let Some(id) = hit.source {
        match hit.scope {
          Scope::Clips => {
            if let (Some(start), Some(duration)) = (hit.facts.source_start, hit.facts.duration)
              && let Ok(end) = start.boundary_plus(duration)
            {
              self
                .clip_inputs
                .entry(id.clone())
                .or_default()
                .push(hit.id.clone(), start, end);
            }
          }
          Scope::Shots => {
            self.shot_inputs.insert(id.clone());
          }
          _ => (),
        }
      }
      if let Some(other) = names.insert((hit.kind, hit.name.to_lowercase()), hit.id) {
        self.ambiguous.extend([other.clone(), hit.id.clone()]);
      }
    }
    for ranges in self.clip_inputs.values_mut() {
      ranges.prepare();
    }
    self.filter();
  }

  pub fn search(&mut self, query: String) {
    if self.query == query {
      return;
    }
    self.query = query;
    for step in &mut self.departures {
      step.rows.fill(None);
    }
    for group in &mut self.groups {
      group.refilter(self.query.is_empty() && !group.selection.active());
    }
    self.filter();
  }

  pub fn refine(&mut self, scope: Scope, mut selection: Selection) {
    if !selection.counts() {
      selection.here = false
    }
    let empty = self.query.is_empty() && !selection.active();
    if self.group(scope).selection == selection {
      return;
    }
    self.browsed(scope);
    let group = self.group_mut(scope);
    group.selection = selection;
    group.refilter(empty);
    self.filter();
  }

  pub fn poll(&mut self, m: &Model) -> bool {
    let (project, sequence) = self.counts.poll(m);
    if !project && !sequence {
      return false;
    }
    // Unfiltered lists are available immediately. A badge update alone
    // leaves the visible rows, scroll anchor and thumbnail batch intact.
    if self.groups.iter().any(|group| {
      let s = &group.selection;
      s.counts() && if s.here { sequence } else { project }
    }) {
      self.filter();
    }
    true
  }

  pub fn uses(&self, id: &Id) -> UseCounts {
    let known = |here| self.counts.get(here).ok().flatten().map(|c| c.count(id));
    UseCounts {
      project: known(false),
      sequence: known(true),
    }
  }

  fn filter(&mut self) {
    self.cues.clear();
    self.parts.clear();
    let terms = SearchTerms::new(&self.query);
    for (scope, group) in Scope::ALL.into_iter().zip(&mut self.groups) {
      let mut filter = group.selection.request(scope);
      let counts = if group.selection.counts() {
        match self.counts.get(group.selection.here) {
          Ok(Some(c)) => {
            filter.sequence = c.sequence().cloned();
            Some(c)
          }
          Ok(None) => {
            group.unavailable(None);
            continue;
          }
          Err(e) => {
            group.unavailable(Some(e.to_owned()));
            continue;
          }
        }
      } else {
        None
      };
      let rows = match self
        .index
        .select(&terms, &filter, group.selection.order, counts)
      {
        Ok(rows) => rows,
        Err(e) => {
          group.unavailable(Some(e.to_owned()));
          continue;
        }
      };
      let mut ids = Vec::with_capacity(rows.len());
      for hit in rows {
        if let Some(at) = hit.at {
          self.cues.insert(
            hit.id.clone(),
            Cue {
              at,
              member: hit.frame,
            },
          );
        }
        if let Some(detail) = hit.matched {
          self.parts.insert(hit.id.clone(), detail.clone());
        }
        ids.push(hit.id.clone());
      }
      group.replace(ids);
      if self.query.is_empty() && !group.selection.active() {
        group.restore();
      }
    }
    self.scheduled = None;
  }

  pub fn group_mut(&mut self, scope: Scope) -> &mut Group {
    &mut self.groups[scope as usize]
  }

  pub fn group(&self, scope: Scope) -> &Group {
    &self.groups[scope as usize]
  }

  pub fn displayed(&mut self, scope: Scope, range: Range<usize>) {
    self.group_mut(scope).visible = range;
  }

  /// An explicit request for neighbouring selections starts at the open
  /// selection or at the closest preceding in-point on the recording.
  pub fn center_selection(&self, m: &Model) {
    let Some(active) = m.source.as_ref() else {
      return;
    };
    let group = self.group(Scope::Clips);
    let selected = group.ids.iter().position(|id| id == active);
    let preceding = || {
      if group.selection.source.as_ref() != Some(active) {
        return None;
      }
      let at = m.current();
      group
        .ids
        .iter()
        .enumerate()
        .filter_map(|(i, id)| {
          let c = m.project.clip(id).ok()?;
          (c.span.start <= at).then_some((c.span.start, i))
        })
        .max()
        .map(|(_, i)| i)
    };
    if let Some(i) = selected.or_else(preceding) {
      group
        .scroll
        .scroll_to_item_strict(i, ScrollStrategy::Center);
    }
  }

  pub fn reveal(&self, m: &Model) {
    let group = self.group(m.scope);
    if let Some(id) = m.source.as_ref()
      && let Some(i) = group.ids.iter().position(|item| item == id)
    {
      group.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
    }
  }

  pub fn needs_thumbnails(&self, scope: Scope) -> bool {
    self
      .scheduled
      .as_ref()
      .is_none_or(|(old, range)| *old != scope || *range != self.group(scope).preload())
  }

  pub fn schedule(&mut self, scope: Scope, output: &mut Vec<Id>) {
    let group = self.group(scope);
    let range = group.preload();
    output.extend_from_slice(&group.ids[range.clone()]);
    self.scheduled = Some((scope, range));
  }
}
