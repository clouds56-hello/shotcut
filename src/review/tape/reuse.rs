//! Source-time overlap across placements. The index belongs to one tape map,
//! so changing trims, the recipe or the selected version invalidates it.
use super::{Clip, Context, Review, SourceTape, studio};
use std::{collections::HashMap, ops::Range, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::review) struct Occurrence {
  pub row: usize,
  pub group: usize,
  pub(super) second_lane: bool,
  pub source_ms: u64,
  pub source_end_ms: u64,
  pub tape_ms: u64,
  pub tape_end_ms: u64,
}

impl Occurrence {
  pub(in crate::review) fn color(self) -> u32 {
    const COLORS: [u32; 6] = [0xffac45, 0xe583ff, 0x66dbea, 0xf9809b, 0xb3de6e, 0x91a6ff];
    COLORS[self.group % COLORS.len()]
  }
}

#[derive(Default)]
pub(in crate::review) struct Reuses {
  pub items: Vec<Occurrence>,
  pub groups: usize,
  pub(super) stacked: bool,
  // End times can go backwards in a dissolve. Prefix maxima let both
  // the playhead and the viewport find the first possible hit by bisection.
  ends: Vec<u64>,
}

#[derive(PartialEq, Eq, Hash)]
enum Recording<'a> {
  Linked(&'a Path),
  Original(&'a str, &'a str),
}

impl SourceTape {
  pub(in crate::review) fn reuses(&self, clips: &[Clip]) -> &Reuses {
    self.map.reuse.get_or_init(|| {
      let mut recordings = HashMap::<_, Vec<_>>::new();
      for (row, key) in self.keys().enumerate() {
        let clip = &clips[self.placements.source(key)];
        if clip.image_sha256.is_some() {
          continue;
        }
        let file = match clip.linked_source.as_deref() {
          Some(path) => Recording::Linked(path),
          None => Recording::Original(&clip.source_collection, &clip.source_file),
        };
        recordings.entry(file).or_default().push(row);
      }
      let mut result = Reuses::default();
      let timing = self.timing();
      for rows in recordings.values().filter(|rows| rows.len() > 1) {
        let mut spans: Vec<_> = rows.iter().map(|&row| timing.used_source(row)).collect();
        let runs = repeated_ranges(&mut spans);
        for &row in rows {
          let source = timing.used_source(row);
          let first = runs.partition_point(|r| r.end <= source.start);
          for (group, run) in runs
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, r)| r.start < source.end)
          {
            let source_ms = source.start.max(run.start);
            let source_end_ms = source.end.min(run.end);
            let tape_ms = timing
              .position(row, source_ms)
              .unwrap()
              .min(timing.end_ms(row) - 1);
            let tape_end_ms = if source_end_ms == source.end {
              timing.end_ms(row)
            } else {
              timing
                .position(row, source_end_ms)
                .unwrap()
                .max(tape_ms + 1)
            };
            result.items.push(Occurrence {
              row,
              group: result.groups + group,
              second_lane: false,
              source_ms,
              source_end_ms,
              tape_ms,
              tape_end_ms,
            });
          }
        }
        result.groups += runs.len();
      }
      result.order();
      result
    })
  }
}

// For each new start, the furthest previous end covers all possible
// overlap. Merge intersecting results, keeping adjacent runs separate.
// Identical or nested placements produce one group, not every pair.
fn repeated_ranges(spans: &mut [Range<u64>]) -> Vec<Range<u64>> {
  spans.sort_unstable_by_key(|span| (span.start, span.end));
  let mut furthest = 0;
  let mut runs: Vec<Range<u64>> = Vec::new();
  for span in spans {
    let end = span.end.min(furthest);
    if span.start < end {
      if let Some(last) = runs.last_mut().filter(|last| last.end > span.start) {
        last.end = last.end.max(end);
      } else {
        runs.push(span.start..end);
      }
    }
    furthest = furthest.max(span.end);
  }
  runs
}

impl Reuses {
  fn order(&mut self) {
    self
      .items
      .sort_unstable_by_key(|item| (item.tape_ms, item.row, item.source_ms));
    // Number groups by first appearance, independent of file names and
    // hash iteration order. Numbers are scoped to this exact timeline.
    let mut numbers = vec![None; self.groups];
    let mut next = 0;
    let mut end = 0;
    let mut first_lane_end = 0;
    for item in &mut self.items {
      // A dissolve can contain two different repeated ranges at once.
      // Assign the lane before viewport clipping so zooming never swaps them.
      item.second_lane = item.tape_ms < first_lane_end;
      if item.second_lane {
        self.stacked = true;
      } else {
        first_lane_end = item.tape_end_ms;
      }
      item.group = *numbers[item.group].get_or_insert_with(|| {
        let number = next;
        next += 1;
        number
      });
      end = end.max(item.tape_end_ms);
      self.ends.push(end);
    }
  }

  pub(super) fn visible(&self, range: Range<u64>) -> impl Iterator<Item = (usize, &Occurrence)> {
    let first = self.ends.partition_point(|&end| end <= range.start);
    self
      .items
      .iter()
      .enumerate()
      .skip(first)
      .take_while(move |(_, item)| item.tape_ms < range.end)
      .filter(move |(_, item)| item.tape_end_ms > range.start)
  }

  pub(in crate::review) fn at(&self, time: u64, row: Option<usize>) -> Option<usize> {
    let row = row?;
    self
      .visible(time..time.saturating_add(1))
      .find(|(_, item)| item.row == row)
      .map(|(i, _)| i)
  }
}

impl Review {
  pub(in crate::review) fn reuses(&self) -> &Reuses {
    self.tape.reuses(&self.library.clips)
  }

  pub(in crate::review) fn current_reuse(&self) -> Option<usize> {
    self.reuses().at(self.tape_position(), self.current_row())
  }

  pub(in crate::review) fn seek_reuse(
    &mut self,
    index: usize,
    inspect: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    let item = *self
      .reuses()
      .items
      .get(index)
      .ok_or("Unknown occurrence of reused footage.")?;
    self.follow_shot_side(item.row, item.tape_ms);
    self.clear_skim(cx);
    if inspect {
      self.reveal_index(studio::IndexFilter::Reused, index, cx);
    }
    self.seek_tape(item.tape_ms, 0., cx);
    self.studio.index_focus.set(None);
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn source_runs_do_not_pair_touching_edits_or_inflate_nested_uses() {
    let mut spans = [
      100..200,
      200..300,
      150..250,
      260..285,
      262..275,
      270..290,
      300..330,
    ];
    assert_eq!(
      repeated_ranges(&mut spans),
      vec![150..200, 200..250, 260..290]
    );
    let mut repeated = vec![0..500; 10_000];
    let runs = repeated_ranges(&mut repeated);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0], 0..500);
  }
}
