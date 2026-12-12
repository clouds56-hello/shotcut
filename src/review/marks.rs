use super::*;
use std::ops::Range;

#[derive(Default)]
pub(super) struct Marks {
  pub(super) start: Option<u64>,
  pub(super) end: Option<u64>,
}

#[derive(Clone, Copy)]
pub(super) enum Mark {
  In,
  Out,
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

  pub(super) fn mark(&mut self, edge: Mark, window: &mut Window, cx: &mut Context<Self>) {
    if !self.snapshot.ready || self.scrub.is_some() {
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
    self.marks = Marks::default();
    self.status = None;
    if let Ok(player) = &mut self.player {
      player.cancel_preview();
    }
    self.refresh_player(cx);
    cx.notify();
  }

  pub(super) fn preview_range(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.snapshot.ready
      && self.scrub.is_none()
      && let Some(range) = self.selection()
      && let Ok(player) = &mut self.player
    {
      player.play_range(range);
      self.focus_player(window, cx);
      self.refresh_player(cx);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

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
