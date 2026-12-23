//! A signed update should reopen the same results, not the first page of a
//! large library. Keep only row identities, never the index or the media.
use super::{Anchor, Departure, Drawer, Group, Library, Selection};
use crate::model::Scope;
use review_core::Id;
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Browsing {
  frame_inputs: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  order: Option<super::order::Reading>,
  frame_offset: f32,
  #[serde(skip_serializing_if = "Option::is_none")]
  frame_bookmark: Option<super::frames::Bookmark>,
  #[serde(skip_serializing_if = "super::frames::FrameTree::is_empty")]
  frame_tree: super::frames::FrameTree,
  query: String,
  assets: Position,
  clips: Position,
  scenes: Position,
  shots: Position,
  departures: Vec<Departure>,
}

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Position {
  drawer: Drawer,
  selection: Selection,
  first: Option<(Id, usize)>,
  inset: f32,
  unfiltered: Option<Id>,
  unfiltered_inset: f32,
}

impl Group {
  fn position(&self) -> Position {
    let anchor = self.anchor();
    Position {
      drawer: self.drawer,
      selection: self.selection.clone(),
      inset: anchor.as_ref().map_or(0., |a| a.inset),
      first: anchor.map(|a| (a.id, a.index)),
      unfiltered: self.bookmark.as_ref().map(|r| r.id.clone()),
      unfiltered_inset: self.bookmark.as_ref().map_or(0., |r| r.inset),
    }
  }

  fn resume(&mut self, scope: Scope, position: Position, searching: bool) {
    if position.selection.request(scope).validate().is_err() {
      return;
    }
    self.drawer = position.drawer;
    self.selection = position.selection;
    self.scroll = Default::default();
    if searching || self.selection.active() {
      self.bookmark = position.unfiltered.map(|id| Anchor {
        index: self.ids.iter().position(|key| *key == id).unwrap_or(0),
        id,
        inset: position.unfiltered_inset,
        previous: None,
        next: None,
      });
    }
    self.pending_anchor = position.first.map(|(id, index)| Anchor {
      id,
      index,
      inset: position.inset,
      previous: None,
      next: None,
    });
  }
}

impl Library {
  pub fn browsing(&self) -> Browsing {
    Browsing {
      frame_inputs: self.page.inputs(),
      order: self.page.order().map(|side| self.order.save(side)),
      frame_offset: self.frame_scroll.offset(),
      frame_bookmark: self.frame_scroll.save(),
      frame_tree: self.frame_tree.clone(),
      query: self.query.clone(),
      assets: self.group(Scope::Assets).position(),
      clips: self.group(Scope::Clips).position(),
      scenes: self.group(Scope::Scenes).position(),
      shots: self.group(Scope::Shots).position(),
      departures: self.departures.clone(),
    }
  }
  pub fn resume(&mut self, state: Browsing) {
    if state == Browsing::default() {
      return;
    }
    if let Some(order) = state.order {
      self.page = super::BrowserPage::Order(order.side);
      self.order.resume(order);
    }
    self.page.set_inputs(state.frame_inputs);
    self.frame_tree = state.frame_tree;
    self
      .frame_scroll
      .restore(state.frame_offset, state.frame_bookmark);
    self.query = state.query;
    self.departures = state.departures;
    let searching = !self.query.is_empty();
    for (scope, position) in
      Scope::ALL
        .into_iter()
        .zip([state.assets, state.clips, state.scenes, state.shots])
    {
      self.group_mut(scope).resume(scope, position, searching);
    }
    self.filter();
  }
}
