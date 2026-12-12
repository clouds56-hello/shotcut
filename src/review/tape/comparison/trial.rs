use super::*;
use map::CUT_HANDLE_MS;

impl Pane {
  // A reference includes all the retained material, even though playback
  // only needs the short handles on either side of the proposed join.
  fn retained(&self, side: Side) -> Option<Range<u64>> {
    let asset = self.asset.as_ref()?;
    let sample = &self.still.as_ref()?.bounds;
    Some(match side {
      Side::Outgoing => asset.start_ms..sample.end,
      Side::Incoming => sample.start..asset.end_ms,
    })
  }
}

impl Side {
  fn handle(self, range: Range<u64>) -> Range<u64> {
    match self {
      Self::Outgoing => range.start.max(range.end.saturating_sub(CUT_HANDLE_MS))..range.end,
      Self::Incoming => range.start..range.end.min(range.start.saturating_add(CUT_HANDLE_MS)),
    }
  }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
  Preparing,
  Playing(Side),
}

pub(super) struct Trial {
  slots: [WarmClip; 2],
  pub(super) phase: Phase,
  pub(super) ranges: [Range<u64>; 2],
}

impl Trial {
  fn new(player: &Player, pair: &Pair, ranges: [Range<u64>; 2]) -> Result<Self, String> {
    let prepare = |index: usize| {
      let mut media = pair.panes[index]
        .asset
        .clone()
        .ok_or("Source unavailable.")?;
      media.start_ms = ranges[index].start;
      media.end_ms = ranges[index].end;
      player.warm(media, false)
    };
    Ok(Self {
      slots: [prepare(0)?, prepare(1)?],
      phase: Phase::Preparing,
      ranges,
    })
  }

  // The first swap parks the original paused viewer in slot zero. The tape,
  // the selection and the two stills never have to move during a trial.
  fn advance(&mut self, player: &mut Player, boundary: Option<f32>) -> Result<bool, String> {
    let side = match self.phase {
      Phase::Preparing => {
        let outgoing = self.slots[0].prepare()?;
        let incoming = self.slots[1].prepare()?;
        if !outgoing || !incoming {
          return Ok(false);
        }
        Side::Outgoing
      }
      Phase::Playing(_) if boundary.is_none() => return Ok(false),
      Phase::Playing(Side::Outgoing) => Side::Incoming,
      Phase::Playing(Side::Incoming) => return Ok(true),
    };
    if !player.swap(&mut self.slots[side as usize], 1.) {
      return Err("Could not start the cut preview.".into());
    }
    self.phase = Phase::Playing(side);
    Ok(false)
  }
}

impl Comparison {
  pub(in crate::review) fn playing(&self) -> bool {
    self.pair.as_ref().is_some_and(|pair| pair.trial.is_some())
  }
}

impl Pair {
  fn retained(&self) -> Option<[Range<u64>; 2]> {
    Some([
      self.panes[0].retained(Side::Outgoing)?,
      self.panes[1].retained(Side::Incoming)?,
    ])
  }
}

impl Review {
  pub(in crate::review::tape) fn can_play_comparison(&self) -> bool {
    self.snapshot.ready
      && !self.snapshot.seeking
      && self
        .comparison
        .pair
        .as_ref()
        .is_some_and(|pair| pair.trial.is_none() && pair.retained().is_some())
  }

  pub(in crate::review::tape) fn play_comparison(&mut self, cx: &mut Context<Self>) {
    if !self.can_play_comparison() {
      return;
    }
    let (Some(pair), Ok(player)) = (&mut self.comparison.pair, &mut self.player) else {
      return;
    };
    let Some([left, right]) = pair.retained() else {
      return;
    };
    let ranges = [Side::Outgoing.handle(left), Side::Incoming.handle(right)];
    pair.error = None;
    player.pause();
    match Trial::new(player, pair, ranges) {
      Ok(trial) => pair.trial = Some(trial),
      Err(error) => pair.error = Some(error),
    }
    cx.notify();
  }

  pub(in crate::review) fn advance_trial(&mut self, boundary: Option<f32>, cx: &mut Context<Self>) {
    let (Some(pair), Ok(player)) = (&mut self.comparison.pair, &mut self.player) else {
      return;
    };
    let Some(trial) = pair.trial.as_mut() else {
      return;
    };
    let phase = trial.phase;
    let result = match &self.snapshot.error {
      Some(error) => Err(error.clone()),
      None => trial.advance(player, boundary),
    };
    match result {
      Ok(false) if phase != trial.phase => {
        self.snapshot = player.snapshot();
        cx.notify();
      }
      Ok(false) => {}
      Ok(true) => self.stop_trial(cx),
      Err(error) => {
        pair.error = Some(error);
        self.stop_trial(cx);
      }
    }
  }

  pub(in crate::review) fn stop_trial(&mut self, cx: &mut Context<Self>) {
    let Some(trial) = self
      .comparison
      .pair
      .as_mut()
      .and_then(|pair| pair.trial.take())
    else {
      return;
    };
    if let Ok(player) = &mut self.player {
      let [mut original, _] = trial.slots;
      if trial.phase != Phase::Preparing {
        player.pause();
        player.swap(&mut original, 0.);
        self.snapshot = player.snapshot();
      }
    }
    cx.notify();
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn trial_handles_follow_the_selected_end_and_start_in_source_time() {
    assert_eq!(Side::Outgoing.handle(800..8442), 7442..8442);
    assert_eq!(Side::Incoming.handle(10311..15900), 10311..11311);
  }

  #[test]
  fn handles_stay_inside_short_clips_and_include_partial_edge_frames() {
    assert_eq!(Side::Outgoing.handle(0..8), 0..8);
    assert_eq!(Side::Incoming.handle(8030..8041), 8030..8041);
  }
}
