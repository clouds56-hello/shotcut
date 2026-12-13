use super::*;
use map::CUT_HANDLE_MS;

impl Side {
  pub(super) fn handle(self, range: Range<u64>) -> Range<u64> {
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
  pub(super) version: Version,
  pub(super) phase: Phase,
  pub(super) ranges: [Range<u64>; 2],
}

impl Trial {
  pub(super) fn elapsed(&self, source_ms: u64) -> u64 {
    elapsed(&self.ranges, self.phase, source_ms)
  }

  fn new(player: &Player, pair: &Pair, version: Version) -> Result<Self, String> {
    let [left, right] = pair.ranges(version).ok_or("Source unavailable.")?;
    let ranges = [Side::Outgoing.handle(left), Side::Incoming.handle(right)];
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
      version,
      phase: Phase::Preparing,
      ranges,
    })
  }

  // The first swap parks the original paused viewer in slot zero. The tape,
  // the selection and the two stills never have to move during a trial.
  fn advance(
    &mut self,
    player: &mut Player,
    boundary: Option<f32>,
    delay: Option<u64>,
  ) -> Result<bool, String> {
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
    if !player.swap(&mut self.slots[side as usize], 1., delay) {
      return Err("Could not start the cut preview.".into());
    }
    self.phase = Phase::Playing(side);
    Ok(false)
  }
}

fn elapsed(ranges: &[Range<u64>; 2], phase: Phase, source_ms: u64) -> u64 {
  let Phase::Playing(side) = phase else {
    return 0;
  };
  let range = &ranges[side as usize];
  let offset = source_ms.clamp(range.start, range.end) - range.start;
  match side {
    Side::Outgoing => offset,
    Side::Incoming => ranges[0].end - ranges[0].start + offset,
  }
}

// This inspection pass plays original source handles at 1x. Anchor the
// physical splice to the output join rather than advancing a retimed clock
// underneath native playback. Leave any pre-roll before tape zero silent.
fn music_at(join: u64, left: &Range<u64>, elapsed: u64) -> Option<u64> {
  let handle = left.end - left.start;
  if elapsed < handle {
    join.checked_sub(handle - elapsed)
  } else {
    Some(join.saturating_add(elapsed - handle))
  }
}

impl Comparison {
  pub(in crate::review::tape) fn music_position(
    &self,
    tape: &TapeMap,
    source_ms: u64,
  ) -> Option<u64> {
    let pair = self.pair.as_ref()?;
    let trial = pair.trial.as_ref()?;
    if trial.phase == Phase::Preparing {
      return None;
    }
    let left = &trial.ranges[0];
    let join = tape.proposed_join(pair.incoming, left.end)?;
    music_at(join, left, trial.elapsed(source_ms))
  }

  pub(in crate::review) fn playing(&self) -> bool {
    self.pair.as_ref().is_some_and(|pair| pair.trial.is_some())
  }
}

impl Review {
  pub(in crate::review) fn can_play_comparison(&self) -> bool {
    self.snapshot.ready
      && !self.snapshot.seeking
      && self
        .comparison
        .pair
        .as_ref()
        .is_some_and(|pair| pair.ranges(Version::Adjusted).is_some())
  }

  pub(in crate::review) fn play_comparison(&mut self, version: Version, cx: &mut Context<Self>) {
    if self.comparison.playing() {
      self.stop_trial(cx);
    }
    if !self.can_play_comparison() {
      return;
    }
    let (Some(pair), Ok(player)) = (&mut self.comparison.pair, &mut self.player) else {
      return;
    };
    pair.error = None;
    player.pause();
    match Trial::new(player, pair, version) {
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
    let delay = boundary
      .and_then(|_| {
        self
          .tape
          .map
          .proposed_join(pair.incoming, trial.ranges[0].end)
      })
      .and_then(|join| self.music.handoff_delay(join));
    let result = match &self.snapshot.error {
      Some(error) => Err(error.clone()),
      None => trial.advance(player, boundary, delay),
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
        player.swap(&mut original, 0., None);
        self.snapshot = player.snapshot();
      }
    }
    self.music.pause();
    cx.notify();
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn source_handles_keep_the_music_on_the_adjusted_output_join() {
    let left = 5000..6000;
    assert_eq!(music_at(250, &left, 500), None);
    assert_eq!(music_at(250, &left, 750), Some(0));
    assert_eq!(music_at(250, &left, 1000), Some(250));
    assert_eq!(music_at(250, &left, 1500), Some(750));
  }

  #[test]
  fn music_and_progress_stay_continuous_across_disjoint_source_intervals() {
    let ranges = [21_875..22_875, 4800..5800];
    let time = |side, source| 6875 + elapsed(&ranges, Phase::Playing(side), source);
    assert_eq!(time(Side::Outgoing, 21_875), 6875);
    assert_eq!(time(Side::Outgoing, 22_875), 7875);
    assert_eq!(time(Side::Incoming, 4800), 7875);
    assert_eq!(time(Side::Incoming, 5800), 8875);
    assert_eq!(
      elapsed(&[100..120, 600..1300], Phase::Playing(Side::Incoming), 601),
      21
    );
  }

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
