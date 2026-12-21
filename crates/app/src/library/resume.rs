//! A signed update should reopen the same results, not the first page of a
//! large library. Keep only row identities, never the index or the media.
use super::{Drawer, Group, Library, Selection};
use crate::model::Scope;
use gpui::ScrollStrategy;
use review_core::Id;
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Browsing {
  query: String,
  assets: Position,
  clips: Position,
}

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Position {
  drawer: Drawer,
  selection: Selection,
  first: Option<(Id, usize)>,
  unfiltered: Option<Id>,
}

impl Group {
  fn position(&self) -> Position {
    Position {
      drawer: self.drawer,
      selection: self.selection.clone(),
      first: self.first().or_else(|| self.pending_anchor.clone()),
      unfiltered: self.bookmark.as_ref().and_then(|(_, id, _)| id.clone()),
    }
  }

  fn resume(&mut self, scope: Scope, position: Position, searching: bool) {
    if position.selection.request(scope).validate().is_err() {
      return;
    }
    self.drawer = position.drawer;
    self.selection = position.selection;
    if searching || self.selection.active() {
      let i = position
        .unfiltered
        .as_ref()
        .and_then(|id| self.ids.iter().position(|v| v == id))
        .unwrap_or(0);
      let scroll = std::mem::take(&mut self.scroll);
      if i != 0 {
        scroll.scroll_to_item_strict(i, ScrollStrategy::Top);
      }
      self.bookmark = Some((scroll, position.unfiltered, i));
    }
    // An asynchronous usage filter restores its row after counts arrive.
    self.pending_anchor = position.first;
  }
}

impl Library {
  pub fn browsing(&self) -> Browsing {
    Browsing {
      query: self.query.clone(),
      assets: self.assets.position(),
      clips: self.clips.position(),
    }
  }
  pub fn resume(&mut self, state: Browsing) {
    if state == Browsing::default() {
      return;
    }
    self.query = state.query;
    self
      .assets
      .resume(Scope::Assets, state.assets, !self.query.is_empty());
    self
      .clips
      .resume(Scope::Clips, state.clips, !self.query.is_empty());
    self.filter();
  }
}
