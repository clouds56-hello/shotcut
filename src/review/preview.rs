use super::*;
use std::mem;

// Only the active sequence changes. The search field, filters, panel settings
// and flag history continue to belong to the review behind the preview.
pub(super) struct ReturnPoint {
  visible: Vec<usize>,
  cursor: Option<(usize, u64)>,
  marker: Option<usize>,
  marks: marks::Marks,
  tape: tape::SourceTape,
  pool_scroll: UniformListScrollHandle,
  inspector_scroll: gpui::ScrollHandle,
}

fn finished(boundary: Option<f32>, row: Option<usize>, count: usize) -> bool {
  boundary.is_some_and(|rate| rate > 0.) && row.is_some_and(|index| index + 1 == count)
}

impl Review {
  pub(super) fn back_to_review_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    button("back-to-review", "Back to review    Esc", true)
      .flex_none()
      .h(px(24.))
      .on_click(cx.listener(|view, _, _, cx| view.end_pick_preview(cx)))
  }

  pub(super) fn review_tape(&self) -> &tape::SourceTape {
    self
      .preview
      .as_ref()
      .map_or(&self.tape, |saved| &saved.tape)
  }

  pub(super) fn start_pick_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_play_picks() || self.scrub.is_some() || self.tape.dragging() {
      return;
    }
    let picks = self.picked_indices();
    let Some(&first) = picks.first() else { return };
    self.clear_skim(cx);
    self.focus_player(window, cx);
    let cursor = self.selected.map(|index| {
      let clip = &self.library.clips[index];
      let time = self
        .restore
        .as_ref()
        .filter(|(id, _)| *id == clip.segment_id)
        .map_or_else(|| self.review_position(clip), |(_, time)| *time);
      (index, time)
    });
    self.tape.park();
    self.preview = Some(ReturnPoint {
      visible: mem::replace(&mut self.visible, picks),
      cursor,
      marker: self.point_index,
      marks: self.marks,
      tape: mem::take(&mut self.tape),
      pool_scroll: mem::replace(&mut self.scroll, UniformListScrollHandle::new()),
      inspector_scroll: self.inspector_scroll.clone(),
    });
    self.tape.enabled = true;
    self.tape.rebuild(&self.library.clips, &self.visible);
    // A fresh load also cancels a range loop on the same first clip.
    self.selected = None;
    self.seek_row(0, self.library.clips[first].start_ms, 1., cx);
  }

  pub(super) fn preview_finished(&self, boundary: Option<f32>) -> bool {
    // Only a natural forward stop ends the preview. Seeking to the last
    // frame, pausing, or stepping backward must leave the viewer open.
    self.preview.is_some()
      && boundary.is_some()
      && finished(boundary, self.current_row(), self.visible.len())
  }

  pub(super) fn end_pick_preview(&mut self, cx: &mut Context<Self>) {
    let Some(saved) = self.preview.take() else {
      return;
    };
    self.visible = saved.visible;
    self.selected = saved.cursor.map(|(index, _)| index);
    self.point_index = saved.marker;
    self.restore = None;
    // Invalidate the preview's pending seeks before restoring the saved tape.
    self.load_media(cx);
    self.tape = saved.tape;
    if let Some((_, time)) = saved.cursor {
      self.tape.restore_paused(time);
    }
    self.marks = saved.marks;
    self.scroll = saved.pool_scroll;
    self.inspector_scroll = saved.inspector_scroll;
    cx.notify();
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_the_last_natural_forward_stop_returns_to_review() {
    assert!(finished(Some(1.), Some(0), 1));
    assert!(finished(Some(4.), Some(2), 3));
    assert!(!finished(Some(1.), Some(0), 2));
    assert!(!finished(Some(-1.), Some(0), 1));
    assert!(!finished(None, Some(2), 3));
    assert!(!finished(Some(1.), None, 0));
  }
}
