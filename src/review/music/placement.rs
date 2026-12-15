//! Keep an audio cue and its destination in their own clocks until the
//! final subtraction. Moving A2 never changes source trims or mix settings.
use super::*;
use serde::{Deserialize, Serialize};
use std::{num::NonZeroUsize, ops::Range, path::Path};

/// Project A2 onto the full source waveform. Keep the path and player private.
#[derive(Serialize)]
pub(in crate::review) struct SourceUse {
  pub start_ms: i64,
  pub source_range_ms: Option<Range<u64>>,
  pub level: u8,
  pub preview: bool,
}

impl Review {
  pub(in crate::review) fn music_source_use(&self, path: &Path) -> Option<SourceUse> {
    let track = self.music.track.as_ref()?;
    if self.preview.is_none() || !same_music_source(&track.path, path) || self.comparing_versions()
    {
      return None;
    }
    let placement = self.displayed_music()?;
    Some(SourceUse {
      start_ms: placement.start_ms,
      source_range_ms: placement
        .slice(0..self.tape_duration())
        .map(|part| part.source),
      level: track.mix.level,
      preview: self.tape.music_drag.is_some(),
    })
  }
}

impl Music {
  pub(in crate::review) fn at_tape_start(&self) -> i64 {
    self
      .track
      .as_ref()
      .map_or(0, |track| -(track.placement.clip.in_ms as i64))
  }

  pub(in crate::review) fn retains(&self, ms: u64) -> bool {
    self
      .track
      .as_ref()
      .is_some_and(|track| track.placement.retained().contains(&ms))
  }

  pub(in crate::review) fn reposition_asset(
    &mut self,
    path: &Path,
    start_ms: i64,
    duration: u64,
  ) -> Result<u8, String> {
    let track = self
      .track
      .as_mut()
      .filter(|track| same_music_source(&track.path, path))
      .ok_or("The selected file does not match the current A2 track.")?;
    track.placement.at_start(start_ms, duration)?;
    let level = track.mix.level;
    if start_ms != track.placement.start_ms {
      track.set_start(start_ms);
      self.pause();
    }
    self.error = None;
    Ok(level)
  }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
  source_ms: Option<u64>,
  hit: Option<NonZeroUsize>,
  tape_ms: Option<u64>,
  shot_id: Option<String>,
  #[serde(default)]
  pub(super) dry_run: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Target {
  Position,
  Playhead,
  Cut,
  Start,
  End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Plan {
  pub(super) source_ms: u64,
  pub(super) hit: Option<usize>,
  pub(super) tape_ms: u64,
  pub(super) target: Target,
  pub(super) start_ms: i64,
  pub(super) delta_ms: i128,
}

pub(in crate::review) fn aligned_start(source: u64, tape: u64) -> Result<i64, String> {
  i64::try_from(i128::from(tape) - i128::from(source))
    .ok()
    .filter(|&ms| ms != i64::MIN)
    .ok_or_else(|| "Music offset out of range.".into())
}

impl Placement {
  pub(super) fn at_start(self, start_ms: i64, duration: u64) -> Result<Self, String> {
    let placed = Self { start_ms, ..self };
    if start_ms == i64::MIN || placed.slice(0..duration).is_none() {
      return Err("The requested start leaves no music on the timeline.".into());
    }
    Ok(placed)
  }

  pub(super) fn place(
    self,
    duration: u64,
    source_ms: u64,
    hit: Option<usize>,
    tape_ms: u64,
    target: Target,
  ) -> Result<Plan, String> {
    // Either exclusive end is a valid sync point if the clips still overlap.
    let retained = self.retained();
    if !(retained.contains(&source_ms) || hit.is_none() && source_ms == retained.end) {
      return Err("Choose a position inside the retained music selection.".into());
    }
    if tape_ms > duration || duration == 0 {
      return Err("Choose a position on the timeline.".into());
    }
    let start_ms = aligned_start(source_ms, tape_ms)?;
    self.at_start(start_ms, duration)?;
    Ok(Plan {
      source_ms,
      hit,
      tape_ms,
      target,
      start_ms,
      delta_ms: i128::from(start_ms) - i128::from(self.start_ms),
    })
  }
}

impl Request {
  pub(super) fn uses_playhead(&self) -> bool {
    self.tape_ms.is_none() && self.shot_id.is_none()
  }

  pub(super) fn plan(&self, view: &control::EditView<'_>) -> Result<Plan, String> {
    let track = view
      .music
      .track
      .as_ref()
      .ok_or("No music track is loaded.")?;
    let source = match (self.source_ms, self.hit) {
      (Some(ms), None) => ms,
      (None, Some(n)) => *track
        .hits
        .times
        .get(n.get() - 1)
        .ok_or("Unknown music hit.")?,
      _ => return Err("Specify either source_ms or a one-based hit number.".into()),
    };
    let (dest, target) = match (self.tape_ms, self.shot_id.as_deref()) {
      (Some(ms), None) => (ms, Target::Position),
      (None, Some(shot)) => {
        let row = view.locate(None, Some(shot))?;
        (
          view.tape.timing().join_ms(row),
          if row == 0 { Target::Start } else { Target::Cut },
        )
      }
      (None, None) => (view.position, Target::Playhead),
      _ => return Err("Specify only one of tape_ms or shot_id.".into()),
    };
    track.placement.place(
      view.tape.duration(),
      source,
      self.hit.map(NonZeroUsize::get),
      dest,
      target,
    )
  }
}

impl Track {
  pub(super) fn set_start(&mut self, start_ms: i64) {
    self.set_placement(Placement {
      start_ms,
      ..self.placement
    });
  }

  pub(super) fn set_placement(&mut self, placement: Placement) {
    if self.placement != placement {
      self.placement = placement;
      self.hits.clear_undo();
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_cue_can_skip_the_intro_or_delay_the_music_without_accumulating_offsets() {
    let song = Placement {
      start_ms: -320,
      duration_ms: 2300,
      clip: Default::default(),
    };
    let place = |source, tape| song.place(1500, source, None, tape, Target::Position);
    let early = place(1800, 200).unwrap();
    assert_eq!(early.start_ms, -1600);
    assert_eq!(early.delta_ms, -1280);
    let late = place(120, 1400).unwrap();
    assert_eq!(late.start_ms, 1280);
    assert_eq!(late.delta_ms, 1600);
    assert_eq!(place(2300, 1500).unwrap().start_ms, -800);
    assert!(place(0, 1500).is_err());
    assert!(place(2300, 0).is_err());
    assert!(place(2301, 149).is_err());
    assert!(place(0, 1501).is_err());
    assert!(aligned_start(u64::MAX, 0).is_err());
    assert!(aligned_start(0, u64::MAX).is_err());
  }
}
