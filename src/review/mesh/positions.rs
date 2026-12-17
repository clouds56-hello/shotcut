//! A frame in a placed animation may appear many times or never land on
//! an output frame. Use the actual sequence grid and the renderer's clock.
use crate::{render::clock, scene::Playback};
use std::ops::Range;

pub(super) struct Positions {
  pub entry: usize,
  pub nearest: Vec<Option<u64>>,
}

impl Positions {
  pub fn new(span: Range<u64>, time: &Playback, frames: usize, rate: usize, at: u64) -> Self {
    let duration = frames as u64 * 1000 / rate as u64;
    let frame = |ms: u64| {
      let source = time.source_ms(ms - span.start, duration);
      (clock::frame_at_rate(source as u64, rate as u64) as usize).min(frames - 1)
    };
    let entry = frame(at);
    let mut nearest = vec![None::<u64>; frames];
    // Visit the closest output frames first. Long looping placements stop
    // as soon as all animation frames have been mapped. Extra holds after
    // the last time key have only one value and need one sample.
    let first = clock::frame_at(span.start);
    let end = clock::frame_at(span.end - 1) + 1;
    let middle = clock::frame_at(at);
    let hold = if let Some(last) = time.keys.last() {
      Some(last.time_ms)
    } else if !time.repeat {
      Some(((time.out_ms.unwrap_or(duration) - time.in_ms) as f64 / time.rate).ceil() as u64)
    } else {
      None
    };
    let mut remaining = frames;
    let mut record = |ms| {
      if span.contains(&ms) {
        let slot = &mut nearest[frame(ms)];
        if slot.is_none() {
          *slot = Some(ms);
          remaining -= 1;
        }
      }
      remaining == 0
    };
    let end = if let Some(hold) = hold {
      let bound = clock::frame_at(span.start.saturating_add(hold)) + 2;
      if middle >= bound {
        let left = clock::frame_start(middle);
        let right = clock::frame_start(middle + 1);
        record(if right < span.end && right - at < at - left {
          right
        } else {
          left
        });
      }
      end.min(bound)
    } else {
      end
    };
    let mut before = (first..end.min(middle + 1))
      .rev()
      .map(clock::frame_start)
      .peekable();
    let mut after = (middle + 1..end).map(clock::frame_start).peekable();
    loop {
      let next = match (before.peek(), after.peek()) {
        (Some(a), Some(b)) if b - at < at - a => after.next(),
        (Some(_), _) => before.next(),
        _ => after.next(),
      };
      if next.is_none_or(&mut record) {
        break;
      }
    }
    Self { entry, nearest }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::scene::TimeKey;

  #[test]
  fn locate_uses_visible_output_frames_respects_skips_and_prefers_the_nearest_occurrence() {
    let fast = Playback {
      rate: 2.,
      ..Default::default()
    };
    let p = Positions::new(100..200, &fast, 6, 30, 133);
    assert_eq!(p.entry, 2);
    assert_eq!(
      p.nearest,
      [Some(100), None, Some(133), Some(166), None, None]
    );
    let repeat = Playback {
      repeat: true,
      ..Default::default()
    };
    let p = Positions::new(100..500, &repeat, 3, 30, 364);
    assert_eq!(p.nearest, [Some(400), Some(333), Some(366)]);
    let p = Positions::new(101..132, &repeat, 3, 30, 105);
    assert_eq!(p.entry, 0);
    assert_eq!(p.nearest, [None, None, None]);
  }

  #[test]
  fn reverse_keys_and_held_ends_round_trip_through_the_same_clock() {
    let play = Playback {
      keys: vec![
        TimeKey {
          time_ms: 0,
          source_ms: 200,
        },
        TimeKey {
          time_ms: 200,
          source_ms: 0,
        },
      ],
      ..Default::default()
    };
    for at in [0, 161, 800, 3975] {
      let p = Positions::new(0..4000, &play, 6, 30, at);
      for (i, ms) in p.nearest.into_iter().enumerate() {
        let expected = (0..120)
          .map(clock::frame_start)
          .filter(|&ms| {
            (clock::frame_at_rate(play.source_ms(ms, 200) as u64, 30) as usize).min(5) == i
          })
          .min_by_key(|t| t.abs_diff(at));
        assert_eq!(ms, expected)
      }
    }
  }
}
