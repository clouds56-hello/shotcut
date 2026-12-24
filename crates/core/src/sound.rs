//! A fader and volume curve belong to one audio placement. A recording
//! curve follows its original samples even as a clip is trimmed or moved.
mod index;
pub use index::SoundIndex;

use crate::{Error, Id, Key, Object, Project, Sound, SoundRegion, Time, TimeError, invalid};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VolumeClock {
  #[default]
  Placement,
  Recording,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
  #[serde(default)]
  pub clock: VolumeClock,
  pub keys: Arc<[Key]>,
}

impl Envelope {
  pub fn is_empty(&self) -> bool {
    self.keys.is_empty()
  }

  pub(crate) fn is_default(&self) -> bool {
    self.is_empty() && self.clock == VolumeClock::Placement
  }

  pub fn sample(&self, time: Time) -> f64 {
    Key::sample(&self.keys, time).unwrap_or(1.)
  }

  pub fn at(&self, local: Time, original: Time) -> f64 {
    self.sample(match self.clock {
      VolumeClock::Placement => local,
      VolumeClock::Recording => original,
    })
  }
}

/// Stereo balance attenuates the opposite channel. It never folds a channel
/// into the other or changes the level at center.
pub fn channel_gains(gain: f64, balance: f64) -> [f64; 2] {
  [gain * (1. - balance.max(0.)), gain * (1. + balance.min(0.))]
}

pub(crate) fn no_low_cut(hz: &u16) -> bool {
  *hz == 0
}

impl SoundRegion {
  pub fn curve_start(&self) -> Time {
    match self.envelope.clock {
      VolumeClock::Placement => Time::ZERO,
      VolumeClock::Recording => self.source.at,
    }
  }

  pub fn level(&self, local: Time) -> Result<[f64; 2], TimeError> {
    let gain = self.gain * self.envelope.sample(self.curve_start().sample_plus(local)?);
    Ok(channel_gains(gain, self.balance))
  }
}

impl Project {
  pub(crate) fn check_sound(&self, id: &Id, sound: &Sound) -> Result<(), Error> {
    let fail = |message: &str| invalid(id, format!("audio placement '{}': {message}", sound.id));
    if !(0.0..=64.).contains(&sound.gain) {
      return Err(fail("invalid audio gain"));
    }
    if !(-1.0..=1.).contains(&sound.balance) {
      return Err(fail("balance must be between -1 and 1"));
    }
    if sound.low_cut_hz != 0 && !(20..=500).contains(&sound.low_cut_hz) {
      return Err(fail("low_cut_hz must be zero or from 20 to 500 Hz"));
    }
    let envelope = &sound.envelope;
    if envelope.is_empty() {
      return Ok(());
    }
    let end = match envelope.clock {
      VolumeClock::Placement => sound.span.duration,
      VolumeClock::Recording => {
        let source = match &self.get(&sound.source)?.object {
          Object::Clip(c) => &c.source,
          _ => &sound.source,
        };
        self
          .duration(source)?
          .ok_or_else(|| fail("expected a timed recording"))?
      }
    };
    if envelope
      .keys
      .windows(2)
      .any(|pair| pair[0].at >= pair[1].at)
    {
      return Err(fail("volume keys must have strictly increasing times"));
    }
    for (index, key) in envelope.keys.iter().enumerate() {
      if key.at > end || !(0.0..=64.).contains(&key.value) {
        return Err(fail(&format!(
          "volume key {} lies outside its clock or gain range",
          index + 1
        )));
      }
    }
    Ok(())
  }
}
