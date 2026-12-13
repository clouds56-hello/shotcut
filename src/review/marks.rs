use super::*;
use std::ops::Range;

#[derive(Clone, Copy, Default)]
pub(super) struct Marks {
  pub(super) start: Option<u64>,
  pub(super) end: Option<u64>,
}

#[derive(Clone, Copy)]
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
  fn set(&mut self, edge: Mark, frame: Range<u64>) {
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

  fn range(&self, bounds: Range<u64>) -> Option<Range<u64>> {
    if self.start.is_none() && self.end.is_none() {
      return None;
    }
    let start = self.start.unwrap_or(bounds.start).max(bounds.start);
    let end = self.end.unwrap_or(bounds.end).min(bounds.end);
    (start < end).then_some(start..end)
  }
}

impl Review {
  pub(super) fn selection(&self) -> Option<Range<u64>> {
    self
      .marks
      .range(self.snapshot.start_ms..self.snapshot.end_ms)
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
    self.tape.cancel();
    if self.monitor_position().is_some() {
      let s = &self.snapshot;
      let ms = s.source_ms.min(s.end_ms - 1);
      let end = studio::frame_edge(ms, false).min(s.end_ms);
      let start = studio::frame_edge(ms.saturating_add(1), true).max(s.start_ms);
      self.marks.set(edge, start..end);
      self.pause_monitor(cx);
      self.focus_player(window, cx);
      return;
    }
    let Ok(player) = &mut self.player else { return };
    player.cancel_preview();
    if let Some(frame) = player.frame_bounds() {
      self.marks.set(edge, frame);
      self.point_index = None;
      self.status = None;
      self.focus_player(window, cx);
      self.refresh_player(cx);
      cx.notify();
    }
  }

  pub(super) fn clear_marks(&mut self, cx: &mut Context<Self>) {
    self.tape.cancel();
    if self.snapshot.audition.is_some() {
      self.pause_monitor(cx)
    }
    self.marks = Marks::default();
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
