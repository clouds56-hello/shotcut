use crate::library::Clip;
use std::ops::Range;

#[derive(Default)]
pub(crate) struct TapeMap {
  entries: Vec<Entry>,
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
    let mut start_ms = 0u64;
    for &index in visible {
      let clip = &clips[index];
      let end_ms = start_ms.saturating_add(clip.end_ms - clip.start_ms);
      entries.push(Entry {
        index,
        start_ms,
        end_ms,
        source: clip.start_ms..clip.end_ms,
      });
      start_ms = end_ms;
    }
    Self { entries }
  }

  pub(crate) fn duration_ms(&self) -> u64 {
    self.entries.last().map_or(0, |entry| entry.end_ms)
  }

  pub(crate) fn entries(&self) -> &[Entry] {
    &self.entries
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
  fn empty_filter_has_no_seek_target() {
    let tape = TapeMap::new(&[clip(10, 20)], &[]);
    assert_eq!(tape.duration_ms(), 0);
    assert_eq!(tape.at(0), None);
    assert_eq!(tape.position(0, 10), None);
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
  }
}
