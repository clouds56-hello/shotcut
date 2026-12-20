//! Browser ordering follows the document. Scrolling and the corresponding
//! thumbnail working set are independent for assets and clips.
use crate::model::{Model, Scope};
use gpui::{ScrollStrategy, UniformListScrollHandle};
use review_core::{Id, Project, SearchTerms, SourceIndex, SourceKind, SourceMatch, Time};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

#[derive(Default)]
pub struct Group {
  pub ids: Vec<Id>,
  pub scroll: UniformListScrollHandle,
  pub visible: Range<usize>,
  bookmark: Option<(UniformListScrollHandle, Option<Id>, usize)>,
}

impl Group {
  fn replace(&mut self, ids: Vec<Id>) {
    // Follow the first visible item if another process inserts a row above it.
    if self.visible.start > 0
      && let Some(id) = self.ids.get(self.visible.start)
      && let Some(next) = ids.iter().position(|other| other == id)
      && next != self.visible.start
    {
      self.scroll.scroll_to_item_strict(next, ScrollStrategy::Top);
    }
    self.ids = ids;
    let start = self.visible.start.min(self.ids.len().saturating_sub(1));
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
  pub query: String,
  pub notes: BTreeMap<Id, Time>,
  pub parts: BTreeMap<Id, SourceMatch>,
  pub ambiguous: BTreeSet<Id>,
  scheduled: Option<(Scope, Range<usize>)>,
}

impl Library {
  pub fn open(m: &Model, root: &review_media::MediaRoot) -> Self {
    let mut browser = Self::default();
    browser.refresh(&m.project, root);
    browser.reveal(m);
    browser
  }

  pub fn refresh(&mut self, project: &Project, root: &review_media::MediaRoot) {
    self.index = SourceIndex::with_folder_labels(project, |id| root.folder_label(id));
    self.ambiguous.clear();
    let mut names = BTreeMap::new();
    for hit in self.index.find(&SearchTerms::default()) {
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
      group.refilter(self.query.is_empty());
    }
    self.filter();
    if self.query.is_empty() {
      self.assets.restore();
      self.clips.restore();
    }
  }

  fn filter(&mut self) {
    let mut assets = Vec::new();
    let mut clips = Vec::new();
    self.notes.clear();
    self.parts.clear();
    let terms = SearchTerms::new(&self.query);
    for hit in self.index.find(&terms) {
      if let Some(at) = hit.at {
        self.notes.insert(hit.id.clone(), at);
      }
      if let Some(detail) = hit.matched {
        self.parts.insert(hit.id.clone(), detail.clone());
      }
      match hit.kind {
        SourceKind::Clip => clips.push(hit.id.clone()),
        _ => assets.push(hit.id.clone()),
      }
    }
    self.assets.replace(assets);
    self.clips.replace(clips);
    self.scheduled = None;
  }

  pub fn group(&self, scope: Scope) -> &Group {
    match scope {
      Scope::Assets => &self.assets,
      Scope::Clips => &self.clips,
    }
  }

  pub fn displayed(&mut self, scope: Scope, range: Range<usize>) {
    let group = match scope {
      Scope::Assets => &mut self.assets,
      Scope::Clips => &mut self.clips,
    };
    group.visible = range;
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
