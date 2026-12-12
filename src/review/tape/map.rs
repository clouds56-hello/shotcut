use crate::library::Clip;
use std::{collections::HashMap, ops::Range};

pub(super) const CUT_HANDLE_MS: u64 = 1000;

#[derive(Default)]
pub(crate) struct TapeMap {
  entries: Vec<Entry>,
  rows: HashMap<usize, usize>,
  markers: Vec<Marker>,
}

#[derive(Clone, Copy, PartialOrd, Ord, PartialEq, Eq)]
struct Marker {
  row: usize,
  source_ms: u64,
  point: usize,
}

pub(crate) struct Entry {
  pub(crate) index: usize,
  pub(crate) start_ms: u64,
  pub(crate) end_ms: u64,
  pub(super) source: Range<u64>,
}

impl Entry {
  pub(super) fn visible_source(&self, viewport: Range<u64>) -> Option<Range<u64>> {
    let start = self.start_ms.max(viewport.start);
    let end = self.end_ms.min(viewport.end);
    (start < end).then(|| {
      let source_at = |time: u64| self.source.start + (time - self.start_ms);
      source_at(start)..source_at(end)
    })
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::review) struct Cut {
  pub(super) incoming: usize,
  pub(in crate::review) start_ms: u64,
  pub(super) join_ms: u64,
  pub(super) end_ms: u64,
}

impl TapeMap {
  pub(crate) fn new(clips: &[Clip], visible: &[usize]) -> Self {
    Self::trimmed(clips, visible, &HashMap::new())
  }

  pub(super) fn trimmed(
    clips: &[Clip],
    visible: &[usize],
    trims: &HashMap<usize, Range<u64>>,
  ) -> Self {
    Self::from_shots(
      clips,
      visible.iter().map(|&index| {
        let clip = &clips[index];
        let source = trims
          .get(&index)
          .cloned()
          .unwrap_or(clip.start_ms..clip.end_ms);
        (index, source)
      }),
    )
  }

  pub(super) fn from_shots(
    clips: &[Clip],
    shots: impl ExactSizeIterator<Item = (usize, Range<u64>)>,
  ) -> Self {
    let mut entries = Vec::with_capacity(shots.len());
    let mut markers = Vec::new();
    let mut start_ms = 0u64;
    for (row, (index, source)) in shots.enumerate() {
      let clip = &clips[index];
      let from = markers.len();
      markers.extend(
        clip
          .time_points
          .iter()
          .enumerate()
          .filter(|(_, item)| source.contains(&item.time_ms))
          .map(|(point, item)| Marker {
            row,
            source_ms: item.time_ms,
            point,
          }),
      );
      // Keep the original index for the inspector even if the file lists
      // markers out of order or has multiple notes on the same frame.
      markers[from..].sort_unstable();
      let end_ms = start_ms.saturating_add(source.end - source.start);
      entries.push(Entry {
        index,
        start_ms,
        end_ms,
        source,
      });
      start_ms = end_ms;
    }
    let rows = entries
      .iter()
      .enumerate()
      .map(|(row, entry)| (entry.index, row))
      .collect();
    Self {
      entries,
      markers,
      rows,
    }
  }

  pub(super) fn row(&self, index: usize) -> Option<usize> {
    self.rows.get(&index).copied()
  }

  pub(super) fn has_markers(&self) -> bool {
    !self.markers.is_empty()
  }

  pub(super) fn adjacent_marker(
    &self,
    row: usize,
    source_ms: u64,
    selected: Option<usize>,
    forward: bool,
  ) -> Option<(usize, usize)> {
    let anchor = Marker {
      row,
      source_ms,
      point: selected.unwrap_or(if forward { usize::MAX } else { 0 }),
    };
    let index = if forward {
      self.markers.partition_point(|marker| *marker <= anchor)
    } else {
      self
        .markers
        .partition_point(|marker| *marker < anchor)
        .checked_sub(1)?
    };
    self
      .markers
      .get(index)
      .map(|marker| (marker.row, marker.point))
  }

  pub(crate) fn duration_ms(&self) -> u64 {
    self.entries.last().map_or(0, |entry| entry.end_ms)
  }

  pub(crate) fn entries(&self) -> &[Entry] {
    &self.entries
  }

  // Only interior edges are cuts. A short shot never borrows time from a
  // third shot, and a tie between the two edges favors the next cut.
  pub(super) fn nearest_cut(&self, position: u64) -> Option<Cut> {
    if self.entries.len() < 2 {
      return None;
    }
    let mut incoming = self
      .entries
      .partition_point(|e| e.start_ms < position)
      .clamp(1, self.entries.len() - 1);
    if incoming > 1
      && position.abs_diff(self.entries[incoming - 1].start_ms)
        < position.abs_diff(self.entries[incoming].start_ms)
    {
      incoming -= 1;
    }
    self.cut_at(incoming)
  }

  pub(super) fn adjacent_cut(&self, position: u64, forward: bool) -> Option<Cut> {
    let incoming = if forward {
      self.entries.partition_point(|e| e.start_ms <= position)
    } else {
      self
        .entries
        .partition_point(|e| e.start_ms < position)
        .checked_sub(1)?
    };
    self.cut_at(incoming)
  }

  // Compare the lead-in to the same shot, even if the preceding shot or
  // the exact trim differs. An opening shot has no incoming cut.
  pub(super) fn matching_cut(&self, cut: Cut, other: &Self) -> Option<Cut> {
    let index = self.entry(cut.incoming)?.index;
    other.cut_at(other.row(index)?)
  }

  pub(super) fn cut_at(&self, incoming: usize) -> Option<Cut> {
    let left = self.entries.get(incoming.checked_sub(1)?)?;
    let right = self.entries.get(incoming)?;
    let join_ms = right.start_ms;
    Some(Cut {
      incoming,
      start_ms: left.start_ms.max(join_ms.saturating_sub(CUT_HANDLE_MS)),
      join_ms,
      end_ms: right.end_ms.min(join_ms.saturating_add(CUT_HANDLE_MS)),
    })
  }

  pub(super) fn visible_entries(&self, start_ms: u64, end_ms: u64) -> Range<usize> {
    if start_ms >= end_ms {
      return 0..0;
    }
    let first = self
      .entries
      .partition_point(|entry| entry.end_ms <= start_ms);
    let past_last = self
      .entries
      .partition_point(|entry| entry.start_ms < end_ms);
    first..past_last
  }

  pub(crate) fn entry(&self, row: usize) -> Option<&Entry> {
    self.entries.get(row)
  }

  // Each cut belongs to the incoming clip. The tape's right edge holds the last out point.
  pub(crate) fn at(&self, ms: u64) -> Option<(usize, u64)> {
    let last = self.entries.last()?;
    if ms >= last.end_ms {
      return Some((self.entries.len() - 1, last.source.end));
    }
    let row = self.entries.partition_point(|entry| entry.end_ms <= ms);
    let entry = &self.entries[row];
    Some((row, entry.source.start + (ms - entry.start_ms)))
  }

  pub(crate) fn position(&self, row: usize, source_ms: u64) -> Option<u64> {
    let entry = self.entry(row)?;
    self.outgoing_position(row, source_ms.min(entry.source.end))
  }

  // A proposed out point can extend past the saved edge. The rest of the
  // tape keeps its saved duration until the user saves the new cut.
  pub(super) fn outgoing_position(&self, row: usize, source_ms: u64) -> Option<u64> {
    let entry = self.entry(row)?;
    Some(
      entry
        .start_ms
        .saturating_add(source_ms.saturating_sub(entry.source.start)),
    )
  }

  // Reverse playback starts immediately before a cut. Starting at the incoming
  // clip's first instant would wrap a negative shuttle to that clip's end.
  pub(super) fn playback_at(&self, ms: u64, rate: f32) -> Option<(usize, u64)> {
    let (row, source) = self.at(ms)?;
    if rate < 0. && row > 0 && ms == self.entries[row].start_ms {
      return Some((row - 1, self.entries[row - 1].source.end));
    }
    Some((row, source))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn pair_cuts_by_incoming_identity_with_independent_trimmed_handles() {
    let clips = [clip(0, 3000), clip(5000, 5600), clip(8000, 9400)];
    let a = TapeMap::new(&clips, &[0, 1, 2]);
    let b = TapeMap::trimmed(&clips, &[0, 2], &HashMap::from([(2, 8300..8800)]));
    let cut = b.cut_at(1).unwrap();
    assert_eq!((cut.start_ms, cut.join_ms, cut.end_ms), (2000, 3000, 3500));
    let paired = b.matching_cut(cut, &a).unwrap();
    assert_eq!(
      (paired.start_ms, paired.join_ms, paired.end_ms),
      (3000, 3600, 4600)
    );
    assert_eq!(a.matching_cut(paired, &b), Some(cut));
    assert_eq!(a.matching_cut(a.cut_at(1).unwrap(), &b), None);
    let first = TapeMap::new(&clips, &[2, 0]);
    assert_eq!(b.matching_cut(cut, &first), None);
  }

  fn clip(start_ms: u64, end_ms: u64) -> Clip {
    Clip {
      metadata_path: Default::default(),
      schema_version: 1,
      source_collection: "sample".into(),
      segment_id: start_ms.to_string(),
      source_file: "source.mp4".into(),
      start_ms,
      end_ms,
      description: "Walk".into(),
      time_points: vec![],
      image_quality: crate::library::ImageQuality {
        score: 4,
        reason: "Clear".into(),
      },
      used_in: vec![],
      editorial_note: None,
      framing: None,
    }
  }

  #[test]
  fn edited_order_uses_retained_source_time_and_can_preview_a_longer_out_point() {
    let mut clips = [clip(120, 900), clip(300, 1800)];
    clips[1].time_points = [449, 450, 1250]
      .map(|time_ms| crate::library::TimePoint {
        time_ms,
        end_ms: None,
        description: String::new(),
      })
      .to_vec();
    let trims = HashMap::from([(1, 450..1250), (0, 270..820)]);
    let map = TapeMap::trimmed(&clips, &[1, 0], &trims);
    assert_eq!(map.duration_ms(), 1350);
    assert_eq!(map.row(1), Some(0));
    assert_eq!(map.adjacent_marker(0, 400, None, true), Some((0, 1)));
    assert_eq!(map.adjacent_marker(0, 451, None, true), None);
    assert_eq!(map.at(799), Some((0, 1249)));
    assert_eq!(map.at(800), Some((1, 270)));
    assert_eq!(map.playback_at(800, -1.), Some((0, 1250)));
    assert_eq!(map.position(0, 1500), Some(800));
    assert_eq!(map.outgoing_position(0, 1500), Some(1050));
    assert_eq!(
      map.entry(1).unwrap().visible_source(800..1350),
      Some(270..820)
    );
  }

  #[test]
  fn a_zoomed_tape_preserves_source_times_across_a_filtered_cut() {
    let clips = [clip(1000, 5000), clip(0, 2000), clip(7000, 10_000)];
    let map = TapeMap::new(&clips, &[0, 2]);
    let entries = map.entries();
    assert_eq!(entries[0].visible_source(3500..4500), Some(4500..5000));
    assert_eq!(entries[1].visible_source(3500..4500), Some(7000..7500));
    assert_eq!(entries[1].visible_source(2000..4000), None);
    assert_eq!(entries[1].visible_source(4500..5000), Some(7500..8000));
  }

  #[test]
  fn cut_playback_is_bounded_by_the_two_visible_neighbors() {
    let clips = [
      clip(500, 1000),
      clip(0, 600),
      clip(3520, 5720),
      clip(6000, 6180),
    ];
    assert!(TapeMap::new(&clips, &[]).nearest_cut(0).is_none());
    assert!(TapeMap::new(&clips, &[1]).nearest_cut(20).is_none());
    let map = TapeMap::new(&clips, &[0, 2, 3]);
    let first = Cut {
      incoming: 1,
      start_ms: 0,
      join_ms: 500,
      end_ms: 1500,
    };
    let second = Cut {
      incoming: 2,
      start_ms: 1700,
      join_ms: 2700,
      end_ms: 2880,
    };
    for time in [0, 500, 1599] {
      assert_eq!(map.nearest_cut(time), Some(first));
    }
    for time in [1600, 2700, 2880] {
      assert_eq!(map.nearest_cut(time), Some(second));
    }
    assert_eq!(map.at(second.start_ms), Some((1, 4720)));
    assert_eq!(map.at(second.join_ms), Some((2, 6000)));
  }

  #[test]
  fn cut_navigation_skips_the_current_join_and_never_wraps() {
    let clips = [clip(500, 1000), clip(8000, 8370), clip(1200, 5200)];
    let map = TapeMap::new(&clips, &[0, 1, 2]);
    let prev = |time| map.adjacent_cut(time, false).map(|cut| cut.join_ms);
    let next = |time| map.adjacent_cut(time, true).map(|cut| cut.join_ms);
    assert_eq!(prev(0), None);
    assert_eq!(next(0), Some(500));
    assert_eq!(prev(500), None);
    assert_eq!(next(500), Some(870));
    assert_eq!(prev(510), Some(500));
    assert_eq!(next(510), Some(870));
    assert_eq!(prev(870), Some(500));
    assert_eq!(next(870), None);
    assert_eq!(prev(map.duration_ms()), Some(870));
    assert_eq!(next(map.duration_ms()), None);
  }

  #[test]
  fn markers_follow_visible_rows_then_source_time_and_preserve_equal_time_notes() {
    let mut clips = [
      clip(100, 200),
      clip(300, 400),
      clip(500, 600),
      clip(600, 700),
    ];
    let marker = |time_ms| crate::library::TimePoint {
      time_ms,
      end_ms: None,
      description: String::new(),
    };
    clips[0].time_points = vec![marker(150), marker(100), marker(150)];
    clips[1].time_points = vec![marker(320)];
    clips[3].time_points = vec![marker(600)];
    let tape = TapeMap::new(&clips, &[0, 2, 3]);
    assert_eq!(tape.adjacent_marker(0, 100, None, false), None);
    assert_eq!(tape.adjacent_marker(0, 100, None, true), Some((0, 0)));
    assert_eq!(tape.adjacent_marker(0, 150, Some(0), true), Some((0, 2)));
    assert_eq!(tape.adjacent_marker(0, 150, Some(2), false), Some((0, 0)));
    assert_eq!(tape.adjacent_marker(0, 150, None, false), Some((0, 1)));
    assert_eq!(tape.adjacent_marker(0, 200, None, true), Some((2, 0)));
    assert_eq!(tape.adjacent_marker(1, 550, None, false), Some((0, 2)));
    assert_eq!(tape.adjacent_marker(2, 600, None, true), None);
  }

  #[test]
  fn empty_filter_has_no_seek_target() {
    let tape = TapeMap::new(&[clip(10, 20)], &[]);
    assert_eq!(tape.duration_ms(), 0);
    assert_eq!(tape.at(0), None);
    assert_eq!(tape.position(0, 10), None);
    assert_eq!(tape.visible_entries(0, 100), 0..0);
  }

  #[test]
  fn viewport_includes_partial_clips_and_excludes_adjacent_cuts() {
    let clips = [clip(10, 60), clip(130, 230), clip(300, 325)];
    let tape = TapeMap::new(&clips, &[0, 1, 2]);
    assert_eq!(tape.visible_entries(50, 150), 1..2);
    assert_eq!(tape.visible_entries(49, 151), 0..3);
    assert_eq!(tape.visible_entries(51, 52), 1..2);
    assert_eq!(tape.visible_entries(150, 200), 2..3);
    assert_eq!(tape.visible_entries(175, 200), 3..3);
    assert_eq!(tape.visible_entries(300, 400), 3..3);
    assert!(tape.visible_entries(75, 75).is_empty());
    assert!(tape.visible_entries(80, 70).is_empty());
  }

  #[test]
  fn filtered_order_preserves_source_offsets_and_exact_cuts() {
    let clips = [clip(300, 500), clip(500, 700), clip(900, 950)];
    let tape = TapeMap::new(&clips, &[2, 0]);
    assert_eq!(tape.duration_ms(), 250);
    assert_eq!(tape.entries()[0].index, 2);
    assert_eq!(tape.at(0), Some((0, 900)));
    assert_eq!(tape.at(49), Some((0, 949)));
    assert_eq!(tape.at(50), Some((1, 300)));
    assert_eq!(tape.playback_at(0, -1.), Some((0, 900)));
    assert_eq!(tape.playback_at(50, -2.), Some((0, 950)));
    assert_eq!(tape.playback_at(50, 1.), Some((1, 300)));
    assert_eq!(tape.playback_at(51, -1.), Some((1, 301)));
    assert_eq!(tape.at(250), Some((1, 500)));
    assert_eq!(tape.at(251), Some((1, 500)));
    assert_eq!(tape.position(1, 0), Some(50));
    assert_eq!(tape.position(1, 600), Some(250));
    for ms in 0..=tape.duration_ms() {
      let (row, source) = tape.at(ms).unwrap();
      assert_eq!(tape.position(row, source), Some(ms));
    }
  }

  #[test]
  fn oversized_totals_never_wrap_back_to_the_start() {
    let clips = [clip(0, u64::MAX - 2), clip(100, 200), clip(400, 500)];
    let tape = TapeMap::new(&clips, &[0, 1, 2]);
    assert_eq!(tape.duration_ms(), u64::MAX);
    assert_eq!(tape.at(u64::MAX - 1), Some((1, 101)));
    assert_eq!(tape.at(u64::MAX), Some((2, 500)));
    assert_eq!(tape.position(1, 150), Some(u64::MAX));
    assert_eq!(tape.visible_entries(0, u64::MAX), 0..2);
    assert_eq!(tape.visible_entries(u64::MAX - 2, u64::MAX), 1..2);
  }
}
