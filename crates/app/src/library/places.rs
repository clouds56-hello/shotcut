//! A link from the inspector may reveal another part of a long result
//! list. Going back should recover the previous row, including a partially
//! scrolled thumbnail. Store identities and offsets, never cloned lists.
use super::{Group, Library, Model, Scope};
use crate::model::{CameraReturn, ReferenceSource};
use gpui::{point, px};
use review_core::{Id, Time};
use serde::{Deserialize, Serialize};

pub const ROW_HEIGHT: f32 = 54.;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Anchor {
  pub id: Id,
  pub index: usize,
  pub inset: f32,
  pub next: Option<Id>,
  pub previous: Option<Id>,
}

impl Anchor {
  pub(super) fn scrolled(&self) -> bool {
    self.index != 0 || self.inset > 0.
  }

  fn locate(&self, ids: &[Id]) -> usize {
    let find = |id: &Id| ids.iter().position(|key| key == id);
    if ids.get(self.index) == Some(&self.id) {
      return self.index;
    }
    find(&self.id)
      .or_else(|| self.next.as_ref().and_then(find))
      .or_else(|| self.previous.as_ref().and_then(find))
      .unwrap_or_else(|| self.index.min(ids.len().saturating_sub(1)))
  }
}

impl Group {
  pub(super) fn anchor(&self) -> Option<Anchor> {
    if let Some(pending) = &self.pending_anchor {
      return Some(pending.clone());
    }
    let top = self.scroll_top();
    let index = ((top / ROW_HEIGHT).floor() as usize).min(self.ids.len().saturating_sub(1));
    Some(Anchor {
      id: self.ids.get(index)?.clone(),
      index,
      inset: top % ROW_HEIGHT,
      next: self.ids.get(index + 1).cloned(),
      previous: index.checked_sub(1).and_then(|i| self.ids.get(i)).cloned(),
    })
  }

  pub(super) fn position_at(&mut self, row: Anchor) {
    if self.loading || self.error.is_some() {
      self.pending_anchor = Some(row);
      return;
    }
    self.pending_anchor = None;
    let index = row.locate(&self.ids);
    let inset = if (0.0..ROW_HEIGHT).contains(&row.inset) && !self.ids.is_empty() {
      row.inset
    } else {
      0.
    };
    // A queued reveal for the source we are leaving must not take over
    // the next layout when the browser was hidden or counts were pending.
    let mut state = self.scroll.0.borrow_mut();
    state.deferred_scroll_to_item = None;
    state
      .base_handle
      .set_offset(point(px(0.), -px(index as f32 * ROW_HEIGHT + inset)));
    self.visible = index..(index + self.visible.len().max(1)).min(self.ids.len());
  }

  pub fn scroll_top(&self) -> f32 {
    f32::from(-self.scroll.0.borrow().base_handle.offset().y).max(0.)
  }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Departure {
  owner: Option<Id>,
  scope: Scope,
  #[serde(default)]
  frame_offset: f32,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  camera: Option<CameraReturn>,
  pub(super) rows: [Option<Anchor>; Scope::ALL.len()],
}

impl Library {
  /// A chosen tab replaces the implicit tab on every pending return.
  pub fn chose(&mut self, scope: Scope) {
    for stop in &mut self.departures {
      stop.scope = scope;
    }
  }

  pub fn browsed(&mut self, scope: Scope) {
    self.chose(scope);
    for stop in &mut self.departures {
      stop.rows[scope as usize] = None;
    }
  }

  pub fn frame_offset(&self) -> f32 {
    f32::from(-self.frame_scroll.0.borrow().base_handle.offset().y).max(0.)
  }

  pub(super) fn restore_frame_offset(&mut self, offset: f32) {
    self.frame_scroll = Default::default();
    if offset.is_finite() && offset > 0. {
      self
        .frame_scroll
        .0
        .borrow()
        .base_handle
        .set_offset(point(px(0.), -px(offset)));
    }
  }

  pub fn follow(&mut self, model: &mut Model, id: Id, at: Time) -> anyhow::Result<()> {
    let mut before = Departure {
      owner: model.source.clone(),
      camera: CameraReturn::capture(model),
      scope: model.scope,
      frame_offset: self.frame_offset(),
      rows: Scope::ALL.map(|s| self.group(s).anchor()),
    };
    model.inspect_input(id, at)?;
    if before.owner != model.source {
      self.frame_scroll = Default::default();
    }
    if before.owner != model.source && before.owner.as_ref() == model.parent_id() {
      before.camera = before.camera.filter(|camera| camera.suspended(model));
      self.departures.push(before);
    }
    self.reconcile(model);
    self.reveal(model);
    Ok(())
  }

  /// Resolve after navigating back, before reconcile consumes the link.
  pub fn camera_on_return(&self, m: &Model) -> Option<ReferenceSource> {
    self
      .departures
      .iter()
      .rev()
      .find(|stop| stop.owner == m.source)?
      .camera
      .as_ref()?
      .restore(m)
  }

  /// A direct library selection starts a fresh path, leaving the new
  /// selection visible. Following a link reuses the existing path.
  pub fn picked(&mut self, m: &Model) {
    self.departures.clear();
    self.reveal(m);
  }

  /// Also called after a graph edit. Removed intermediate sources no
  /// longer have a return position, even if their ID is reused later.
  pub fn reconcile(&mut self, m: &mut Model) {
    if self.departures.is_empty() {
      return;
    }
    if let Some(i) = self.departures.iter().rposition(|s| s.owner == m.source) {
      let stop = self.departures.remove(i);
      m.scope = stop.scope;
      self.restore_frame_offset(stop.frame_offset);
      for (group, anchor) in self.groups.iter_mut().zip(stop.rows) {
        if let Some(row) = anchor {
          group.position_at(row);
        }
      }
      self.scheduled = None;
    }
    if m.source.is_none() {
      self.departures.clear();
    } else {
      let path = m.source_path();
      self.departures.retain(|stop| {
        stop
          .owner
          .as_ref()
          .is_none_or(|id| path[..path.len() - 1].contains(&id))
      });
    }
  }
}
