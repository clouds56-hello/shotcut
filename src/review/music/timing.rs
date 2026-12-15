use crate::soundtrack::{AudioClip, Region};
use std::ops::Range;

/// Positive starts delay the music. Negative starts trim the head of the song.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Placement {
  pub start_ms: i64,
  pub duration_ms: u64,
  pub clip: AudioClip,
}

#[derive(Debug, PartialEq)]
pub(super) struct Slice {
  pub source: Range<u64>,
  pub tape: Range<u64>,
  pub left: f32,
  pub width: f32,
}

impl Placement {
  pub fn retained(self) -> Range<u64> {
    self.clip.in_ms..self.clip.out_ms.unwrap_or(self.duration_ms)
  }

  pub fn region(self, duration: u64) -> Option<Region> {
    let part = self.slice(0..duration)?;
    Some(Region::new(part.source, part.tape.start, self.clip))
  }

  pub fn retained_start(self) -> i64 {
    self.start_ms.saturating_add_unsigned(self.clip.in_ms)
  }

  pub fn move_to(&mut self, requested: i64, tape_duration: u64) {
    let source = self.retained();
    let last = i128::from(tape_duration.saturating_sub(1)) - i128::from(source.start);
    let earliest = 1 - i128::from(source.end);
    self.start_ms = i128::from(requested).clamp(earliest, last) as i64;
  }

  pub fn source_at(self, tape_ms: u64) -> Option<u64> {
    let ms = tape_ms.checked_add_signed(self.start_ms.checked_neg()?)?;
    self.retained().contains(&ms).then_some(ms)
  }

  pub fn slice(self, viewport: Range<u64>) -> Option<Slice> {
    // Subtract before converting to float to keep zoomed windows precise.
    let position = i128::from(self.start_ms);
    let source = self.retained();
    let start = (position + i128::from(source.start)).max(i128::from(viewport.start));
    let end = (position + i128::from(source.end)).min(i128::from(viewport.end));
    if start >= end {
      return None;
    }
    let span = (viewport.end - viewport.start) as f64;
    Some(Slice {
      source: (start - position) as u64..(end - position) as u64,
      tape: start as u64..end as u64,
      left: ((start - i128::from(viewport.start)) as f64 / span) as f32,
      width: ((end - start) as f64 / span) as f32,
    })
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
  Hold,
  Pause,
  Start(u64),
  Seek(u64),
}

// A prepared video swap can take a display refresh. Keep a single music
// player running across such handoffs instead of seeking at every cut.
const DRIFT_MS: u64 = 80;

/// AVPlayer publishes its requested rate before the clock actually moves.
/// Wait for motion at startup and after seeks instead of replaying the
/// opening attack each time a decoder spends a few frames priming.
#[derive(Default)]
pub(super) struct StartGate(Option<u64>);

impl StartGate {
  pub fn ready(&mut self, target: Option<u64>, running: bool) -> bool {
    match (running, target) {
      (false, Some(target)) => self.0.replace(target).is_some_and(|start| start != target),
      _ => {
        self.0 = None;
        true
      }
    }
  }
}

pub(super) fn action(
  target: Option<u64>,
  native_ms: u64,
  playing: bool,
  running: bool,
  duration_ms: u64,
) -> Action {
  let Some(target) = target else {
    return if playing { Action::Pause } else { Action::Hold };
  };
  if !playing {
    // AVAudioPlayer can reset to zero at EOF just before the next video poll.
    if running && duration_ms.saturating_sub(target) <= DRIFT_MS {
      return Action::Hold;
    }
    return Action::Start(target);
  }
  if native_ms.abs_diff(target) > DRIFT_MS {
    Action::Seek(target)
  } else {
    Action::Hold
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn delayed_and_trimmed_music_match_the_visible_part_of_the_tape() {
    let mut song = Placement {
      start_ms: 500,
      duration_ms: 3000,
      clip: Default::default(),
    };
    assert_eq!(song.source_at(499), None);
    assert_eq!(song.source_at(500), Some(0));
    assert_eq!(song.source_at(3499), Some(2999));
    assert_eq!(song.source_at(3500), None);
    assert_eq!(song.slice(0..500), None);
    assert_eq!(
      song.slice(0..2000),
      Some(Slice {
        source: 0..1500,
        tape: 500..2000,
        left: 0.25,
        width: 0.75
      })
    );
    assert_eq!(
      song.slice(3000..4000),
      Some(Slice {
        source: 2500..3000,
        tape: 3000..3500,
        left: 0.,
        width: 0.5
      })
    );
    song.move_to(-750, 4000);
    assert_eq!(song.source_at(0), Some(750));
    assert_eq!(
      song.slice(500..1500),
      Some(Slice {
        source: 1250..2250,
        tape: 500..1500,
        left: 0.,
        width: 1.
      })
    );
    assert_eq!(song.slice(2250..4000), None);
    assert_eq!(song.source_at(u64::MAX), None);
  }

  #[test]
  fn placement_clamps_to_at_least_one_playable_millisecond() {
    let mut song = Placement {
      start_ms: 0,
      duration_ms: 2000,
      clip: Default::default(),
    };
    song.move_to(i64::MIN, 4000);
    assert_eq!(song.source_at(0), Some(1999));
    song.move_to(i64::MAX, 4000);
    assert_eq!(song.source_at(3999), Some(0));
  }

  #[test]
  fn decoder_priming_does_not_replay_a_musical_attack() {
    let mut gate = StartGate::default();
    for _ in 0..9 {
      assert!(!gate.ready(Some(1000), false));
    }
    assert!(gate.ready(Some(1016), false));
    assert!(gate.ready(Some(1016), true));
    assert!(gate.ready(None, false));
    assert!(!gate.ready(Some(0), false));
  }

  #[test]
  fn a_delayed_track_can_start_on_the_first_overlapping_tick() {
    let mut gate = StartGate::default();
    let placement = Placement {
      start_ms: 500,
      duration_ms: 10,
      clip: Default::default(),
    };
    assert!(!gate.ready(Some(484), false));
    assert!(gate.ready(Some(500), false));
    assert_eq!(placement.source_at(500), Some(0));
  }

  #[test]
  fn ordinary_handoffs_continue_while_replays_restart_at_the_requested_time() {
    assert_eq!(
      action(Some(1240), 0, false, false, 8000),
      Action::Start(1240)
    );
    assert_eq!(action(Some(2400), 2434, true, true, 8000), Action::Hold);
    assert_eq!(
      action(Some(1700), 2450, true, true, 8000),
      Action::Seek(1700)
    );
    assert_eq!(action(None, 3100, true, true, 8000), Action::Pause);
    assert_eq!(action(Some(7980), 0, false, true, 8000), Action::Hold);
    assert_eq!(
      action(Some(7980), 0, false, false, 8000),
      Action::Start(7980)
    );
    assert_eq!(
      action(Some(3500), 0, false, false, 8000),
      Action::Start(3500)
    );
  }
}
