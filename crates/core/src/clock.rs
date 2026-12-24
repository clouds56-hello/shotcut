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
#[serde(
  deny_unknown_fields,
  expecting = "a time with nonnegative integer ticks and a positive integer scale"
)]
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

/// Shared precision limit for interpolated samples. The clock is divisible
/// by microseconds and 44.1, 48, 90 and 192 kHz. Authored clocks stay exact.
pub(crate) const SAMPLE_GRID: u32 = 3_528_000_000;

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

  /// Subtract as integers first, even when the absolute times would
  /// round to the same floating point number.
  pub(crate) fn interval_seconds(self, start: Self) -> f64 {
    let (a, b, scale) = self.common(start);
    (a - b) as f64 / scale as f64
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

  // Sampled times sometimes combine unrelated clocks with an interpolated
  // value. Preserve every representable result. Round a picture backward
  // and a search boundary forward only if the reduced fraction won't fit.
  fn sampled(n: u128, d: u128, up: bool) -> Result<Self, TimeError> {
    match Self::reduced(n, d) {
      Err(TimeError::Overflow) => {
        let grid = u128::from(SAMPLE_GRID);
        let sub = (n % d) * grid;
        let partial = if up { sub.div_ceil(d) } else { sub / d };
        // The integral part of a sum of two clocks fits in 65 bits.
        Self::reduced(n / d * grid + partial, grid)
      }
      value => value,
    }
  }

  /// Add two clocks during picture evaluation. Use `plus` for stored times.
  pub fn sample_plus(self, other: Self) -> Result<Self, TimeError> {
    let (a, b, s) = self.common(other);
    Self::sampled(a + b, s, false)
  }

  pub fn sample_since(self, start: Self) -> Result<Self, TimeError> {
    let (a, b, s) = self.common(start);
    Self::sampled(a.checked_sub(b).ok_or(TimeError::Negative)?, s, false)
  }

  pub fn boundary_plus(self, offset: Self) -> Result<Self, TimeError> {
    let (a, b, s) = self.common(offset);
    Self::sampled(a + b, s, true)
  }

  pub fn boundary_since(self, start: Self) -> Result<Self, TimeError> {
    let (a, b, s) = self.common(start);
    Self::sampled(a.checked_sub(b).ok_or(TimeError::Negative)?, s, true)
  }

  pub fn times(self, factor: u64) -> Result<Self, TimeError> {
    self.portion(factor, 1)
  }

  /// Exact product of this duration and a rational fraction of two clocks.
  /// Cancel before multiplying to avoid overflow on long recordings.
  pub(crate) fn scaled_by(self, part: Self, total: Self) -> Result<Self, TimeError> {
    if total == Self::ZERO {
      return Err(TimeError::ZeroScale);
    }
    if part == total {
      return Ok(self);
    }
    if self == total {
      return Ok(part);
    }
    let mut numerator = [self.ticks, part.ticks, u64::from(total.scale)];
    let mut denominator = [u64::from(self.scale), u64::from(part.scale), total.ticks];
    for n in &mut numerator {
      for d in &mut denominator {
        let (mut a, mut b) = (*n, *d);
        while b != 0 {
          (a, b) = (b, a % b);
        }
        *n /= a;
        *d /= a;
      }
    }
    let product = |values: [u64; 3]| {
      values
        .into_iter()
        .try_fold(1u64, |x, y| x.checked_mul(y).ok_or(TimeError::Overflow))
    };
    Self::new(
      product(numerator)?,
      product(denominator)?
        .try_into()
        .map_err(|_| TimeError::Overflow)?,
    )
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

  /// Index of the first sample at or after this instant. Use on both
  /// ends of a half-open span, including grids such as 1001/30000 s.
  pub fn index_ceil(self, step: Self) -> Result<u64, TimeError> {
    let (a, b, _) = self.common(step);
    if b == 0 {
      return Err(TimeError::ZeroStep);
    }
    a.div_ceil(b).try_into().map_err(|_| TimeError::Overflow)
  }

  /// Pick a central sample on this frame grid inside [start, end).
  /// A subframe interval may have no grid point. Fall back to an
  /// interior sample without rounding into the next placement.
  pub fn middle_frame(self, start: Self, end: Self) -> Self {
    if start >= end {
      return start;
    }
    let middle = end
      .sample_since(start)
      .and_then(|span| span.portion(1, 2))
      .and_then(|half| start.sample_plus(half))
      .ok()
      .filter(|t| *t >= start && *t < end)
      .unwrap_or(start);
    let on_grid = middle
      .index_of(self)
      .and_then(|n| self.times(n))
      .and_then(|t| if t < start { t.plus(self) } else { Ok(t) });
    on_grid
      .ok()
      .filter(|t| *t >= start && *t < end)
      .unwrap_or(middle)
  }

  pub fn units_floor(self, units_per_second: u32) -> Result<u64, TimeError> {
    self.index_of(Self::new(1, units_per_second)?)
  }

  /// First sample at or after this instant. Use on both ends of half-open spans.
  pub fn units_ceil(self, units_per_second: u32) -> Result<u64, TimeError> {
    self.index_ceil(Self::new(1, units_per_second)?)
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
    time.sample_since(self.start).map(Some)
  }
}
