//! A2 volume automation lives on the original audio clock. Trims hide
//! keys, while moving a cue carries all of its gain changes along.
use serde::{Deserialize, Serialize};
use std::{ops::Range, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VolumeKey {
  pub source_ms: u64,
  pub gain_percent: u16,
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct VolumeCurve(Arc<[VolumeKey]>);

impl VolumeCurve {
  pub const MAX_KEYS: usize = 4096;
  pub const MAX_GAIN: u16 = 200;

  pub fn new(keys: Vec<VolumeKey>, duration: u64) -> Result<Self, String> {
    let curve = Self(keys.into());
    curve.validate(duration)?;
    Ok(curve)
  }

  pub fn validate(&self, duration: u64) -> Result<(), String> {
    if self.0.len() > Self::MAX_KEYS {
      return Err(format!("Use at most {} music volume keys.", Self::MAX_KEYS));
    }
    if self
      .0
      .iter()
      .any(|k| k.source_ms >= duration || k.gain_percent > Self::MAX_GAIN)
    {
      return Err(
        "Place each volume key inside the song with a gain from 0 to 200 percent.".into(),
      );
    }
    if self
      .0
      .windows(2)
      .any(|pair| pair[0].source_ms >= pair[1].source_ms)
    {
      return Err("List volume keys in strictly increasing source time.".into());
    }
    Ok(())
  }

  pub fn keys(&self) -> &[VolumeKey] {
    &self.0
  }

  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  pub fn gain(&self, source_ms: f64) -> f64 {
    let keys = self.keys();
    let next = keys.partition_point(|k| k.source_ms as f64 <= source_ms);
    let gain = match (keys[..next].last(), keys.get(next)) {
      (None, None) => 100.,
      (Some(k), None) | (None, Some(k)) => f64::from(k.gain_percent),
      (Some(a), Some(b)) => {
        let u = (source_ms - a.source_ms as f64) / (b.source_ms - a.source_ms) as f64;
        f64::from(a.gain_percent) * (1. - u) + f64::from(b.gain_percent) * u
      }
    };
    gain / 100.
  }

  pub fn percent(&self, ms: u64) -> u16 {
    (self.gain(ms as f64) * 100.).round() as u16
  }

  pub fn set(&self, key: VolumeKey, duration: u64) -> Result<Self, String> {
    let mut keys = self.0.to_vec();
    match keys.binary_search_by_key(&key.source_ms, |k| k.source_ms) {
      Ok(i) => keys[i] = key,
      Err(i) => keys.insert(i, key),
    }
    Self::new(keys, duration)
  }

  pub fn remove(&self, at: u64) -> Result<Self, String> {
    let i = self
      .0
      .binary_search_by_key(&at, |k| k.source_ms)
      .map_err(|_| "No music volume key at this source time.")?;
    let mut keys = self.0.to_vec();
    keys.remove(i);
    Ok(Self(keys.into()))
  }

  /// Lower a marked passage. Keep existing interior detail, and never
  /// move a neighboring key to make room for a ramp.
  pub fn duck(
    &self,
    source: Range<u64>,
    percent: u16,
    ramp_ms: u64,
    duration: u64,
  ) -> Result<Self, String> {
    if source.is_empty() || source.end > duration || percent >= 100 || ramp_ms == 0 {
      return Err(
        "Choose a nonempty passage, a gain below 100% and a positive ramp duration.".into(),
      );
    }
    let start = source.start;
    let end = source.end;
    let left = start.saturating_sub(ramp_ms);
    let right = end.saturating_add(ramp_ms).min(duration - 1);
    let mut keys = self.0.to_vec();
    // The end marks the first instant at which the return ramp can start.
    // When the selection reaches EOF, use the last available source point.
    for at in [left, start, end.min(duration - 1), right] {
      if let Err(i) = keys.binary_search_by_key(&at, |k| k.source_ms) {
        keys.insert(
          i,
          VolumeKey {
            source_ms: at,
            gain_percent: self.percent(at),
          },
        );
      }
    }
    for key in &mut keys {
      let t = key.source_ms;
      if t < left || t > right {
        continue;
      }
      let amount = if t < start {
        (t - left) as f64 / (start - left) as f64
      } else if t > end {
        (right - t) as f64 / (right - end) as f64
      } else {
        1.
      };
      key.gain_percent = (f64::from(key.gain_percent)
        * (1. - amount * f64::from(100 - percent) / 100.))
        .round() as u16;
    }
    Self::new(keys, duration)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::soundtrack::{AudioClip, Region};

  fn key(source_ms: u64, gain_percent: u16) -> VolumeKey {
    VolumeKey {
      source_ms,
      gain_percent,
    }
  }

  #[test]
  fn automation_is_in_source_time_and_edge_fades_stay_on_the_picture() {
    let curve = VolumeCurve::new(vec![key(700, 200), key(1100, 0), key(1200, 50)], 1500).unwrap();
    assert_eq!(curve.gain(600.), 2.);
    assert_eq!(curve.gain(800.), 1.5);
    assert_eq!(curve.gain(1100.), 0.);
    assert_eq!(curve.gain(1150.5), 0.2525);
    assert_eq!(curve.gain(1320.), 0.5);
    let region = Region::new(
      700..1350,
      100,
      AudioClip {
        fade_in_ms: 200,
        fade_out_ms: 100,
        ..Default::default()
      },
    );
    assert_eq!(region.levels(&curve, 40, 200.), (0.75, 0.3));
    assert_eq!(region.levels(&curve, 90, 200.), (0.75, 0.5));
    assert_eq!(region.levels(&curve, 90, 500.), (0., 0.));
    assert_eq!(region.levels(&curve, 40, 700.), (0.25, 0.1));
    let moved = Region::new(900..1350, 0, AudioClip::default());
    assert_eq!(moved.levels(&curve, 90, 200.), (0., 0.));
    assert_eq!(moved.levels(&curve, 90, 300.), (0.5, 0.45));
  }

  #[test]
  fn marked_passages_keep_inner_keys_and_do_not_change_other_intervals() {
    let curve = VolumeCurve::new(vec![key(10, 100), key(500, 40), key(700, 100)], 800).unwrap();
    let dip = curve.duck(400..600, 25, 100, 800).unwrap();
    assert_eq!(dip.percent(500), 10);
    assert_eq!(dip.percent(600), 18);
    assert_eq!(dip.percent(700), 100);
    assert_eq!(dip.percent(799), 100);
    assert_eq!(dip.percent(10), 100);
    assert_eq!(dip.keys().len(), 6);
    let full = VolumeCurve::default().duck(0..800, 0, 300, 800).unwrap();
    assert_eq!(full.keys(), [key(0, 0), key(799, 0)]);
    let single = VolumeCurve::default().duck(0..1, 0, 1, 1).unwrap();
    assert_eq!(single.keys(), [key(0, 0)]);
    let shortened = VolumeCurve::default().duck(10..710, 25, 250, 800).unwrap();
    assert_eq!(
      shortened.keys(),
      [key(0, 100), key(10, 25), key(710, 25), key(799, 100)]
    );
  }

  #[test]
  fn volume_rejects_duplicate_unordered_and_out_of_bounds_points() {
    for keys in [
      vec![key(10, 30), key(10, 50)],
      vec![key(110, 20), key(8, 30)],
      vec![key(1000, 100)],
      vec![key(90, 201)],
    ] {
      assert!(VolumeCurve::new(keys, 1000).is_err());
    }
    let original = VolumeCurve::default();
    let one = original
      .set(key(200, 100), 500)
      .unwrap()
      .set(key(200, 125), 500)
      .unwrap();
    assert_eq!(one.keys(), [key(200, 125)]);
    assert_eq!(one.remove(200).unwrap(), original);
    assert!(one.remove(201).is_err());
  }
}
