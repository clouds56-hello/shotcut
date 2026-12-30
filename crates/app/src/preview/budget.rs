//! Plan in sequence time. A fixed count of pictures gives a 60 Hz
//! edit much less protection at a cut than a 24 Hz edit. Count both panes
//! against one budget and keep the bound even for very short frame steps.
use super::{Mode, Model, Size, Time, fit};

const LOOKAHEAD_MS: u64 = 400;
const FRAME_LIMIT: u64 = 32;
const SURFACE_BYTES: u64 = 48 * 1024 * 1024;

/// A local monitor setting. Camera and canvas preserve the authored
/// frame shape. An observer has a separate gate outside the taking camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
  Compact,
  #[default]
  Standard,
  FullHd,
  Uhd,
}

impl Quality {
  pub const ALL: [Self; 4] = [Self::Compact, Self::Standard, Self::FullHd, Self::Uhd];
  pub fn label(self) -> &'static str {
    match self {
      Self::Compact => "Compact",
      Self::Standard => "Standard",
      Self::FullHd => "Full HD",
      Self::Uhd => "UHD",
    }
  }
  pub fn limit(self, pair: bool) -> u32 {
    match self {
      Self::Compact => 640,
      Self::Standard if pair => 800,
      Self::Standard => 1280,
      Self::FullHd => 1920,
      Self::Uhd => 3840,
    }
  }
}

#[derive(Clone, Copy)]
pub(super) struct Screen {
  pub edge: u32,
  pub observer: Size,
}

impl Screen {
  pub fn new(quality: Quality, pair: bool) -> Self {
    let edge = quality.limit(pair);
    let observer = if pair {
      // Keep the A/B observer at precisely 64:45 at every setting.
      let k = edge / 128;
      Size {
        width: 128 * k,
        height: 90 * k,
      }
    } else {
      Size {
        width: edge,
        height: edge / 16 * 9,
      }
    };
    Self { edge, observer }
  }

  pub fn count(self, m: &Model, step: Time) -> u64 {
    // Canvas can change aspect with every shot. For a source or canvas
    // reserve the square upper bound instead of evaluating future pictures.
    let estimate = |project: &review_core::Project| {
      let mode = m.source.as_ref().map_or(m.mode, |id| {
        crate::model::Viewpoints::of(project, id).effective(m.view_mode())
      });
      if mode == Mode::Scene {
        return bytes(self.observer);
      }
      if m.source.is_none()
        && mode == Mode::Camera
        && let Some(id) = &m.sequence
        && let Ok(seq) = project.sequence(id)
      {
        return bytes(fit(seq.size, self.edge));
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
  if cfg!(windows) {
    return u64::from(size.width) * u64::from(size.height) * 4;
  }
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
  fn changing_resolution_keeps_each_observer_gate() {
    for quality in Quality::ALL {
      let pair = Screen::new(quality, true);
      let single = Screen::new(quality, false);
      assert_eq!(pair.observer.width * 45, pair.observer.height * 64);
      assert_eq!(single.observer.width * 9, single.observer.height * 16);
      assert!(pair.observer.width <= pair.edge && single.observer.width <= single.edge);
      for (screen, n) in [(single, 1), (pair, 2)] {
        let cost = bytes(screen.observer) * n;
        assert!(count(Time::new(1, 60).unwrap(), cost) * cost <= SURFACE_BYTES);
      }
    }
  }
  #[test]
  fn cover_cuts_at_different_rates_and_bound_retained_surfaces() {
    let hd = bytes(Screen::new(Quality::Standard, false).observer);
    let both = bytes(Screen::new(Quality::Standard, true).observer) * 2;
    for (ticks, scale, count_at_rate) in [
      (1, 24, 10),
      (1001, 30000, 12),
      (1, 60, 24),
      (1, 120, 32),
      (1, 1, 1),
    ] {
      let step = Time::new(ticks, scale).unwrap();
      assert_eq!(count(step, hd), count_at_rate.min(SURFACE_BYTES / hd));
      assert_eq!(count(step, both), count_at_rate.min(SURFACE_BYTES / both));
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
