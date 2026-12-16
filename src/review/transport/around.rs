use super::*;
use crate::player::PlayAround;
use std::ops::Range;

pub(in crate::review) const DEFAULT_ROLL_MS: u64 = 2000;

impl PlayAround {
  pub(in crate::review) fn bounded(
    anchor_ms: u64,
    bounds: Range<u64>,
    before: u64,
    after: u64,
  ) -> Option<Self> {
    let start_ms = anchor_ms.saturating_sub(before).max(bounds.start);
    let end_ms = anchor_ms.saturating_add(after).min(bounds.end);
    (start_ms < end_ms && start_ms <= anchor_ms && anchor_ms <= end_ms).then_some(Self {
      anchor_ms,
      start_ms,
      end_ms,
    })
  }
}

impl Review {
  pub(in crate::review) fn active_play_around(&self) -> Option<PlayAround> {
    match self.snapshot.audition {
      Some(Audition::Around(range)) => Some(range),
      _ => None,
    }
  }

  fn can_play_around(&self) -> bool {
    self.snapshot.ready
      && !self.snapshot.seeking
      && self.snapshot.error.is_none()
      && !self.comparison.active()
      && !self.tape.dragging()
      && self.scrub.is_none()
      && self.dragged_mark().is_none()
      && !self.tape.handoff_pending()
      && !self.notes.composing()
  }

  pub(in crate::review) fn play_around(
    &mut self,
    before_ms: u64,
    after_ms: u64,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if !self.can_play_around() {
      return Err("Wait for a playable frame in single view.".into());
    }
    // Repeating the shortcut replays the same moment, even during playback.
    let (position, bounds) = if self.preview.is_some() {
      (self.tape_position(), 0..self.tape_duration())
    } else {
      (
        self.snapshot.source_ms,
        self.snapshot.start_ms..self.snapshot.end_ms,
      )
    };
    let anchor = self.active_play_around().map_or(position, |a| a.anchor_ms);
    let around = PlayAround::bounded(anchor, bounds, before_ms, after_ms)
      .ok_or("Choose a nonempty preview within the current media.")?;
    let mode = Audition::Around(around);
    let range = around.start_ms..around.end_ms;
    self.clear_skim(cx);
    self.tape.cancel();
    if self.preview.is_some() {
      // Render across edits in output time. One source timestamp can occupy
      // many output frames in a hold, so never invert it for the return.
      self.audition_monitor(range, mode, studio::MonitorTarget::Clip, cx);
    } else if self.monitor_position().is_some() {
      self.monitor_range(range, mode, cx);
    } else {
      self
        .player
        .as_mut()
        .map_err(|e| e.clone())?
        .play_range(range, mode);
      self.refresh_player(cx);
    }
    self.focus_player(window, cx);
    cx.notify();
    if self.active_play_around().is_none() {
      return Err(
        self
          .snapshot
          .error
          .clone()
          .unwrap_or_else(|| "Cannot preview this range.".into()),
      );
    }
    Ok(())
  }

  pub(in crate::review) fn preview_playhead(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let _ = self.play_around(DEFAULT_ROLL_MS, DEFAULT_ROLL_MS, window, cx);
  }

  pub(in crate::review) fn play_around_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let active = self.active_play_around().is_some();
    let tip = if self.has_playable_marks() {
      "Play two seconds on either side and return to the playhead    ⌥/"
    } else {
      "Play two seconds on either side and return to the playhead    /"
    };
    let button = icon_button("play-around", Icon::PlayAround, active, tip)
      .w(px(26.))
      .when_else(
        self.can_play_around(),
        |d| d.on_click(cx.listener(|v, _, window, cx| v.preview_playhead(window, cx))),
        |d| d.opacity(0.4).cursor_default(),
      );
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |d| {
      d.child(self.measure_monitor("play-around"))
    });
    button
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn around_trims_both_rolls_independently_and_preserves_the_anchor() {
    let span = |at, before, after| PlayAround::bounded(at, 1000..1800, before, after);
    assert_eq!(
      span(1500, u64::MAX, u64::MAX),
      Some(PlayAround {
        anchor_ms: 1500,
        start_ms: 1000,
        end_ms: 1800,
      })
    );
    assert_eq!(span(1000, 80, 50).unwrap().end_ms, 1050);
    assert_eq!(span(1800, 130, 80).unwrap().start_ms, 1670);
    assert!(span(999, 20, 100).is_none());
    assert!(span(1800, 0, 250).is_none());
    assert!(span(1200, 0, 0).is_none());
  }
}
