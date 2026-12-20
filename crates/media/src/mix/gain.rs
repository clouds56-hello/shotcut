//! Evaluate the volume curve by absolute sample index. The first sample
//! at or after a key owns that key. No accumulated increment can drift at
//! a buffer boundary, even when a trim begins between output samples.
use super::*;
use review_core::{Easing, channel_gains};

struct Beat {
  first: u64,
  position: f64,
  value: f64,
  easing: Easing,
}

pub(super) struct Levels {
  keys: Vec<Beat>,
  static_gain: [f64; 2],
}

impl Levels {
  pub fn new(sound: &SoundRegion) -> Result<Self> {
    let base = sound.curve_start();
    let origin = sound.span.start;
    let mut keys = Vec::with_capacity(sound.envelope.keys.len());
    for key in sound.envelope.keys.iter() {
      // A recording key hidden by the head trim still influences the
      // interpolation at the first audible sample.
      let (first, elapsed) = if key.at < base {
        (
          origin.units_ceil(SAMPLE_RATE)?,
          -base.sample_since(key.at)?.as_seconds(),
        )
      } else {
        let offset = key.at.boundary_since(base)?;
        let at = origin.boundary_plus(offset)?;
        (at.units_ceil(SAMPLE_RATE)?, offset.as_seconds())
      };
      keys.push(Beat {
        first,
        position: (origin.as_seconds() + elapsed) * f64::from(SAMPLE_RATE),
        value: key.value,
        easing: key.easing,
      });
    }
    Ok(Self {
      keys,
      static_gain: channel_gains(sound.gain, sound.balance),
    })
  }

  pub fn process(&self, start: u64, samples: &mut [[f32; 2]]) {
    if self.keys.is_empty() {
      if self.static_gain != [1., 1.] {
        let pair = self.static_gain.map(|v| v as f32);
        for [l, r] in samples {
          *l *= pair[0];
          *r *= pair[1];
        }
      }
      return;
    }
    let mut i = self.keys.partition_point(|k| k.first <= start);
    for (index, [l, r]) in samples.iter_mut().enumerate() {
      let at = start + index as u64;
      while self.keys.get(i).is_some_and(|k| k.first <= at) {
        i += 1;
      }
      let gain = if i == 0 {
        self.keys[0].value
      } else if let Some(b) = self.keys.get(i) {
        let a = &self.keys[i - 1];
        let t = a
          .easing
          .progress((at as f64 - a.position) / (b.position - a.position));
        a.value + (b.value - a.value) * t
      } else {
        self.keys[i - 1].value
      };
      *l *= (gain * self.static_gain[0]) as f32;
      *r *= (gain * self.static_gain[1]) as f32;
    }
  }
}
