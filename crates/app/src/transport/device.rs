//! The device is authoritative. A late notification may cover part of an
//! already scheduled block. Never extend beyond that block, synthesize a
//! final sample or predict before the sink is demonstrably advancing.
use super::{Reading, SAMPLE_RATE};
use std::time::{Duration, Instant};

const HORIZON: Duration = Duration::from_millis(100);

#[derive(Clone, Copy)]
struct Point {
  sample: u64,
  measured: Instant,
  queued: u64,
  advancing: bool,
}

impl Point {
  fn upper(self) -> u64 {
    if !self.advancing {
      return self.sample;
    }
    let limit = (HORIZON.as_micros() * u128::from(SAMPLE_RATE) / 1_000_000) as u64;
    self
      .sample
      .saturating_add(self.queued.saturating_sub(1).min(limit))
  }

  fn value(self, now: Instant) -> u64 {
    let elapsed = now.saturating_duration_since(self.measured).min(HORIZON);
    let delta = elapsed.as_nanos() * u128::from(SAMPLE_RATE) / 1_000_000_000;
    self.sample.saturating_add(delta as u64).min(self.upper())
  }
}

#[derive(Default)]
pub(super) struct Device {
  point: Option<Point>,
  /// A late reading can trail an estimate by a few samples. Hold that
  /// position until the actual stream catches up. Never play in reverse.
  last: u64,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Timing {
  pub updates: u32,
  pub gap: Duration,
  pub delivery: Duration,
  pub age: Duration,
  pub projected: u64,
}

impl Device {
  /// Only actual progress or a confirmed stopped sink resets the watchdog.
  pub fn observe(&mut self, r: &Reading, timing: &mut Timing, now: Instant) -> bool {
    let progress = r.buffering || self.point.is_none_or(|p| r.at > p.sample);
    timing.updates = timing.updates.saturating_add(1);
    timing.delivery = timing
      .delivery
      .max(now.saturating_duration_since(r.measured));
    let mut advancing = false;
    if let Some(prior) = self.point {
      timing.gap = timing
        .gap
        .max(r.measured.saturating_duration_since(prior.measured));
      advancing = r.measured > prior.measured && r.at > prior.sample;
    }
    self.point = (!r.buffering).then_some(Point {
      sample: r.at,
      measured: r.measured,
      queued: r.queued,
      advancing,
    });
    self.last = self.last.max(r.at);
    progress
  }

  pub fn position(&mut self, timing: &mut Timing, now: Instant) -> Option<u64> {
    let point = self.point?;
    timing.age = now.saturating_duration_since(point.measured);
    let predicted = point.value(now);
    timing.projected = predicted.saturating_sub(point.sample);
    self.last = self.last.max(predicted);
    Some(self.last)
  }

  pub fn deadline(&self, sample: u64) -> Option<Instant> {
    let point = self.point?;
    if sample <= self.last || sample > point.upper() {
      return None;
    }
    let delta = sample.checked_sub(point.sample)?;
    let ns = (delta * 1_000_000_000).div_ceil(u64::from(SAMPLE_RATE));
    point.measured.checked_add(Duration::from_nanos(ns))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  fn reading(at: u64, queued: u64, measured: Instant) -> Reading {
    Reading {
      measured,
      at,
      queued,
      peak: 0.,
      levels: [0.; 2],
      rebuffers: 0,
      buffering: false,
    }
  }

  #[test]
  fn a_late_pulse_can_only_cover_scheduled_audio_after_forward_progress() {
    let mut clock = Device::default();
    let mut timing = Timing::default();
    let start = Instant::now();
    let ms = |n| start + Duration::from_millis(n);
    let sample = |n: u64| n * 48;
    assert_eq!(clock.position(&mut timing, ms(0)), None);
    clock.observe(&reading(0, 24000, start), &mut timing, ms(3));
    assert_eq!(clock.position(&mut timing, ms(5)), Some(0));
    assert!(clock.deadline(1).is_none());
    clock.observe(&reading(sample(6), 24000, ms(6)), &mut timing, ms(8));
    assert_eq!(clock.deadline(sample(40)), Some(ms(40)));
    assert_eq!(clock.position(&mut timing, ms(80)), Some(sample(80)));
    assert_eq!(timing.updates, 2);
    assert_eq!(timing.delivery, Duration::from_millis(3));
    assert_eq!(timing.gap, Duration::from_millis(6));
    assert_eq!(timing.age, Duration::from_millis(74));
    assert_eq!(timing.projected, sample(74));
    assert!(clock.deadline(sample(107)).is_none());
    assert_eq!(clock.position(&mut timing, ms(800)), Some(sample(106)));
    clock.observe(
      &reading(sample(801), sample(10), ms(801)),
      &mut timing,
      ms(805),
    );
    assert_eq!(clock.position(&mut timing, ms(900)), Some(sample(811) - 1));
    assert!(clock.deadline(sample(811)).is_none());
    let mut empty = reading(sample(811), 0, ms(901));
    empty.buffering = true;
    clock.observe(&empty, &mut timing, ms(901));
    assert_eq!(clock.position(&mut timing, ms(1600)), None);
    clock.observe(
      &reading(sample(811), 12000, ms(1600)),
      &mut timing,
      ms(1602),
    );
    assert_eq!(clock.position(&mut timing, ms(1690)), Some(sample(811)));
  }

  #[test]
  fn a_stalled_device_holds_its_place_until_real_samples_return() {
    let mut clock = Device::default();
    let mut timing = Timing::default();
    let start = Instant::now();
    let ms = |n| start + Duration::from_millis(n);
    for (t, at) in [(0, 3600), (5, 3840)] {
      clock.observe(&reading(at, 14400, ms(t)), &mut timing, ms(t));
    }
    let shown = clock.position(&mut timing, ms(8));
    assert_eq!(shown, Some(3984));
    clock.observe(&reading(3840, 14400, ms(11)), &mut timing, ms(11));
    assert_eq!(clock.position(&mut timing, ms(83)), shown);
    assert!(clock.deadline(4000).is_none());
    clock.observe(&reading(4000, 14400, ms(84)), &mut timing, ms(84));
    assert_eq!(clock.position(&mut timing, ms(90)), Some(4288));
    clock.observe(&reading(4290, 0, ms(91)), &mut timing, ms(93));
    assert_eq!(clock.position(&mut timing, ms(150)), Some(4290));
    assert!(clock.deadline(4291).is_none());
  }
}
