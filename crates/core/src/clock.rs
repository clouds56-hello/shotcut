use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, fmt};

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum TimeError {
  #[error("time scale must be positive")]
  ZeroScale,
  #[error("frame duration must be positive")]
  ZeroStep,
  #[error("time would be negative")]
  Negative,
  #[error("exact time exceeds the supported range")]
  Overflow,
}

/// Nonnegative seconds as a reduced fraction. A frame boundary stays exact
/// through trims, nested clocks and sample rate changes.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Parts")]
pub struct Time {
  ticks: u64,
  scale: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Parts {
  ticks: u64,
  scale: u32,
}

impl TryFrom<Parts> for Time {
  type Error = TimeError;
  fn try_from(p: Parts) -> Result<Self, Self::Error> {
    Self::new(p.ticks, p.scale)
  }
}

impl Default for Time {
  fn default() -> Self {
    Self::ZERO
  }
}

impl Time {
  pub const ZERO: Self = Self::seconds(0);

  pub const fn seconds(ticks: u64) -> Self {
    Self { ticks, scale: 1 }
  }

  pub fn millis(ms: u64) -> Self {
    Self::new(ms, 1_000).expect("valid millisecond time")
  }

  pub fn new(ticks: u64, scale: u32) -> Result<Self, TimeError> {
    Self::reduced(ticks.into(), scale.into())
  }

  fn reduced(ticks: u128, scale: u128) -> Result<Self, TimeError> {
    if scale == 0 {
      return Err(TimeError::ZeroScale);
    }
    let (mut a, mut b) = (ticks, scale);
    while b != 0 {
      (a, b) = (b, a % b);
    }
    Ok(Self {
      ticks: (ticks / a).try_into().map_err(|_| TimeError::Overflow)?,
      scale: (scale / a).try_into().map_err(|_| TimeError::Overflow)?,
    })
  }

  pub fn ticks(self) -> u64 {
    self.ticks
  }

  pub fn scale(self) -> u32 {
    self.scale
  }

  pub fn as_seconds(self) -> f64 {
    self.ticks as f64 / self.scale as f64
  }

  pub(crate) fn fraction(self, start: Self, end: Self) -> f64 {
    // Subtract using the exact common denominator before converting to
    // floats. Nearby key times can be far from the start of the recording.
    let (a, b, s) = self.common(start);
    let (c, d, u) = end.common(start);
    (a - b) as f64 / (c - d) as f64 * (u as f64 / s as f64)
  }

  fn common(self, other: Self) -> (u128, u128, u128) {
    (
      u128::from(self.ticks) * u128::from(other.scale),
      u128::from(other.ticks) * u128::from(self.scale),
      u128::from(self.scale) * u128::from(other.scale),
    )
  }

  pub fn plus(self, other: Self) -> Result<Self, TimeError> {
    let (a, b, s) = self.common(other);
    Self::reduced(a + b, s)
  }

  pub fn minus(self, other: Self) -> Result<Self, TimeError> {
    let (a, b, s) = self.common(other);
    Self::reduced(a.checked_sub(b).ok_or(TimeError::Negative)?, s)
  }

  pub fn times(self, factor: u64) -> Result<Self, TimeError> {
    self.portion(factor, 1)
  }

  pub fn portion(self, numerator: u64, denominator: u32) -> Result<Self, TimeError> {
    Self::reduced(
      u128::from(self.ticks) * u128::from(numerator),
      u128::from(self.scale) * u128::from(denominator),
    )
  }

  pub fn index_of(self, step: Self) -> Result<u64, TimeError> {
    let (a, b, _) = self.common(step);
    a.checked_div(b)
      .ok_or(TimeError::ZeroStep)?
      .try_into()
      .map_err(|_| TimeError::Overflow)
  }

  pub fn units_floor(self, units_per_second: u32) -> Result<u64, TimeError> {
    self.index_of(Self::new(1, units_per_second)?)
  }

  /// First sample at or after this instant. Use on both ends of half-open spans.
  pub fn units_ceil(self, units_per_second: u32) -> Result<u64, TimeError> {
    let (a, b, _) = self.common(Self::new(1, units_per_second)?);
    a.div_ceil(b).try_into().map_err(|_| TimeError::Overflow)
  }
}

impl Ord for Time {
  fn cmp(&self, other: &Self) -> Ordering {
    let (a, b, _) = self.common(*other);
    a.cmp(&b)
  }
}

impl PartialOrd for Time {
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}

impl fmt::Display for Time {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "{}/{}s", self.ticks, self.scale)
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
  pub start: Time,
  pub duration: Time,
}

impl Span {
  pub fn end(self) -> Result<Time, TimeError> {
    self.start.plus(self.duration)
  }

  pub fn local(self, time: Time) -> Result<Option<Time>, TimeError> {
    if time < self.start || time >= self.end()? {
      return Ok(None);
    }
    time.minus(self.start).map(Some)
  }
}
