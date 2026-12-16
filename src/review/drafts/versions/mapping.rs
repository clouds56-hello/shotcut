use crate::{render::View, timing::Timeline as Timing};
use std::{collections::HashMap, ops::Range};

// During an overlap the clock alone does not identify the visible picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Frame {
  pub time: u64,
  pub view: View,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Mode {
  Source,
  Time,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Miss {
  Missing,
  Trimmed,
  Ambiguous,
}

impl Miss {
  pub(super) fn message(self) -> &'static str {
    match self {
      Self::Missing => "The other version does not contain this shot.",
      Self::Trimmed => "The other version trimmed this frame.",
      Self::Ambiguous => "Several shots contain this frame. Choose time matching.",
    }
  }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Span {
  pub key: usize,
  pub clip_index: usize,
  pub(super) shot_id: Option<String>,
  pub source: Range<u64>,
  pub tape: Range<u64>,
}

pub(super) struct Timeline {
  sequence_id: Option<String>,
  timing: Timing,
  spans: Vec<Span>,
  rows: HashMap<usize, usize>,
  by_clip: HashMap<usize, Vec<usize>>,
}

impl Timeline {
  #[cfg(test)]
  fn from_placements<'a>(
    sequence_id: Option<&str>,
    shots: impl IntoIterator<Item = (usize, usize, Option<&'a str>, Range<u64>)>,
  ) -> Self {
    let shots = shots.into_iter().collect::<Vec<_>>();
    let timing = Timing::identity(shots.iter().map(|(_, _, _, source)| source.clone()));
    Self::timed(sequence_id, shots, timing)
  }

  // Playback keys identify placements within one version. The same key can
  // belong to an entirely different source after switching versions.
  pub(super) fn timed<'a>(
    sequence_id: Option<&str>,
    shots: impl IntoIterator<Item = (usize, usize, Option<&'a str>, Range<u64>)>,
    timing: Timing,
  ) -> Self {
    let shots = shots.into_iter();
    let count = shots.size_hint().0;
    let mut spans = Vec::with_capacity(count);
    let mut rows = HashMap::with_capacity(count);
    let mut by_clip: HashMap<_, Vec<_>> = HashMap::new();
    for (row, (key, clip_index, shot_id, source)) in shots.enumerate() {
      rows.insert(key, row);
      by_clip.entry(clip_index).or_default().push(row);
      spans.push(Span {
        key,
        clip_index,
        shot_id: shot_id.map(str::to_owned),
        source,
        tape: timing.dominant_range(row),
      });
    }
    Self {
      sequence_id: sequence_id.map(str::to_owned),
      timing,
      spans,
      rows,
      by_clip,
    }
  }

  pub(super) fn duration(&self) -> u64 {
    self.timing.duration_ms()
  }

  pub(super) fn spans(&self) -> &[Span] {
    &self.spans
  }

  // The player may hold the outgoing image on a hard cut. A dissolve's
  // midpoint is still inside both shots, even with the outgoing input locked.
  pub(super) fn held_position(&self, time: u64, selected: Option<usize>) -> u64 {
    if let Some(row) = selected.and_then(|index| self.rows.get(&index))
      && time == self.timing.end_ms(*row)
      && time < self.duration()
    {
      return time.saturating_sub(1);
    }
    time
  }

  pub(super) fn visible_source(&self, frame: Frame) -> Option<(usize, u64)> {
    let time = frame.time;
    // A join belongs to the incoming shot. At EOF the viewer holds the
    // last frame, so match a timestamp inside the final retained interval.
    let time = if time == self.duration() {
      time.checked_sub(1)?
    } else {
      time
    };
    if time >= self.duration() {
      return None;
    }
    let row = frame.view.point(self.timing.sample(time as f64)).row;
    Some((row, self.timing.source_ms(row, time)))
  }

  // Cuts follow the incoming shot even when its trim changed. Source matching
  // additionally requires the frame to survive. For edits with no shared ID,
  // accept a fallback only when it identifies one placement unambiguously.
  fn matching_row(&self, row: usize, other: &Self, frame: Option<u64>) -> Result<usize, Miss> {
    let from = self.spans.get(row).ok_or(Miss::Missing)?;
    let rows = other.by_clip.get(&from.clip_index).ok_or(Miss::Missing)?;
    let retained = |i: usize| frame.is_none_or(|ms| other.timing.used_source(i).contains(&ms));
    if self.sequence_id == other.sequence_id
      && from.shot_id.is_some()
      && let Some(&i) = rows
        .iter()
        .find(|&&i| other.spans[i].shot_id == from.shot_id)
    {
      return retained(i).then_some(i).ok_or(Miss::Trimmed);
    }
    if frame.is_none() && self.by_clip[&from.clip_index].len() > 1 {
      return Err(Miss::Ambiguous);
    }
    let mut candidates = rows.iter().copied().filter(|&i| retained(i));
    let candidate = candidates.next().ok_or(Miss::Trimmed)?;
    if candidates.next().is_some() {
      return Err(Miss::Ambiguous);
    }
    Ok(candidate)
  }

  pub(super) fn paired_incoming(&self, incoming: usize, other: &Self) -> Option<usize> {
    self.matching_row(incoming, other, None).ok()
  }

  pub(super) fn match_frame(&self, frame: Frame, other: &Self, mode: Mode) -> Result<Frame, Miss> {
    if mode == Mode::Time {
      return Ok(Frame {
        time: frame.time.min(other.duration()),
        ..frame
      });
    }
    let (row, source_ms) = self.visible_source(frame).ok_or(Miss::Missing)?;
    let target = self.matching_row(row, other, Some(source_ms))?;
    let time = other
      .timing
      .position(target, source_ms)
      .ok_or(Miss::Missing)?;
    // Program always composites the edit. Source and Framing must display
    // the actual matching placement, even before it becomes dominant.
    let view = if frame.view == View::Program {
      View::Program
    } else {
      frame.view.for_row(other.timing.sample(time as f64), target)
    };
    Ok(Frame { time, view })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  impl Timeline {
    fn locate(&self, time: u64) -> Option<(usize, u64)> {
      self.visible_source(Frame {
        time,
        view: View::Program,
      })
    }

    fn target(&self, time: u64, other: &Self, mode: Mode) -> Result<u64, Miss> {
      self
        .match_frame(
          Frame {
            time,
            view: View::Program,
          },
          other,
          mode,
        )
        .map(|frame| frame.time)
    }

    fn new(shots: impl IntoIterator<Item = (usize, Range<u64>)>) -> Self {
      Self::from_placements(
        None,
        shots.into_iter().map(|(i, range)| (i, i, None, range)),
      )
    }
  }

  #[test]
  fn source_matching_uses_both_versions_clocks_and_the_dominant_shot() {
    use crate::timing::{Speed, Transition, TransitionKind};
    let timing = Timing::new([
      (
        100..1100,
        Speed {
          rate: 2.,
          ..Speed::default()
        },
        Transition {
          kind: TransitionKind::Dissolve,
          duration_ms: 200,
          ..Default::default()
        },
      ),
      (
        2000..2500,
        Speed {
          rate: 0.5,
          ..Speed::default()
        },
        Transition::default(),
      ),
    ])
    .unwrap();
    let edited = Timeline::timed(
      None,
      [(1, 1, None, 100..1100), (2, 2, None, 2000..2500)],
      timing,
    );
    let original = Timeline::new([(1, 100..1100), (2, 2000..2500)]);
    assert_eq!(edited.duration(), 1300);
    assert_eq!(edited.spans()[0].tape, 0..400);
    assert_eq!(edited.spans()[1].tape, 400..1300);
    assert_eq!(edited.target(399, &original, Mode::Source), Ok(798));
    assert_eq!(edited.target(400, &original, Mode::Source), Ok(1050));
    assert_eq!(original.target(1050, &edited, Mode::Source), Ok(400));
    assert_eq!(original.target(1050, &edited, Mode::Time), Ok(1050));
    assert_eq!(edited.held_position(400, Some(1)), 400);

    let incoming = Frame {
      time: 360,
      view: View::FramingIncoming,
    };
    let early = Frame {
      time: 1030,
      view: View::FramingFollow,
    };
    assert_eq!(edited.visible_source(incoming), Some((1, 2030)));
    assert_eq!(
      original.match_frame(early, &edited, Mode::Source),
      Ok(incoming)
    );
    let outgoing = Frame {
      time: 450,
      view: View::Source,
    };
    let late = Frame {
      time: 900,
      view: View::SourceFollow,
    };
    assert_eq!(edited.visible_source(outgoing), Some((0, 1000)));
    assert_eq!(
      original.match_frame(late, &edited, Mode::Source),
      Ok(outgoing)
    );
    assert_eq!(
      edited
        .match_frame(outgoing, &original, Mode::Source)
        .unwrap()
        .time,
      900
    );
    assert_eq!(
      edited.match_frame(outgoing, &original, Mode::Time),
      Ok(outgoing)
    );
  }

  #[test]
  fn repeated_shots_follow_their_ids_and_hold_the_correct_outgoing_frame() {
    let a = Timeline::from_placements(
      Some("main"),
      [
        (7, 7, Some("first"), 100..500),
        (20, 7, Some("second"), 200..400),
      ],
    );
    let b = Timeline::from_placements(
      Some("main"),
      [
        (7, 7, Some("second"), 200..300),
        (20, 9, Some("insert"), 100..130),
        (21, 7, Some("first"), 100..500),
      ],
    );
    assert_eq!(a.held_position(400, Some(7)), 399);
    assert_eq!(a.held_position(400, Some(20)), 400);
    assert_eq!(a.target(100, &b, Mode::Source), Ok(230));
    assert_eq!(a.target(400, &b, Mode::Source), Ok(0));
    assert_eq!(a.target(500, &b, Mode::Source), Err(Miss::Trimmed));
    assert_eq!(a.paired_incoming(1, &b), Some(0));
    assert_eq!(b.paired_incoming(2, &a), Some(0));
    assert_eq!(b.paired_incoming(1, &a), None);
    assert_eq!(b.target(110, &a, Mode::Source), Err(Miss::Missing));
  }

  #[test]
  fn different_sequences_may_reuse_a_shot_id_for_unrelated_placements() {
    let a = Timeline::from_placements(Some("short"), [(2, 2, Some("open"), 0..300)]);
    let b = Timeline::from_placements(
      Some("long"),
      [(2, 2, Some("open"), 400..500), (9, 2, Some("end"), 0..300)],
    );
    assert_eq!(a.target(50, &b, Mode::Source), Ok(150));
    assert_eq!(a.paired_incoming(0, &b), None);
  }

  #[test]
  fn a_source_frame_can_disambiguate_independent_placements_but_a_cut_cannot() {
    let a = Timeline::new([(2, 0..500)]);
    let b = Timeline::from_placements(
      None,
      [
        (2, 2, Some("end"), 300..500),
        (9, 2, Some("start"), 50..350),
      ],
    );
    assert_eq!(a.target(25, &b, Mode::Source), Err(Miss::Trimmed));
    assert_eq!(a.target(50, &b, Mode::Source), Ok(200));
    assert_eq!(a.target(300, &b, Mode::Source), Err(Miss::Ambiguous));
    assert_eq!(a.target(350, &b, Mode::Source), Ok(50));
    assert_eq!(a.paired_incoming(0, &b), None);
    assert_eq!(b.paired_incoming(1, &a), None);
  }

  #[test]
  fn short_intro_holds_the_current_shot_at_its_exclusive_end() {
    let a = Timeline::new([(3, 10..900), (5, 400..1000)]);
    let b = Timeline::new([(3, 10..900), (5, 400..1000), (9, 0..700)]);
    let boundary = 1490;
    let held = b.held_position(boundary, Some(5));
    assert_eq!(b.target(held, &a, Mode::Source), Ok(1489));
    assert_eq!(b.held_position(boundary, Some(9)), boundary);
    assert_eq!(b.held_position(boundary, None), boundary);
    assert_eq!(b.target(boundary, &a, Mode::Source), Err(Miss::Missing));
    assert_eq!(b.target(boundary, &a, Mode::Time), Ok(boundary));
  }

  #[test]
  fn source_follows_reordered_shots_at_exact_joins_and_inside_trims() {
    let a = Timeline::new([(9, 100..400), (3, 800..1000)]);
    let b = Timeline::new([(3, 800..950), (9, 120..300)]);
    assert_eq!(a.spans()[1].tape, 300..500);
    assert_eq!(a.locate(299), Some((0, 399)));
    assert_eq!(a.locate(300), Some((1, 800)));
    assert_eq!(a.target(300, &b, Mode::Source), Ok(0));
    assert_eq!(a.target(19, &b, Mode::Source), Err(Miss::Trimmed));
    assert_eq!(a.target(20, &b, Mode::Source), Ok(150));
    assert_eq!(a.target(199, &b, Mode::Source), Ok(329));
    assert_eq!(a.target(200, &b, Mode::Source), Err(Miss::Trimmed));
    assert_eq!(b.target(150, &a, Mode::Source), Ok(20));
  }

  #[test]
  fn overlapping_shots_from_the_same_file_cannot_replace_missing_or_trimmed_shots() {
    let a = Timeline::new([(5, 100..200), (6, 100..200)]);
    let b = Timeline::new([(6, 100..200)]);
    assert_eq!(a.target(50, &b, Mode::Source), Err(Miss::Missing));
    assert_eq!(a.target(150, &b, Mode::Source), Ok(50));
    let trimmed = Timeline::new([(5, 100..140), (6, 100..200)]);
    assert_eq!(a.target(50, &trimmed, Mode::Source), Err(Miss::Trimmed));
  }

  #[test]
  fn time_can_pause_at_eof_while_source_uses_the_last_retained_millisecond() {
    let a = Timeline::new([(1, 500..800), (4, 42..43)]);
    let b = Timeline::new([(4, 42..43), (1, 600..800)]);
    assert_eq!(a.duration(), 301);
    assert_eq!(a.locate(301), Some((1, 42)));
    assert_eq!(a.target(301, &b, Mode::Source), Ok(0));
    assert_eq!(a.target(50, &b, Mode::Time), Ok(50));
    assert_eq!(a.target(301, &b, Mode::Time), Ok(201));
    assert_eq!(b.target(201, &a, Mode::Time), Ok(201));
    assert_eq!(b.target(201, &a, Mode::Source), Ok(299));
  }

  #[test]
  fn no_source_match_outside_the_tape_or_in_an_empty_version() {
    let empty = Timeline::new([]);
    let shot = Timeline::new([(7, 1..3)]);
    assert_eq!(empty.locate(0), None);
    assert_eq!(shot.locate(3), None);
    assert_eq!(empty.target(0, &shot, Mode::Source), Err(Miss::Missing));
    assert_eq!(shot.target(0, &empty, Mode::Source), Err(Miss::Missing));
    assert_eq!(shot.target(2, &empty, Mode::Time), Ok(0));
  }
}
