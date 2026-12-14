use super::*;
use std::mem;

// Only the active sequence changes. The search field, filters, panel settings
// and flag history continue to belong to the review behind the preview.
pub(super) struct ReturnPoint {
  pub(super) version: Option<u64>,
  music: Option<music::Music>,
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
    icon_button("back-to-review", Icon::Back, false, "Back to review    Esc")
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
    if picks.is_empty() || self.drafts.busy() {
      return;
    }
    self.focus_player(window, cx);
    self.park_review(picks, None, cx);
    self.tape.rebuild(&self.library.clips, &self.visible);
    self.seek_tape(0, 1., cx);
  }

  pub(super) fn park_review(
    &mut self,
    shots: Vec<usize>,
    version: Option<u64>,
    cx: &mut Context<Self>,
  ) {
    self.clear_skim(cx);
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
    self.music.pause();
    self.preview = Some(ReturnPoint {
      version,
      music: version.map(|_| mem::take(&mut self.music)),
      visible: mem::replace(&mut self.visible, shots),
      cursor,
      marker: self.point_index,
      marks: self.marks,
      tape: mem::take(&mut self.tape),
      pool_scroll: mem::replace(&mut self.scroll, UniformListScrollHandle::new()),
      inspector_scroll: self.inspector_scroll.clone(),
    });
    self.tape.enabled = true;
    // A fresh load also cancels a range loop on the same first clip.
    self.selected = None;
  }

  pub(super) fn park_sequence_music(&mut self) {
    if let Some(saved) = &mut self.preview
      && saved.music.is_none()
    {
      saved.music = Some(mem::take(&mut self.music));
    }
  }

  pub(super) fn preview_finished(&self, boundary: Option<f32>) -> bool {
    // Only a natural forward stop ends the preview. Seeking to the last
    // frame, pausing, or stepping backward must leave the viewer open.
    self
      .preview
      .as_ref()
      .is_some_and(|saved| saved.version.is_none())
      && self.tape.sequence_id.is_none()
      && !self.tape.order_changed()
      && !self.tape.moving_shot()
      && boundary.is_some()
      && finished(boundary, self.current_row(), self.visible.len())
  }

  pub(super) fn end_pick_preview(&mut self, cx: &mut Context<Self>) {
    if !self.intercept_preview_exit(cx) {
      self.return_to_review(cx);
    }
  }

  pub(super) fn return_to_review(&mut self, cx: &mut Context<Self>) {
    if let Some(id) = self.tape.sequence_id.clone() {
      self.sequence_positions.insert(id, self.tape_position());
    }
    let Some(saved) = self.preview.take() else {
      return;
    };
    if !self.comparing_versions()
      && let Some(version) = saved.version
    {
      self.drafts.follow_version(version);
    }
    self.versions = None;
    self.drafts.clear_copy();
    self.visible = saved.visible;
    self.selected = saved.cursor.map(|(index, _)| index);
    self.point_index = saved.marker;
    self.restore = None;
    // Invalidate the preview's pending seeks before restoring the saved tape.
    self.tape = Default::default();
    self.load_media(cx);
    self.tape = saved.tape;
    if let Some(music) = saved.music {
      self.music = music;
    }
    self.sync_music(cx);
    if let Some((_, time)) = saved.cursor {
      self.tape.restore_paused(time);
    }
    self.marks = saved.marks;
    self.scroll = saved.pool_scroll;
    self.inspector_scroll = saved.inspector_scroll;
    self.refresh_library_uses(cx);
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
