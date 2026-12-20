//! Absolute output frames use integer milliseconds on one sequence-wide grid.
use super::FPS;
use serde::{Deserialize, Serialize};
use std::ops::Range;

// Adding the recording offset can round a held frame back up to the
// exclusive end. The decoder and the source match must stay inside it.
pub(crate) fn recording_ms(start_ms: u64, end_ms: u64, local_ms: f64) -> f64 {
  (start_ms as f64 + local_ms).min((end_ms as f64).next_down())
}

pub(crate) fn frame_at(ms: u64) -> u64 {
  frame_at_rate(ms, FPS)
}

pub(crate) fn frame_at_rate(ms: u64, fps: u64) -> u64 {
  // Frame n starts at floor(n * 1000 / FPS), including 33 and 66 ms.
  (((u128::from(ms) + 1) * u128::from(fps) - 1) / 1000) as u64
}

// Display, composition and PNG extraction must choose the same held frame.
pub(crate) fn input_frame(ms: f64, fps: u64, count: usize) -> usize {
  (frame_at_rate(ms as u64, fps) as usize).min(count.saturating_sub(1))
}

pub(crate) fn frame_start(frame: u64) -> u64 {
  (u128::from(frame) * 1000 / u128::from(FPS)).min(u128::from(u64::MAX)) as u64
}

// Present an explicit seek exactly, then resume the output grid. Restarting
// a relative 30 fps clock at 66 ms would yield 99 instead of 100 ms.
fn preview_times(range: Range<u64>) -> impl DoubleEndedIterator<Item = u64> {
  let first = frame_at(range.start) + 1;
  let last = frame_at(range.end.saturating_sub(1));
  (!range.is_empty())
    .then_some(range.start)
    .into_iter()
    .chain((first..=last).map(frame_start))
}

/// Older files reset the clock at every in point. Keep this information
/// with the render since a revision alone does not determine its samples.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Sampling {
  #[default]
  Relative,
  Sequence,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub(crate) struct Output {
  #[serde(rename = "start_ms")]
  pub start: u64,
  #[serde(rename = "end_ms")]
  pub end: u64,
  #[serde(default, rename = "frame_grid")]
  pub sampling: Sampling,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OutputSample {
  pub index: u64,
  pub sequence_ms: u64,
  pub file_ms: u64,
}

impl Output {
  pub fn new(range: &Range<u64>) -> Self {
    // A cut at frame 2 is at 66 ms. Its successor is at 100 ms, while
    // adding a separately rounded 33 ms would re-encode frame 2.
    let sampling = if Self::aligned(range.start) {
      Sampling::Sequence
    } else {
      Sampling::Relative
    };
    Self {
      start: range.start,
      end: range.end,
      sampling,
    }
  }

  fn aligned(time: u64) -> bool {
    frame_start(frame_at(time)) == time
  }

  pub fn valid_grid(self) -> bool {
    self.sampling == Sampling::Relative || Self::aligned(self.start)
  }

  fn origin(self) -> u64 {
    match self.sampling {
      Sampling::Sequence => 0,
      Sampling::Relative => self.start,
    }
  }

  pub fn contains(self, time: u64) -> bool {
    (self.start..self.end).contains(&time)
  }

  pub fn grid(self) -> Grid {
    Grid { output: Some(self) }
  }

  pub fn frame_count(self) -> u64 {
    self.grid().preview(self.start..self.end).count()
  }

  pub fn frame_label(self) -> String {
    let n = self.frame_count();
    format!("{n} frame{}", if n == 1 { "" } else { "s" })
  }

  pub fn times(self) -> impl DoubleEndedIterator<Item = u64> {
    let origin = self.origin();
    preview_times(self.start - origin..self.end.saturating_sub(origin)).map(move |t| origin + t)
  }

  // The file's frame 0 always begins at zero, even if the timeline uses
  // another phase of the 33/33/34 ms pattern. Match by frame number.
  pub fn sample(self, time: u64) -> Option<OutputSample> {
    if !self.contains(time) {
      return None;
    }
    let origin = self.origin();
    let tick = frame_at(time - origin);
    let index = tick - frame_at(self.start - origin);
    Some(OutputSample {
      index,
      sequence_ms: origin + frame_start(tick),
      file_ms: frame_start(index),
    })
  }
}

// A render review uses the recorded sample grid inside the range and
// sequence time on either side. Both file edges are addressable.
#[derive(Clone, Copy, Default)]
pub(crate) struct Grid {
  output: Option<Output>,
}

impl Grid {
  pub(crate) fn preview(self, range: Range<u64>) -> Preview {
    Preview { range, grid: self }
  }

  pub(crate) fn frame(self, time: u64, duration: u64) -> Range<u64> {
    let at = time.min(duration.saturating_sub(1));
    let (first, origin, end) = match self.output {
      Some(o) if at < o.start => (0, 0, o.start.min(duration)),
      Some(o) if at < o.end => (o.start, o.origin(), o.end.min(duration)),
      Some(o) => (o.end, 0, duration),
      None => (0, 0, duration),
    };
    let index = frame_at(at - origin);
    first.max(origin + frame_start(index))..end.min(origin.saturating_add(frame_start(index + 1)))
  }

  pub(crate) fn offset(self, at: u64, frames: i16, duration: u64) -> u64 {
    let n = u64::from(frames.unsigned_abs());
    if self.output.is_none() {
      return match frames {
        0 => at,
        1.. => frame_start(frame_at(at) + n),
        _ => frame_start(frame_at(at.saturating_sub(1)).saturating_sub(n - 1)),
      }
      .min(duration);
    }
    let at = at.min(duration);
    match frames {
      0 => at,
      1.. => self
        .preview(at..duration)
        .times()
        .nth(n as usize)
        .unwrap_or(duration),
      _ => self.preview(0..at).reverse_block_start(n),
    }
  }
}

pub(crate) struct Preview {
  pub(super) range: Range<u64>,
  grid: Grid,
}

impl Preview {
  fn segments(&self) -> impl DoubleEndedIterator<Item = (u64, Range<u64>)> {
    let r = &self.range;
    let split = |t: u64| t.clamp(r.start, r.end);
    let (a, b, origin) = match self.grid.output {
      Some(o) => (split(o.start), split(o.end), o.origin().min(r.end)),
      None => (r.end, r.end, 0),
    };
    [
      (0, r.start..a),
      (origin, a - origin..b - origin),
      (0, b..r.end),
    ]
    .into_iter()
    .filter(|(_, r)| !r.is_empty())
  }

  pub(crate) fn times(&self) -> impl DoubleEndedIterator<Item = u64> {
    self
      .segments()
      .flat_map(|(origin, r)| preview_times(r).map(move |t| t + origin))
  }

  pub(crate) fn count(&self) -> u64 {
    self
      .segments()
      .map(|(_, r)| frame_at(r.end - 1) - frame_at(r.start) + 1)
      .sum()
  }

  pub(crate) fn last(&self) -> u64 {
    self.times().next_back().unwrap_or(self.range.start)
  }

  pub(super) fn sample(&self, time: u64) -> u64 {
    self
      .grid
      .output
      .and_then(|o| o.sample(time))
      .map_or(time, |s| s.sequence_ms)
  }

  // Pick seams on the same grid in both directions. The reverse decoder
  // only asks for a small block, even on a multi-hour timeline.
  pub(crate) fn reverse_block_start(&self, max_frames: u64) -> u64 {
    self
      .times()
      .rev()
      .nth(max_frames.saturating_sub(1) as usize)
      .unwrap_or(self.range.start)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn held_layer_frame_stays_before_its_recording_out_point() {
    let relative = 1000_f64.next_down();
    assert_eq!(recording_ms(70_000, 71_000, relative) as u64, 70_999);
    assert_eq!(recording_ms(70_000, 71_000, 111.5), 70_111.5);
  }

  #[test]
  fn image_sequence_clocks_agree_with_integer_frame_boundaries() {
    for fps in [12, 24, 25, 30, 48, 60, 120] {
      for n in 1..3601 {
        let start = n * 1000 / fps;
        assert_eq!(frame_at_rate(start, fps), n);
        assert_eq!(frame_at_rate(start - 1, fps), n - 1);
      }
    }
  }

  #[test]
  fn resuming_at_any_frame_stays_on_the_full_sequence_clock() {
    assert_eq!(
      preview_times(66..167).collect::<Vec<_>>(),
      [66, 100, 133, 166]
    );
    assert_eq!(preview_times(88..134).collect::<Vec<_>>(), [88, 100, 133]);
    assert_eq!(preview_times(88..89).collect::<Vec<_>>(), [88]);
    assert_eq!(preview_times(99..99).count(), 0);
    let grid: Vec<_> = crate::render::times(&(0..20_000)).collect();
    for i in 0..grid.len() {
      assert!(preview_times(grid[i]..20_000).eq(grid[i..].iter().copied()));
    }
  }

  #[test]
  fn an_aligned_range_uses_the_same_samples_as_its_span_of_the_full_movie() {
    let full: Vec<_> = crate::render::times(&(0..10_000)).collect();
    for start in 0..=120 {
      for count in [1, 2, 3, 4, 29, 97, 120, 121] {
        let end = start + count;
        let r = full[start]..full[end];
        let clock = Output::new(&r);
        assert_eq!(clock.sampling, Sampling::Sequence);
        assert_eq!(clock.frame_count(), count as u64);
        assert!(crate::render::times(&r).eq(full[start..end].iter().copied()));
        let grid = clock.grid();
        let review = grid.preview(r.clone());
        assert!(review.times().eq(clock.times()));
        assert_eq!(review.last(), full[end - 1]);
        for i in [start, end - 1] {
          for at in [full[i], full[i + 1] - 1] {
            assert_eq!(review.sample(at), full[i]);
            assert_eq!(clock.sample(at).unwrap().file_ms, full[i - start]);
            assert_eq!(grid.frame(at, 10_000), full[i]..full[i + 1]);
          }
        }
        assert_eq!(grid.offset(r.end, -1, 10_000), full[end - 1]);
        assert_eq!(grid.offset(r.start, 1, 10_000), full[start + 1]);
        assert!(clock.sample(r.end).is_none());
      }
    }
  }

  #[test]
  fn older_render_files_retain_their_relative_cadence_at_the_same_cut() {
    let r = 66..200;
    let current = Output::new(&r);
    let old = Output {
      sampling: Sampling::default(),
      ..current
    };
    assert_eq!(current.times().collect::<Vec<_>>(), [66, 100, 133, 166]);
    assert_eq!(old.times().collect::<Vec<_>>(), [66, 99, 132, 166, 199]);
    assert_eq!(old.grid().preview(r.clone()).sample(99), 99);
    assert_eq!(current.grid().preview(r).sample(99), 66);
    assert_eq!(old.frame_count(), 5);
    assert_eq!(old.sample(199).unwrap().file_ms, 133);
    assert_eq!(current.sample(199).unwrap().file_ms, 100);
  }

  #[test]
  fn partial_output_keeps_its_exclusive_end_accessible_from_either_direction() {
    let file = Output::new(&(66..156));
    let grid = file.grid();
    let expected = [23, 33, 66, 100, 133, 156, 166];
    assert!(grid.preview(23..200).times().eq(expected));
    assert_eq!(grid.frame(155, 1000), 133..156);
    assert_eq!(grid.frame(156, 1000), 156..166);
    assert_eq!(grid.offset(156, -1, 1000), 133);
    assert_eq!(grid.offset(133, 1, 1000), 156);
    assert_eq!(file.frame_count(), 3);
    for t in 0..201 {
      let review = grid.preview(t..201);
      assert_eq!(review.count(), review.times().count() as u64);
      assert_eq!(
        review.times().rev().nth(2).unwrap_or(t),
        review.reverse_block_start(3)
      );
    }
  }

  #[test]
  fn export_comparison_crosses_both_edges_and_seeks_on_the_encoded_grid() {
    let output = 250..880;
    let file = Output::new(&output);
    let grid = file.grid();
    let preview = |r| grid.preview(r);
    let encoded: Vec<_> = crate::render::times(&output).collect();
    assert!(preview(output.clone()).times().eq(encoded.iter().copied()));
    assert_eq!(
      preview(282..321).times().collect::<Vec<_>>(),
      [282, 283, 316]
    );
    assert_eq!(
      preview(230..288).times().collect::<Vec<_>>(),
      [230, 233, 250, 283]
    );
    assert_eq!(
      preview(862..901).times().collect::<Vec<_>>(),
      [862, 880, 900]
    );
    assert_eq!(preview(0..35).times().collect::<Vec<_>>(), [0, 33]);
    assert_eq!(preview(964..999).times().collect::<Vec<_>>(), [964, 966]);
    assert_eq!(preview(output.clone()).count(), 19);
    assert_eq!(preview(output.clone()).last(), 850);
    assert_eq!(grid.frame(248, 1000), 233..250);
    assert_eq!(grid.frame(250, 1000), 250..283);
    assert_eq!(grid.frame(879, 1000), 850..880);
    assert_eq!(grid.frame(880, 1000), 880..900);
    for t in 220..915 {
      let p = preview(t..932);
      assert_eq!(p.count(), p.times().count() as u64);
      assert_eq!(p.last(), p.times().next_back().unwrap());
      assert_eq!(grid.offset(t, 1, 1000), grid.frame(t, 1000).end);
      assert_eq!(grid.offset(t, -1, 1000), grid.frame(t - 1, 1000).start);
      let expect = encoded
        .iter()
        .copied()
        .rfind(|&p| p <= t)
        .filter(|_| t < output.end);
      assert_eq!(file.sample(t).map(|s| s.sequence_ms), expect);
      assert_eq!(preview(t..t + 1).sample(t), expect.unwrap_or(t));
    }
    for limit in [1, 2, 7, 15] {
      let mut end = 931;
      let mut samples = vec![];
      while end > 204 {
        let start = preview(204..end).reverse_block_start(limit);
        samples.extend(preview(start..end).times().rev());
        end = start;
      }
      assert!(preview(204..931).times().eq(samples.into_iter().rev()));
    }
  }

  #[test]
  fn reverse_blocks_yield_the_same_frames_without_repeating_seams() {
    for range in [
      0..1,
      123..133,
      0..501,
      166..18674,
      518..16_334,
      58_017..61_255,
    ] {
      for limit in [1, 4, FPS / 2] {
        let mut end = range.end;
        let mut reversed = vec![];
        while end > range.start {
          let start = Grid::default()
            .preview(range.start..end)
            .reverse_block_start(limit);
          assert!(start < end);
          let block: Vec<_> = preview_times(start..end).collect();
          assert!(block.len() <= limit as usize);
          reversed.extend(block.into_iter().rev());
          end = start;
        }
        assert!(preview_times(range.clone()).eq(reversed.into_iter().rev()));
      }
    }
  }
}
