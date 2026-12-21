//! Browser ordering follows the document. Scrolling and the corresponding
//! thumbnail working set are independent for assets and clips.
use crate::model::{Model, Scope};
use gpui::{ScrollStrategy, UniformListScrollHandle};
use review_core::{Id, Project, SearchTerms, SourceIndex, SourceMatch, Time};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
mod counts;
mod resume;
pub use resume::Browsing;
mod selection;
pub use selection::{Drawer, Score, Selection};

#[derive(Default)]
pub struct Group {
  pub ids: Vec<Id>,
  pub selection: Selection,
  pub drawer: Drawer,
  pub loading: bool,
  pub error: Option<String>,
  pending_anchor: Option<(Id, usize)>,
  pub scroll: UniformListScrollHandle,
  pub visible: Range<usize>,
  bookmark: Option<(UniformListScrollHandle, Option<Id>, usize)>,
}

impl Group {
  pub fn count_label(&self) -> String {
    if self.loading {
      "…".into()
    } else if self.error.is_some() {
      "!".into()
    } else if self.ids.len() >= 10_000 {
      format!("{}k", self.ids.len() / 1000)
    } else {
      self.ids.len().to_string()
    }
  }

  fn first(&self) -> Option<(Id, usize)> {
    let start = self.visible.start;
    self.ids.get(start).cloned().map(|id| (id, start))
  }

  /// Never expose stale IDs or an apparent empty result while counting.
  fn unavailable(&mut self, problem: Option<String>) {
    if self.pending_anchor.is_none() {
      self.pending_anchor = self.first();
    }
    self.ids.clear();
    self.visible = 0..0;
    self.loading = problem.is_none();
    self.error = problem;
  }

  fn replace(&mut self, ids: Vec<Id>) {
    self.loading = false;
    self.error = None;
    // Follow the first visible item if another process inserts a row above it.
    // When that item leaves the list, stay at the same ordinal.
    let mut start = self.visible.start;
    if let Some((id, old)) = self.pending_anchor.take().or_else(|| self.first())
      && old > 0
    {
      start = ids
        .iter()
        .position(|other| other == &id)
        .unwrap_or(old)
        .min(ids.len().saturating_sub(1));
      if start != self.visible.start {
        self
          .scroll
          .scroll_to_item_strict(start, ScrollStrategy::Top);
      }
    }
    self.ids = ids;
    let start = start.min(self.ids.len().saturating_sub(1));
    let len = self.visible.len().max(1);
    self.visible = start..(start + len).min(self.ids.len());
  }

  fn refilter(&mut self, empty: bool) {
    if !empty && self.bookmark.is_none() {
      let first = self.visible.start;
      self.bookmark = Some((
        std::mem::take(&mut self.scroll),
        self.ids.get(first).cloned(),
        first,
      ));
    }
    self.pending_anchor = None;
    self.scroll = Default::default();
    self.visible = 0..0;
  }

  fn restore(&mut self) {
    if let Some((scroll, id, i)) = self.bookmark.take() {
      self.scroll = scroll;
      if let Some(id) = id
        && let Some(position) = self.ids.iter().position(|k| k == &id)
        && position != i
      {
        self
          .scroll
          .scroll_to_item_strict(position, ScrollStrategy::Top);
      }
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

#[derive(Default)]
pub struct Library {
  pub assets: Group,
  pub clips: Group,
  index: SourceIndex,
  counts: counts::Counts,
  pub query: String,
  pub notes: BTreeMap<Id, Time>,
  pub parts: BTreeMap<Id, SourceMatch>,
  pub ambiguous: BTreeSet<Id>,
  pub parents: BTreeSet<Id>,
  scheduled: Option<(Scope, Range<usize>)>,
}

impl Library {
  pub fn open(m: &Model, root: &review_media::MediaRoot) -> Self {
    let mut browser = Self::default();
    browser.counts.poll(m, false, false);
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
    self.index = SourceIndex::with_folder_labels(project, |id| root.folder_label(id));
    self.ambiguous.clear();
    self.parents.clear();
    let mut names = BTreeMap::new();
    for hit in self.index.find(&SearchTerms::default()) {
      if let Some(id) = hit.source {
        self.parents.insert(id.clone());
      }
      if let Some(other) = names.insert((hit.kind, hit.name.to_lowercase()), hit.id) {
        self.ambiguous.extend([other.clone(), hit.id.clone()]);
      }
    }
    self.filter();
  }

  pub fn search(&mut self, query: String) {
    if self.query == query {
      return;
    }
    self.query = query;
    for group in [&mut self.assets, &mut self.clips] {
      group.refilter(self.query.is_empty() && !group.selection.active());
    }
    self.filter();
  }

  pub fn refine(&mut self, scope: Scope, mut selection: Selection) {
    if !selection.counts() {
      selection.here = false
    }
    let empty = self.query.is_empty() && !selection.active();
    let group = self.group_mut(scope);
    if group.selection == selection {
      return;
    }
    group.selection = selection;
    group.refilter(empty);
    self.filter();
  }

  pub fn poll(&mut self, m: &Model) -> bool {
    let wants = |here| {
      [&self.assets, &self.clips]
        .iter()
        .any(|g| g.selection.counts() && g.selection.here == here)
    };
    if self.counts.poll(m, wants(false), wants(true)) {
      self.filter();
      true
    } else {
      false
    }
  }

  pub fn uses(&self, scope: Scope, id: &Id) -> Option<usize> {
    let s = &self.group(scope).selection;
    if !s.counts() {
      return None;
    }
    Some(self.counts.get(s.here).ok()??.count(id))
  }

  fn filter(&mut self) {
    self.notes.clear();
    self.parts.clear();
    let terms = SearchTerms::new(&self.query);
    for (scope, group) in [
      (Scope::Assets, &mut self.assets),
      (Scope::Clips, &mut self.clips),
    ] {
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
          self.notes.insert(hit.id.clone(), at);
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
    match scope {
      Scope::Assets => &mut self.assets,
      Scope::Clips => &mut self.clips,
    }
  }

  pub fn group(&self, scope: Scope) -> &Group {
    match scope {
      Scope::Assets => &self.assets,
      Scope::Clips => &self.clips,
    }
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
    let group = &self.clips;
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
