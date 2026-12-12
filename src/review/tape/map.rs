use crate::library::Clip;
use std::ops::Range;

#[derive(Default)]
pub(crate) struct TapeMap {
  entries: Vec<Entry>,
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
  source: Range<u64>,
}

impl TapeMap {
  pub(crate) fn new(clips: &[Clip], visible: &[usize]) -> Self {
    let mut entries = Vec::with_capacity(visible.len());
    let mut markers = Vec::new();
    let mut start_ms = 0u64;
    for (row, &index) in visible.iter().enumerate() {
      let clip = &clips[index];
      let from = markers.len();
      markers.extend(
        clip
          .time_points
          .iter()
          .enumerate()
          .map(|(point, item)| Marker {
            row,
            source_ms: item.time_ms,
            point,
          }),
      );
      // Keep the original index for the inspector even if the file lists
      // markers out of order or has multiple notes on the same frame.
      markers[from..].sort_unstable();
      let end_ms = start_ms.saturating_add(clip.end_ms - clip.start_ms);
      entries.push(Entry {
        index,
        start_ms,
        end_ms,
        source: clip.start_ms..clip.end_ms,
      });
      start_ms = end_ms;
    }
    Self { entries, markers }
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
    let offset = source_ms.clamp(entry.source.start, entry.source.end) - entry.source.start;
    Some(entry.start_ms.saturating_add(offset))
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
