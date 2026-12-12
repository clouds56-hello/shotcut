use std::{collections::HashMap, ops::Range};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode {
  Source,
  Time,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Miss {
  Missing,
  Trimmed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Span {
  pub index: usize,
  pub source: Range<u64>,
  pub tape: Range<u64>,
}

pub(super) struct Timeline {
  spans: Vec<Span>,
  rows: HashMap<usize, usize>,
}

impl Timeline {
  // Each validated version contains at most one shot per library index.
  pub(super) fn new(shots: impl IntoIterator<Item = (usize, Range<u64>)>) -> Self {
    let shots = shots.into_iter();
    let count = shots.size_hint().0;
    let mut spans = Vec::with_capacity(count);
    let mut rows = HashMap::with_capacity(count);
    let mut start = 0;
    for (index, source) in shots {
      let end = start + (source.end - source.start);
      rows.insert(index, spans.len());
      spans.push(Span {
        index,
        source,
        tape: start..end,
      });
      start = end;
    }
    Self { spans, rows }
  }

  pub(super) fn duration(&self) -> u64 {
    self.spans.last().map_or(0, |span| span.tape.end)
  }

  pub(super) fn spans(&self) -> &[Span] {
    &self.spans
  }

  // At the end of a short intro the player can hold the outgoing frame
  // exactly on the next join. A click at that join selects the incoming
  // shot instead, so use the player's current identity to disambiguate.
  pub(super) fn held_position(&self, time: u64, selected: Option<usize>) -> u64 {
    if let Some(row) = selected.and_then(|index| self.rows.get(&index))
      && time == self.spans[*row].tape.end
      && time < self.duration()
    {
      return time.saturating_sub(1);
    }
    time
  }

  pub(super) fn locate(&self, time: u64) -> Option<(usize, u64)> {
    // A join belongs to the incoming shot. At EOF the viewer holds the
    // last frame, so match a timestamp inside the final retained interval.
    let time = if time == self.duration() {
      time.checked_sub(1)?
    } else {
      time
    };
    let row = self.spans.partition_point(|span| span.tape.end <= time);
    let span = self.spans.get(row)?;
    Some((row, span.source.start + (time - span.tape.start)))
  }

  pub(super) fn target(&self, time: u64, other: &Self, mode: Mode) -> Result<u64, Miss> {
    if mode == Mode::Time {
      return Ok(time.min(other.duration()));
    }
    let (row, source_ms) = self.locate(time).ok_or(Miss::Missing)?;
    let index = self.spans[row].index;
    let target = &other.spans[*other.rows.get(&index).ok_or(Miss::Missing)?];
    if !target.source.contains(&source_ms) {
      return Err(Miss::Trimmed);
    }
    Ok(target.tape.start + (source_ms - target.source.start))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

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
