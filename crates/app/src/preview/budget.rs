//! Plan in sequence time. A fixed count of pictures gives a 60 Hz
//! edit much less protection at a cut than a 24 Hz edit. Count both panes
//! against one budget and keep the bound even for very short frame steps.
use super::{Mode, Model, Size, Time, fit};

const LOOKAHEAD_MS: u64 = 400;
const FRAME_LIMIT: u64 = 32;
const SURFACE_BYTES: u64 = 48 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(super) struct Screen {
  pub edge: u32,
  pub observer: Size,
}

impl Screen {
  pub fn new(pair: bool) -> Self {
    if pair {
      Self {
        edge: 800,
        observer: Size {
          width: 768,
          height: 540,
        },
      }
    } else {
      Self {
        edge: 1280,
        observer: Size {
          width: 1280,
          height: 720,
        },
      }
    }
  }

  pub fn count(self, m: &Model, step: Time) -> u64 {
    // Canvas can change aspect with every shot. For a source or canvas
    // reserve the square upper bound instead of evaluating future pictures.
    let estimate = |project: &review_core::Project| {
      if m.source.is_none() {
        if m.mode == Mode::Scene {
          return bytes(self.observer);
        }
        if m.mode == Mode::Camera
          && let Some(id) = &m.sequence
          && let Ok(seq) = project.sequence(id)
        {
          return bytes(fit(seq.size, self.edge));
        }
      }
      bytes(Size {
        width: self.edge,
        height: self.edge,
      })
    };
    let pair_bytes = m.reference.as_ref().map_or(0, |r| estimate(&r.project));
    count(step, estimate(&m.project) + pair_bytes)
  }
}

fn bytes(size: Size) -> u64 {
  // Estimate separate full-size Y and interleaved half-resolution UV
  // planes, rounding row bytes and height for padded video storage.
  let stride = u64::from(size.width).next_multiple_of(128);
  let rows = u64::from(size.height).next_multiple_of(32);
  stride * rows * 3 / 2
}

fn count(step: Time, frame_bytes: u64) -> u64 {
  let ticks = u128::from(LOOKAHEAD_MS) * u128::from(step.scale());
  let frames = ticks.div_ceil(1000 * u128::from(step.ticks().max(1)));
  // The currently visible image is outside the lookahead window.
  (frames as u64)
    .min(FRAME_LIMIT)
    .min(SURFACE_BYTES / frame_bytes.max(1))
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn cover_cuts_at_different_rates_and_bound_retained_surfaces() {
    let hd = bytes(Screen::new(false).observer);
    let both = bytes(Screen::new(true).observer) * 2;
    for (ticks, scale, count_at_rate) in [
      (1, 24, 10),
      (1001, 30000, 12),
      (1, 60, 24),
      (1, 120, 32),
      (1, 1, 1),
    ] {
      let step = Time::new(ticks, scale).unwrap();
      assert_eq!(count(step, hd), count_at_rate);
      assert_eq!(count(step, both), count_at_rate);
    }
    for side in [720, 1280, 1920, 2160, 3840, 8192] {
      let cost = bytes(Size {
        width: side,
        height: side,
      }) * 2;
      assert!(count(Time::new(1, 60).unwrap(), cost) * cost <= SURFACE_BYTES);
    }
  }
}
