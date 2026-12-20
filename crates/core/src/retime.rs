//! Place input time on a shot or layer's local clock. Only the input moves.
//! Camera keys, screen artwork, placement timing and sound retain their clocks.
use crate::clock::SAMPLE_GRID as GRID;
use crate::{Error, Id, Layer, Shot, Span, Time, TimeError, invalid};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The authored time and relative input time of a beat. An explicit tangent
/// sets the instantaneous input speed on both sides of the beat. Without it
/// each side uses its own straight line. Identical inputs create a hold.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeKey {
  pub at: Time,
  pub input: Time,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub speed: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TimeMap(pub Arc<[TimeKey]>);

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Timing {
  pub input: Time,
  pub speed: f64,
  pub holding: bool,
  /// Local interval between the two active authored beats. Consecutive
  /// intervals holding the same input are reported as one continuous hold.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub interval: Option<Span>,
}

struct Section {
  left: TimeKey,
  right: TimeKey,
  length: Time,
  distance: Time,
  rate: f64,
  first: f64,
  last: f64,
}

impl Section {
  fn new(left: TimeKey, right: TimeKey) -> Result<Self, TimeError> {
    let length = right.at.minus(left.at)?;
    let distance = right.input.minus(left.input)?;
    let top = u128::from(distance.ticks()) * u128::from(length.scale());
    let bottom = u128::from(length.ticks()) * u128::from(distance.scale());
    let rate = top as f64 / bottom as f64;
    Ok(Self {
      left,
      right,
      length,
      distance,
      rate,
      first: left.speed.unwrap_or(rate),
      last: right.speed.unwrap_or(rate),
    })
  }

  fn straight(&self) -> bool {
    self.first == self.rate && self.last == self.rate
  }

  fn monotone(&self) -> bool {
    if self.distance == Time::ZERO {
      return self.first == 0. && self.last == 0.;
    }
    // The derivative is quadratic in normalized time. Checking its endpoints
    // and interior minimum avoids any sampling gaps in the validation.
    let a = 3. * (self.first + self.last - 2. * self.rate);
    let b = 2. * (3. * self.rate - 2. * self.first - self.last);
    if !a.is_finite() || !b.is_finite() {
      return false;
    }
    let t = -b / (2. * a);
    a <= 0. || !(0.0..1.0).contains(&t) || self.profile().speed(t) >= -1e-12 * self.rate
  }

  fn profile(&self) -> SpeedSection {
    SpeedSection {
      start: self.left.at,
      end: self.right.at,
      first: self.first,
      last: self.last,
      mean: self.rate,
    }
  }

  fn position(&self, at: Time) -> Result<Time, TimeError> {
    if self.distance == Time::ZERO || at <= self.left.at {
      return Ok(self.left.input);
    }
    if at >= self.right.at {
      return Ok(self.right.input);
    }
    if self.straight()
      && let Ok(input) = at
        .minus(self.left.at)
        .and_then(|part| self.distance.scaled_by(part, self.length))
        .and_then(|delta| self.left.input.plus(delta))
    {
      return Ok(input);
    }
    // Evaluate a cubic Hermite interval relative to its left endpoint.
    // Clamp to the half-open interval even if rounding approaches the end.
    let t = at.fraction(self.left.at, self.right.at);
    let u = 1. - t;
    let delta = self.distance.as_seconds() * t * t * (3. - 2. * t)
      + self.length.as_seconds() * t * u * (u * self.first - t * self.last);
    let start = self.left.input.units_floor(GRID)?;
    let scale = u128::from(self.left.input.scale());
    let residue = (u128::from(self.left.input.ticks()) * u128::from(GRID)) % scale;
    let sub = residue as f64 / scale as f64;
    let right = self.right.input.units_ceil(GRID)?;
    let ticks = start.saturating_add((delta * f64::from(GRID) + sub).round() as u64);
    Ok(Time::new(ticks.min(right - 1), GRID)?.max(self.left.input))
  }

  fn inverse(&self, target: Time) -> Result<Time, TimeError> {
    if self.straight()
      && let Ok(output) = target
        .minus(self.left.input)
        .and_then(|part| self.length.scaled_by(part, self.distance))
        .and_then(|delta| self.left.at.plus(delta))
    {
      return Ok(output);
    }
    // Search the same monotone function used to sample a picture. Choose the
    // first instant at or after a source cue, including a hold at that cue.
    let mut lo = self.left.at.units_ceil(GRID)?;
    let mut hi = self.right.at.units_ceil(GRID)?;
    while lo < hi {
      let mid = lo + (hi - lo) / 2;
      if self.position(Time::new(mid, GRID)?)? < target {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    Ok(Time::new(lo, GRID)?.min(self.right.at))
  }
}

impl TimeMap {
  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  pub(crate) fn check(&self, id: &Id, duration: Time) -> Result<(), Error> {
    if self.is_empty() {
      return Ok(());
    }
    let keys = &self.0;
    if keys.len() < 2
      || keys[0].at != Time::ZERO
      || keys[0].input != Time::ZERO
      || keys.last().unwrap().at != duration
    {
      return Err(invalid(
        id,
        "time map must start at zero input and local time and end at the output duration",
      ));
    }
    for k in keys.iter() {
      if k.speed.is_some_and(|v| !v.is_finite() || v < 0.) {
        return Err(invalid(
          id,
          "time map speeds must be finite and nonnegative",
        ));
      }
      k.at.units_ceil(GRID)?;
      k.input.units_ceil(GRID)?;
    }
    for (i, pair) in keys.windows(2).enumerate() {
      if pair[0].at >= pair[1].at || pair[0].input > pair[1].input {
        return Err(invalid(
          id,
          format!(
            "time map key {} must advance local time without reversing the input",
            i + 2
          ),
        ));
      }
      if !Section::new(pair[0], pair[1])?.monotone() {
        return Err(invalid(
          id,
          format!(
            "time map interval {} would reverse or drift during a hold",
            i + 1
          ),
        ));
      }
    }
    Ok(())
  }

  /// Include the final point for endpoint inspection and inverse range queries.
  /// Actual pictures continue to use half-open ranges.
  pub fn sample(&self, at: Time) -> Result<Timing, TimeError> {
    if self.is_empty() {
      return Ok(Timing {
        input: at,
        speed: 1.,
        holding: false,
        interval: None,
      });
    }
    let keys = &self.0;
    let i = keys
      .partition_point(|k| k.at <= at)
      .saturating_sub(1)
      .min(keys.len().saturating_sub(2));
    let left = keys[i];
    let Some(&right) = keys.get(i + 1) else {
      return Ok(Timing {
        input: left.input,
        speed: 0.,
        holding: true,
        interval: None,
      });
    };
    let section = Section::new(left, right)?;
    let t = at.max(left.at).min(right.at).fraction(left.at, right.at);
    let interval = if section.distance == Time::ZERO {
      let start = keys[keys.partition_point(|k| k.input < left.input)].at;
      let end = keys[keys.partition_point(|k| k.input <= left.input) - 1].at;
      Span {
        start,
        duration: end.sample_since(start)?,
      }
    } else {
      Span {
        start: left.at,
        duration: section.length,
      }
    };
    Ok(Timing {
      input: section.position(at)?,
      interval: Some(interval),
      speed: section.profile().speed(t).max(0.),
      holding: section.distance == Time::ZERO,
    })
  }

  pub fn first_at(&self, input: Time) -> Result<Option<Time>, TimeError> {
    if self.is_empty() {
      return Ok(Some(input));
    }
    let keys = &self.0;
    let i = keys.partition_point(|k| k.input < input);
    let Some(&right) = keys.get(i) else {
      return Ok(None);
    };
    if input == right.input || i == 0 {
      return Ok(Some(right.at));
    }
    Section::new(keys[i - 1], right)?.inverse(input).map(Some)
  }

  pub fn with_offset(&self, at: Time, offset: Time) -> Result<Timing, TimeError> {
    let mut timing = self.sample(at)?;
    timing.input = offset.sample_plus(timing.input)?;
    Ok(timing)
  }

  pub fn extent(&self, duration: Time) -> Time {
    self.0.last().map_or(duration, |p| p.input)
  }

  pub fn ends_in_hold(&self) -> bool {
    matches!(&self.0[..], [..,a,b] if a.input==b.input)
  }
}

impl Shot {
  pub fn timing(&self, at: Time) -> Result<Timing, TimeError> {
    self.time_map.with_offset(at, self.offset)
  }
}

impl Layer {
  pub fn timing(&self, local: Time) -> Result<Timing, TimeError> {
    self.time_map.with_offset(local, self.offset)
  }
}

/// Input seconds per output second at each endpoint and over the interval.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeedSection {
  pub start: Time,
  pub end: Time,
  pub first: f64,
  pub last: f64,
  pub mean: f64,
}

impl SpeedSection {
  /// The middle control value of the quadratic Bézier speed curve.
  pub fn control(&self) -> f64 {
    3. * self.mean - self.first - self.last
  }

  pub fn peak(&self) -> f64 {
    let control = self.control();
    if control <= self.first.max(self.last) {
      return self.first.max(self.last);
    }
    self.speed((control - self.first) / (2. * control - self.first - self.last))
  }

  pub fn speed(&self, fraction: f64) -> f64 {
    if self.first == self.mean && self.last == self.mean {
      return self.mean;
    }
    let t = fraction.clamp(0., 1.);
    let u = 1. - t;
    self.first * u * u + 2. * self.control() * t * u + self.last * t * t
  }
}

impl TimeMap {
  pub fn sections(&self) -> impl Iterator<Item = SpeedSection> + '_ {
    self
      .0
      .windows(2)
      .filter_map(|p| Section::new(p[0], p[1]).ok().map(|s| s.profile()))
  }
}

/// The owner clock and the direct input clock of a shot, layer or overlay.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InputTiming {
  pub source: Id,
  pub local: Time,
  #[serde(flatten)]
  pub timing: Timing,
}

impl crate::Project {
  /// The caller always supplies owner time. Inactive layers have no input
  /// at this instant. Visibility does not remove the authored time mapping.
  pub fn input_timing(
    &self,
    id: &Id,
    layer: Option<&Id>,
    at: Time,
  ) -> Result<Option<InputTiming>, Error> {
    if self.duration(id)?.is_some_and(|d| at >= d) {
      return Err(invalid(id, "time outside the owner"));
    }
    if let Some(layer) = layer {
      let subject = self
        .get(id)?
        .object
        .layer(layer)
        .ok_or_else(|| invalid(id, format!("unknown layer '{layer}'")))?;
      let Some(local) = subject.span.local(at)? else {
        return Ok(None);
      };
      Ok(Some(InputTiming {
        source: subject.source.clone(),
        local,
        timing: subject.timing(local)?,
      }))
    } else {
      let shot = self.shot(id)?;
      Ok(Some(InputTiming {
        source: shot.source.clone(),
        local: at,
        timing: shot.timing(at)?,
      }))
    }
  }
}
