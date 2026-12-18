//! Absolute output frames use integer milliseconds on one sequence-wide grid.
use super::FPS;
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

// The exported movie's first frame is sampled at the exact in point.
// A seek between two encoded frames keeps its requested presentation time,
// but both pictures must show the sample used to encode the earlier frame.
pub(crate) fn output_sample(output: &Range<u64>, time: u64) -> Option<u64> {
  output
    .contains(&time)
    .then(|| output.start + frame_start(frame_at(time - output.start)))
}

// A render review uses local frame starts inside the file and regular
// sequence time on either side. The two file edges are always addressable.
#[derive(Clone, Copy, Default)]
pub(crate) struct Grid {
  output: Option<(u64, u64)>,
}

impl Grid {
  pub(crate) fn for_output(range: &Range<u64>) -> Self {
    Self {
      output: Some((range.start, range.end)),
    }
  }

  pub(crate) fn preview(self, range: Range<u64>) -> Preview {
    Preview { range, grid: self }
  }

  pub(crate) fn frame(self, time: u64, duration: u64) -> Range<u64> {
    let at = time.min(duration.saturating_sub(1));
    let (first, origin, end) = match self.output {
      Some((a, _)) if at < a => (0, 0, a.min(duration)),
      Some((a, b)) if at < b => (a, a, b.min(duration)),
      Some((_, b)) => (b, 0, duration),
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
      Some((start, end)) => (split(start), split(end), start.min(r.end)),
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

  pub(super) fn times(&self) -> impl DoubleEndedIterator<Item = u64> {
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
      .and_then(|(a, b)| output_sample(&(a..b), time))
      .unwrap_or(time)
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
  fn export_comparison_crosses_both_edges_and_seeks_on_the_encoded_grid() {
    let output = 250..880;
    let grid = Grid::for_output(&output);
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
      assert_eq!(output_sample(&output, t), expect);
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
