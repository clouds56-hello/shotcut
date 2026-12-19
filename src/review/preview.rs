use super::*;
use std::mem;

// Only the active sequence changes. The search field, filters, panel settings
// and flag history continue to belong to the review behind the preview.
pub(super) struct ReturnPoint {
  pub(super) version: Option<u64>,
  pub(super) monitor: crate::render::View,
  pub(super) refilter: bool,
  music: Option<music::Music>,
  visible: Vec<usize>,
  cursor: Option<(usize, u64)>,
  marker: Option<usize>,
  marks: marks::Marks,
  tape: tape::SourceTape,
  pool_scroll: UniformListScrollHandle,
  inspector_scroll: gpui::ScrollHandle,
}

impl ReturnPoint {
  pub(super) fn relink_sources(&mut self, clips: &[Clip]) {
    self.tape.relink_sources(clips);
  }

  pub(super) fn clip_cursor(&self) -> Option<(usize, u64)> {
    self.cursor
  }

  pub(super) fn include_clip(&mut self, clips: &[Clip], index: usize) {
    self.visible.push(index);
    self.tape.extend_library(clips, &self.visible);
    self.cursor.get_or_insert((index, clips[index].start_ms));
  }
}

fn finished(boundary: Option<f32>, row: Option<usize>, count: usize) -> bool {
  boundary.is_some_and(|rate| rate > 0.) && row.is_some_and(|index| index + 1 == count)
}

impl Review {
  pub(super) fn back_to_review_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let tip = self
      .return_target()
      .map_or_else(|| "Back to review    Esc".to_owned(), |target| target.tip());
    let button = icon_button("back-to-review", Icon::Back, false, tip).h(px(24.));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("back-to-review"));
    button.on_click(cx.listener(|view, _, _, cx| view.end_pick_preview(cx)))
  }

  pub(super) fn parked_clips(&self) -> Option<&ReturnPoint> {
    self
      .files
      .before_review()
      .or(self.preview.as_ref())
      .or_else(|| self.files.saved_review())
  }

  pub(super) fn review_tape(&self) -> &tape::SourceTape {
    self.parked_clips().map_or(&self.tape, |saved| &saved.tape)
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
    let saved = if let Some(mut saved) = self.take_file_return(cx) {
      self.visible = shots;
      saved.version = version;
      saved
    } else {
      self.take_review(shots, version, cx)
    };
    self.preview = Some(saved);
    self.prepare_monitor_view(crate::render::View::Program);
    self.tape.enabled = true;
  }

  pub(super) fn take_review_for_file(&mut self, cx: &mut Context<Self>) -> ReturnPoint {
    // A timeline already owns the parked clip view. Hand it directly to
    // Files without seeking or opening a decoder for the intervening clip.
    self.park_tab();
    let mut saved = if let Some(saved) = self.detach_review() {
      self.comparison.clear(cx);
      self.visible.clear();
      self.selected = None;
      self.tape = Default::default();
      self.music.pause();
      saved
    } else {
      self.take_review(Vec::new(), None, cx)
    };
    self.prepare_monitor_view(crate::render::View::Program);
    let music = mem::take(&mut self.music);
    if saved.music.is_none() {
      saved.music = Some(music);
    }
    saved
  }

  // The same paused clip workspace backs both a timeline and a source file.
  fn take_review(
    &mut self,
    shots: Vec<usize>,
    version: Option<u64>,
    cx: &mut Context<Self>,
  ) -> ReturnPoint {
    self.clear_skim(cx);
    let cursor = self.selected.map(|index| {
      let clip = &self.library.clips[index];
      let time = self
        .restore
        .as_ref()
        .filter(|(id, _)| *id == clip.segment_id)
        .map_or_else(
          || {
            self
              .active_play_around()
              .map_or_else(|| self.review_position(clip), |p| p.anchor_ms)
          },
          |(_, time)| *time,
        );
      (index, time)
    });
    self.tape.park();
    self.music.pause();
    let saved = ReturnPoint {
      version,
      monitor: self.resume_monitor_view(),
      refilter: false,
      music: version.map(|_| mem::take(&mut self.music)),
      visible: mem::replace(&mut self.visible, shots),
      cursor,
      marker: self.point_index,
      marks: self.marks,
      tape: mem::take(&mut self.tape),
      pool_scroll: mem::replace(&mut self.scroll, UniformListScrollHandle::new()),
      inspector_scroll: self.inspector_scroll.clone(),
    };
    // A fresh load also cancels a range loop on the same first clip.
    self.selected = None;
    saved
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
    if self.comparison_origin().is_some() {
      self.drafts.error = self.return_to_timeline(false, cx).err();
      cx.notify();
    } else if !self.intercept_preview_exit(cx) {
      self.return_to_review(cx);
    }
  }

  pub(super) fn return_to_review(&mut self, cx: &mut Context<Self>) {
    if let Some(saved) = self.detach_review() {
      self.restore_review(saved, cx);
    }
  }

  fn detach_review(&mut self) -> Option<ReturnPoint> {
    if !self.comparing_versions()
      && let Some(id) = self.tape.sequence_id.clone()
      && let Some(bookmark) = self.working_bookmark(&id)
    {
      if let Some(view) = self.tape.working_layer_view() {
        self.layer_bookmarks.insert(id.clone(), view);
      }
      self.sequence_bookmarks.insert(id, bookmark);
    }
    let saved = self.preview.take()?;
    if !self.comparing_versions()
      && let Some(version) = saved.version
    {
      self.drafts.follow_version(version);
    }
    self.versions = None;
    self.drafts.clear_copy();
    Some(saved)
  }

  pub(super) fn restore_review(&mut self, saved: ReturnPoint, cx: &mut Context<Self>) {
    self.prepare_monitor_view(saved.monitor);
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
    if !self.refresh_library_uses(cx) && saved.refilter {
      self.filter_near(cx, false, self.selected);
    }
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
