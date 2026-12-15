mod adjust;
pub(super) use adjust::Drag;

use super::*;
use std::ops::Range;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub(super) struct Marks {
  pub(super) start: Option<u64>,
  pub(super) end: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mark {
  In,
  Out,
}

fn marker_range(point: &TimePoint, bounds: Range<u64>) -> Option<Range<u64>> {
  let start = point.time_ms.max(bounds.start);
  let end = point.end_ms?.min(bounds.end);
  (start < end).then_some(start..end)
}

impl Marks {
  pub(super) fn set(&mut self, edge: Mark, frame: Range<u64>) {
    match edge {
      Mark::In => {
        self.start = Some(frame.start);
        self.end = self.end.filter(|end| *end > frame.start);
      }
      Mark::Out => {
        self.end = Some(frame.end);
        self.start = self.start.filter(|start| *start < frame.end);
      }
    }
  }

  pub(super) fn range(&self, bounds: Range<u64>) -> Option<Range<u64>> {
    if self.start.is_none() && self.end.is_none() {
      return None;
    }
    let start = self.start.unwrap_or(bounds.start).max(bounds.start);
    let end = self.end.unwrap_or(bounds.end).min(bounds.end);
    (start < end).then_some(start..end)
  }
}

impl Review {
  pub(super) fn source_shortcut(
    &mut self,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> bool {
    let key = &event.keystroke;
    let m = &key.modifiers;
    if m.control {
      return false;
    }
    match (key.key.as_str(), m.shift, m.alt, m.platform) {
      ("i" | "o", jump, false, false) if !event.is_held => {
        let edge = if key.key == "i" { Mark::In } else { Mark::Out };
        if jump {
          let _ = self.jump_mark(edge, window, cx);
        } else {
          self.mark(edge, window, cx)
        }
      }
      ("c", false, false, true) if !event.is_held => self.copy_reference(cx),
      ("x", false, true, false) => self.clear_marks(cx),
      _ => return false,
    }
    true
  }

  pub(super) fn source_marks(&self) -> Marks {
    if self.files.active() {
      self.files.current_marks()
    } else {
      self.marks
    }
  }

  pub(super) fn set_source_marks(&mut self, marks: Marks, cx: &mut Context<Self>) {
    if self.files.active() {
      let changed = self
        .files
        .set_marks(marks, self.snapshot.start_ms..self.snapshot.end_ms);
      if changed && self.files.scope == files::Scope::Marked {
        self.filter_files(cx);
      }
    } else {
      self.marks = marks
    }
  }

  pub(super) fn selection(&self) -> Option<Range<u64>> {
    self
      .source_marks()
      .range(self.snapshot.start_ms..self.snapshot.end_ms)
  }

  pub(super) fn jump_mark(
    &mut self,
    edge: Mark,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if self.scrub.is_some() || !self.snapshot.ready || self.preview.is_some() {
      return Err("Choose a playable source.".into());
    }
    let t = self.mark_time(edge)?;
    self.seek_mark(t, window, cx)
  }

  fn mark_time(&self, edge: Mark) -> Result<u64, String> {
    let range = self.selection().ok_or("Set a source range first.")?;
    Ok(match edge {
      Mark::In => range.start,
      Mark::Out if self.monitor_position().is_some() => {
        studio::frame_edge(range.end, true).max(range.start)
      }
      Mark::Out => self
        .player
        .as_ref()
        .ok()
        .and_then(|p| p.last_frame_start(&range))
        .ok_or("Video track unavailable.")?,
    })
  }

  fn seek_mark(
    &mut self,
    t: u64,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if self.files.active() {
      self.seek_file(t, cx)?;
    } else {
      self.seek_row(self.current_row().ok_or("Choose a clip first.")?, t, 0., cx);
    }
    self.focus_player(window, cx);
    Ok(())
  }

  pub(super) fn playable_marker(&self, point: &TimePoint) -> Option<Range<u64>> {
    if !self.snapshot.ready {
      return None;
    }
    marker_range(point, self.snapshot.start_ms..self.snapshot.end_ms)
  }

  pub(super) fn use_marker_range(
    &mut self,
    index: usize,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.scrub.is_some() {
      return;
    }
    if let Some(point) = self.current().and_then(|clip| clip.time_points.get(index))
      && let Some(range) = self.playable_marker(point)
    {
      self.marks = Marks {
        start: Some(range.start),
        end: Some(range.end),
      };
      self.set_point(Some(index), window, cx);
    }
  }

  pub(super) fn mark(&mut self, edge: Mark, window: &mut Window, cx: &mut Context<Self>) {
    if !self.snapshot.ready || self.scrub.is_some() {
      return;
    }
    self.clear_skim(cx);
    self.tape.cancel();
    let mut marks = self.source_marks();
    if self.monitor_position().is_some() {
      marks.set(edge, self.monitor_sample(self.snapshot.source_ms));
      self.set_source_marks(marks, cx);
      self.pause_monitor(cx);
      self.focus_player(window, cx);
      return;
    }
    let Ok(player) = &mut self.player else { return };
    player.cancel_preview();
    if let Some(frame) = player.frame_bounds() {
      marks.set(edge, frame);
      self.set_source_marks(marks, cx);
      self.point_index = None;
      self.status = None;
      self.focus_player(window, cx);
      self.refresh_player(cx);
      cx.notify();
    }
  }

  pub(super) fn clear_marks(&mut self, cx: &mut Context<Self>) {
    self.replace_source_marks(Marks::default(), cx);
  }

  // Replace both edges in one step so a marked recording keeps its row.
  pub(super) fn replace_source_marks(&mut self, marks: Marks, cx: &mut Context<Self>) {
    self.clear_skim(cx);
    self.tape.cancel();
    if self.snapshot.audition.is_some() {
      self.pause_monitor(cx)
    }
    self.set_source_marks(marks, cx);
    self.status = None;
    if let Ok(player) = &mut self.player {
      player.cancel_preview();
    }
    self.refresh_player(cx);
    cx.notify();
  }

  pub(super) fn preview_range(
    &mut self,
    mode: Audition,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.preview.is_some() {
      let action = if mode == Audition::Loop {
        tape::TimelineMarks::Loop {}
      } else {
        tape::TimelineMarks::Play {}
      };
      if self.tape.marked_range().is_some() {
        self.timeline_mark_action(action, window, cx);
      }
      return;
    }
    self.clear_skim(cx);
    if self.monitor_position().is_some()
      && self.snapshot.ready
      && self.scrub.is_none()
      && let Some(range) = self.selection()
    {
      self.monitor_range(range, mode, cx);
      self.focus_player(window, cx);
      return;
    }
    if self.snapshot.ready
      && self.scrub.is_none()
      && let Some(range) = self.selection()
      && let Ok(player) = &mut self.player
    {
      self.tape.cancel();
      if mode == Audition::Loop && self.snapshot.audition == Some(Audition::Loop) {
        player.pause();
      } else {
        player.play_range(range, mode);
      }
      self.focus_player(window, cx);
      self.refresh_player(cx);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn marker_ranges_preserve_source_times_within_playable_bounds() {
    let mut point = TimePoint {
      time_ms: 1660,
      end_ms: Some(2320),
      description: String::new(),
    };
    assert_eq!(marker_range(&point, 1000..2600), Some(1660..2320));
    assert_eq!(marker_range(&point, 1700..2300), Some(1700..2300));
    assert_eq!(marker_range(&point, 1000..1660), None);
    point.end_ms = None;
    assert_eq!(marker_range(&point, 1000..2600), None);
  }

  #[test]
  fn a_single_mark_extends_to_the_opposite_clip_edge() {
    let mut marks = Marks::default();
    assert_eq!(marks.range(1200..4250), None);
    marks.set(Mark::Out, 2300..2334);
    assert_eq!(marks.range(1200..4250), Some(1200..2334));
    marks.set(Mark::In, 2300..2334);
    assert_eq!(marks.range(1200..4250), Some(2300..2334));
    marks.set(Mark::In, 2334..2367);
    assert_eq!(marks.range(1200..4250), Some(2334..4250));
    marks.set(Mark::Out, 1200..1234);
    assert_eq!(marks.range(1200..4250), Some(1200..1234));
  }
}
