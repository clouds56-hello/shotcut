use super::Speed;
use std::ops::Range;

impl Speed {
  /// Instantaneous playback multiplier while moving. A hold is indicated
  /// separately by the sampled point because it uses the same source time.
  pub fn rate_at(&self, source_ms: u64) -> f64 {
    self.at(source_ms).0
  }

  pub fn validate(&self) -> Result<(), String> {
    let check_rate = |rate: f64| {
      if !(0.0625..=16.).contains(&rate) {
        return Err(
          "Speed and effective keyframe rates must be between 0.0625 and 16.".to_string(),
        );
      }
      Ok(())
    };
    check_rate(self.rate)?;
    let mut previous = None;
    for key in &self.keyframes {
      if previous.is_some_and(|timestamp| timestamp >= key.source_ms) {
        return Err("Speed keyframes must have strictly increasing source_ms.".into());
      }
      previous = Some(key.source_ms);
      check_rate(self.rate * key.rate)?;
    }
    Ok(())
  }

  // Interpolate at trim boundaries too. A key outside the trim can influence
  // the speed inside it, but its freeze is never pulled into the shot.
  fn at(&self, source_ms: u64) -> (f64, u64) {
    let keys = &self.keyframes;
    let i = keys.partition_point(|key| key.source_ms < source_ms);
    let (rate, hold_ms) = match (i, keys.get(i)) {
      (0, None) => (1., 0),
      (_, Some(key)) if key.source_ms == source_ms => (key.rate, key.hold_ms),
      (0, Some(first)) => (first.rate, 0),
      (_, None) => (keys[i - 1].rate, 0),
      (_, Some(right)) => {
        let left = &keys[i - 1];
        let t = (source_ms - left.source_ms) as f64 / (right.source_ms - left.source_ms) as f64;
        (left.rate + t * (right.rate - left.rate), 0)
      }
    };
    (self.rate * rate, hold_ms)
  }
}

/// Compiled once per trim. An empty curve is the integer identity mapping.
#[derive(Clone, Debug, Default)]
pub(super) struct Curve(Box<[Interval]>);

#[derive(Clone, Debug)]
struct Interval {
  source_offset: u64,
  start: f64,
  moving_from: f64,
  rate: f64,
  slope: f64,
}

impl Interval {
  // Speed is linear in *source* time. Integrate dt = ds / (rate + slope*s)
  // and use the exact inverse, so seeks never depend on a sampling step.
  fn elapsed(&self, distance: u64) -> f64 {
    let unscaled = distance as f64 / self.rate;
    if self.slope == 0. {
      unscaled
    } else {
      (self.slope * unscaled).ln_1p() / self.slope
    }
  }

  fn distance(&self, elapsed: f64) -> f64 {
    if self.slope == 0. {
      self.rate * elapsed
    } else {
      self.rate * (self.slope * elapsed).exp_m1() / self.slope
    }
  }
}

impl Curve {
  pub(super) fn is_identity(&self) -> bool {
    self.0.is_empty()
  }

  pub(super) fn compile(source: &Range<u64>, speed: &Speed) -> Result<(Self, u64), String> {
    speed.validate()?;
    if speed.rate == 1. && speed.keyframes.is_empty() {
      return Ok((Self::default(), source.end - source.start));
    }
    let mut segments = Vec::new();
    let mut elapsed = 0.;
    let mut left = source.start;
    let (mut rate, mut hold_ms) = speed.at(left);
    for right in speed
      .keyframes
      .iter()
      .map(|key| key.source_ms)
      .filter(|&t| source.start < t && t < source.end)
      .chain([source.end])
    {
      let (next_rate, next_hold_ms) = speed.at(right);
      let segment = Interval {
        source_offset: left - source.start,
        start: elapsed,
        moving_from: elapsed + hold_ms as f64,
        rate,
        slope: (next_rate - rate) / (right - left) as f64,
      };
      elapsed = segment.moving_from + segment.elapsed(right - left);
      segments.push(segment);
      left = right;
      rate = next_rate;
      hold_ms = next_hold_ms;
    }
    if !elapsed.is_finite() || elapsed >= u64::MAX as f64 {
      return Err("The retimed shot is too long.".into());
    }
    Ok((Self(segments.into()), (elapsed.round() as u64).max(1)))
  }

  pub(super) fn sample(&self, elapsed: f64) -> (f64, bool) {
    let i = self.0.partition_point(|segment| segment.start <= elapsed);
    if i == 0 {
      return (elapsed, false);
    }
    let segment = &self.0[i - 1];
    let moving = elapsed - segment.moving_from;
    let offset = segment.source_offset as f64 + segment.distance(moving.max(0.));
    (offset, moving < 0.)
  }

  pub(super) fn source_ms(&self, elapsed: u64) -> u64 {
    if self.0.is_empty() {
      elapsed
    } else {
      self.sample(elapsed as f64).0.round() as u64
    }
  }

  pub(super) fn position(&self, offset: u64) -> u64 {
    let i = self
      .0
      .partition_point(|segment| segment.source_offset <= offset);
    if i == 0 {
      return offset;
    }
    let segment = &self.0[i - 1];
    if offset == segment.source_offset && segment.moving_from > segment.start {
      // Rounding down a fractional boundary could seek to the preceding image.
      segment.start.ceil() as u64
    } else {
      (segment.moving_from + segment.elapsed(offset - segment.source_offset)).round() as u64
    }
  }
}
