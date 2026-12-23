//! Keep the input at the centre of a parked list in place when a sibling
//! is added, hidden or removed. Playback owns a different sample each time.
use super::{FrameInput, Outline, occurrence};
use gpui::{Div, UniformListScrollHandle, point, px};
use review_core::Time;
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, rc::Rc};

pub fn row_height(compact: bool) -> f32 {
  if compact { 38. } else { 52. }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bookmark {
  path: String,
  at: Time,
  line: usize,
  compact: bool,
}

#[derive(Default)]
pub struct FrameScroll {
  pub handle: UniformListScrollHandle,
  pub reveal_layer: bool,
  bookmark: Rc<RefCell<Option<Bookmark>>>,
}

impl FrameScroll {
  pub fn offset(&self) -> f32 {
    f32::from(-self.handle.0.borrow().base_handle.offset().y).max(0.)
  }

  pub(crate) fn save(&self) -> Option<Bookmark> {
    if self.offset() > 0. {
      self.bookmark.borrow().clone()
    } else {
      None
    }
  }

  pub(crate) fn restore(&mut self, offset: f32, bookmark: Option<Bookmark>) {
    *self = Self::default();
    if offset.is_finite() && offset > 0. {
      self.set_offset(offset);
      self.bookmark.replace(bookmark);
    }
  }

  fn set_offset(&self, offset: f32) {
    self
      .handle
      .0
      .borrow()
      .base_handle
      .set_offset(point(px(0.), -px(offset)));
  }

  pub fn clear_bookmark(&self) {
    self.bookmark.take();
  }

  /// Do this after layout. A reveal request can move the list between
  /// construction of a row and its first appearance in the window.
  pub fn track(&self, row: Div, path: String, at: Time, line: usize, compact: bool) -> Div {
    let bookmark = self.bookmark.clone();
    row.on_children_prepainted(move |children, window, _| {
      // The final child is the full height of the button. Include the
      // small gap between buttons in the row that owns it.
      let Some(button) = children.last() else {
        return;
      };
      let y = window.content_mask().bounds.center().y - button.top();
      if y >= px(0.) && y < px(row_height(compact)) {
        bookmark.replace(Some(Bookmark {
          path: path.clone(),
          at,
          line,
          compact,
        }));
      }
    })
  }

  pub fn align(&self, rows: &[FrameInput], outline: &Outline, at: Time, compact: bool) {
    if outline.items.is_empty() {
      return;
    }
    let Some(mark) = self.bookmark.take() else {
      return;
    };
    let offset = self.offset();
    if self.reveal_layer
      || mark.at != at
      || offset <= 0.
      || self.handle.0.borrow().deferred_scroll_to_item.is_some()
    {
      return;
    }
    let same = |item: &super::Item| occurrence(rows, item.row) == mark.path;
    let line = if outline.items.get(mark.line).is_some_and(same) {
      mark.line
    } else if let Some(line) = outline.items.iter().position(same) {
      line
    } else {
      return;
    };
    let shift = line as f32 * row_height(compact) - mark.line as f32 * row_height(mark.compact);
    if shift != 0. {
      self.set_offset((offset + shift).max(0.));
    }
  }
}
