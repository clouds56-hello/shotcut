//! Browser ordering follows the document. Scrolling and the corresponding
//! thumbnail working set are independent for assets and clips.
use crate::model::{Model, Scope};
use gpui::{ScrollStrategy, UniformListScrollHandle};
use review_core::{Id, Object, Project};
use std::ops::Range;

#[derive(Default)]
pub struct Group {
  pub ids: Vec<Id>,
  pub scroll: UniformListScrollHandle,
  pub visible: Range<usize>,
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
  scheduled: Option<(Scope, Range<usize>)>,
}

impl Library {
  pub fn open(m: &Model) -> Self {
    let mut browser = Self::default();
    browser.refresh(&m.project);
    browser.reveal(m);
    browser
  }

  pub fn refresh(&mut self, project: &Project) {
    let mut assets = Vec::new();
    let mut clips = Vec::new();
    for (id, entry) in project.entries() {
      let (items, rank) = match entry.object {
        Object::Scene2D(_) => (&mut assets, 0),
        Object::Media(_) => (&mut assets, 1),
        Object::Animation(_) => (&mut assets, 2),
        Object::Clip(_) => (&mut clips, 0),
        _ => continue,
      };
      items.push((rank, entry.name.to_lowercase(), id.clone()));
    }
    for (group, mut items) in [(&mut self.assets, assets), (&mut self.clips, clips)] {
      items.sort_unstable();
      group.replace(items.into_iter().map(|(_, _, id)| id).collect());
    }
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
