//! The A2 source selection survives changes to the length of the picture.
//! Resolve it against the whole sequence before rendering any subrange.
use serde::{Deserialize, Serialize};
use std::ops::Range;

mod fades;
pub(crate) use fades::{FadeCurve, FadeEdge, FadeEnvelope};
mod volume;
pub(crate) use volume::{VolumeCurve, VolumeKey};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct AudioClip {
  pub in_ms: u64,
  pub out_ms: Option<u64>,
  pub fade_in_ms: u64,
  pub fade_out_ms: u64,
  #[serde(skip_serializing_if = "FadeCurve::linear")]
  pub fade_in_midpoint_pct: FadeCurve,
  #[serde(skip_serializing_if = "FadeCurve::linear")]
  pub fade_out_midpoint_pct: FadeCurve,
}

impl AudioClip {
  pub fn is_default(&self) -> bool {
    *self == Self::default()
  }

  pub fn selection(self, limit: u64) -> Result<Range<u64>, String> {
    let end = self.out_ms.unwrap_or(limit);
    if self.in_ms >= end || end > limit {
      return Err("Keep a nonempty selection inside the soundtrack.".into());
    }
    Ok(self.in_ms..end)
  }

  pub fn validate(self, duration: Option<u64>) -> Result<(), String> {
    let selection = self.selection(duration.unwrap_or(i64::MAX as u64))?;
    if self
      .fade_in_ms
      .checked_add(self.fade_out_ms)
      .is_none_or(|n| n > selection.end - selection.start)
    {
      return Err("The two fades exceed the length of the music selection.".into());
    }
    self.fade_in_midpoint_pct.validate(self.fade_in_ms)?;
    self.fade_out_midpoint_pct.validate(self.fade_out_ms)
  }

  /// Shorten both ramps in proportion when the retained or audible
  /// interval becomes shorter than the requested fade times.
  pub fn fit_fades(mut self, len: u64) -> Self {
    let fades = FadeEnvelope::new(0, len, self.fade_in_ms, self.fade_out_ms);
    self.fade_in_ms = fades.fade_in_ms;
    self.fade_out_ms = fades.fade_out_ms;
    self.fade_in_midpoint_pct = self.fade_in_midpoint_pct.for_duration(self.fade_in_ms);
    self.fade_out_midpoint_pct = self.fade_out_midpoint_pct.for_duration(self.fade_out_ms);
    self
  }
}

/// The effective span in both clocks. Ends are exclusive. Fades attach to
/// what actually plays, even when a long song extends past the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Region {
  pub source_in_ms: u64,
  pub source_out_ms: u64,
  pub tape_in_ms: u64,
  pub tape_out_ms: u64,
  pub fade_in_ms: u64,
  pub fade_out_ms: u64,
  #[serde(skip_serializing_if = "FadeCurve::linear")]
  pub fade_in_midpoint_pct: FadeCurve,
  #[serde(skip_serializing_if = "FadeCurve::linear")]
  pub fade_out_midpoint_pct: FadeCurve,
}

impl Region {
  pub fn new(source: Range<u64>, tape_in_ms: u64, clip: AudioClip) -> Self {
    let len = source.end - source.start;
    // Moving A2 or shortening V1 can temporarily expose less audio. Keep
    // the stored durations so extending the picture restores both fades.
    let effective = clip.fit_fades(len);
    Self {
      source_in_ms: source.start,
      source_out_ms: source.end,
      tape_in_ms,
      tape_out_ms: tape_in_ms + len,
      fade_in_ms: effective.fade_in_ms,
      fade_out_ms: effective.fade_out_ms,
      fade_in_midpoint_pct: effective.fade_in_midpoint_pct,
      fade_out_midpoint_pct: effective.fade_out_midpoint_pct,
    }
  }

  pub fn source_at(self, tape_ms: u64) -> Option<u64> {
    (self.tape_in_ms..self.tape_out_ms)
      .contains(&tape_ms)
      .then(|| self.source_in_ms + (tape_ms - self.tape_in_ms))
  }

  pub fn envelope(self) -> FadeEnvelope {
    FadeEnvelope {
      start_ms: self.tape_in_ms,
      end_ms: self.tape_out_ms,
      fade_in_ms: self.fade_in_ms,
      fade_out_ms: self.fade_out_ms,
      fade_in_midpoint_pct: self.fade_in_midpoint_pct,
      fade_out_midpoint_pct: self.fade_out_midpoint_pct,
    }
  }

  pub fn gain(self, tape_ms: f64) -> f64 {
    self.envelope().gain(tape_ms)
  }

  /// Evaluate the same source-relative volume and sequence-relative fades
  /// for the monitor, the agent and each rendered sample.
  pub fn levels(self, curve: &VolumeCurve, level: u8, tape_ms: f64) -> (f64, f64) {
    let envelope = self.gain(tape_ms);
    let source = self.source_in_ms as f64 + (tape_ms - self.tape_in_ms as f64);
    let gain = curve.gain(source);
    // The native player accepts 0..1. Limit boosts before the edge fades
    // so a boosted region still fades over its entire requested duration.
    (
      gain * envelope,
      (gain * f64::from(level) / 100.).min(1.) * envelope,
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_same_envelope_covers_the_monitor_and_partial_exports() {
    let clip = AudioClip {
      in_ms: 1600,
      out_ms: Some(3400),
      fade_in_ms: 400,
      fade_out_ms: 600,
      ..Default::default()
    };
    let full = Region::new(1600..3400, 200, clip);
    assert_eq!(full.source_at(199), None);
    assert_eq!(full.source_at(200), Some(1600));
    assert_eq!(full.source_at(1999), Some(3399));
    assert_eq!(full.source_at(2000), None);
    assert_eq!(full.gain(200.), 0.);
    assert_eq!(full.gain(400.), 0.5);
    assert_eq!(full.gain(810.), 1.);
    assert_eq!(full.gain(1700.), 0.5);
    assert_eq!(full.gain(2000.), 0.);
    let short = Region::new(1700..1900, 0, clip);
    assert_eq!((short.fade_in_ms, short.fade_out_ms), (80, 120));
    assert_eq!(short.gain(79.5), 79.5 / 80.);
    assert_eq!(short.gain(80.), 1.);
    assert!(clip.validate(Some(3399)).is_err());
    assert!(clip.validate(Some(3400)).is_ok());
    assert!(
      AudioClip {
        fade_in_ms: u64::MAX,
        ..clip
      }
      .validate(None)
      .is_err()
    );
  }
}
