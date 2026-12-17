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

pub(crate) fn frame_start(frame: u64) -> u64 {
  (u128::from(frame) * 1000 / u128::from(FPS)).min(u128::from(u64::MAX)) as u64
}

// Present an explicit seek exactly, then resume the output grid. Restarting
// a relative 30 fps clock at 66 ms would yield 99 instead of 100 ms.
pub(super) fn preview_times(range: &Range<u64>) -> impl Iterator<Item = u64> {
  let first = frame_at(range.start) + 1;
  let last = frame_at(range.end.saturating_sub(1));
  (!range.is_empty())
    .then_some(range.start)
    .into_iter()
    .chain((first..=last).map(frame_start))
}

// Reverse playback decodes small groups forward. Only the lower limit of
// the entire range can be off-grid, never the seam between groups.
pub(crate) fn reverse_block_start(lower: u64, end: u64, max_frames: u64) -> u64 {
  let past = frame_at(end.saturating_sub(1)) + 1;
  frame_start(past.saturating_sub(max_frames.max(1))).max(lower)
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
      preview_times(&(66..167)).collect::<Vec<_>>(),
      [66, 100, 133, 166]
    );
    assert_eq!(
      preview_times(&(88..134)).collect::<Vec<_>>(),
      [88, 100, 133]
    );
    assert_eq!(preview_times(&(88..89)).collect::<Vec<_>>(), [88]);
    assert_eq!(preview_times(&(99..99)).count(), 0);
    let grid: Vec<_> = crate::render::times(&(0..20_000)).collect();
    for i in 0..grid.len() {
      assert!(preview_times(&(grid[i]..20_000)).eq(grid[i..].iter().copied()));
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
          let start = reverse_block_start(range.start, end, limit);
          assert!(start < end);
          let block: Vec<_> = preview_times(&(start..end)).collect();
          assert!(block.len() <= limit as usize);
          reversed.extend(block.into_iter().rev());
          end = start;
        }
        assert!(preview_times(&range).eq(reversed.into_iter().rev()));
      }
    }
  }
}
