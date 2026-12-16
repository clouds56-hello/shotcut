//! Count pictures actually handed to the monitor. Decoded frames in the
//! queue and extra repaints of the same picture do not advance this meter.
use crate::render::FPS;
use serde::Serialize;
use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

pub(super) const LATE_MS: u64 = 140;
const WINDOW: Duration = Duration::from_secs(1);
const UPDATE: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Status {
  #[default]
  Measuring,
  OnTime,
  Slow,
  Stalled,
}

#[derive(Default)]
pub(super) struct Cadence {
  recent: VecDeque<Instant>,
  last_ms: Option<u64>,
  published: Option<Instant>,
  last_delay: Option<Instant>,
  pub fps: Option<u64>,
  pub status: Status,
  pub presented: u64,
  pub skipped: u64,
  pub longest_gap_ms: u64,
  pub gap_after_ms: Option<u64>,
  pub stalls: u64,
}

impl Cadence {
  pub fn state(&self) -> serde_json::Value {
    serde_json::json!({
      "status":self.status, "fps":self.fps, "target_fps":FPS,
      "presented":self.presented, "skipped":self.skipped, "stalls":self.stalls,
      "longest_gap_ms":self.longest_gap_ms, "gap_after_ms":self.gap_after_ms,
    })
  }

  // Keep the wall clock independent of audio resyncs, timeline seeks inside
  // a loop, held source frames and the two simultaneous images in A/B.
  pub fn present(&mut self, now: Instant, time_ms: u64, skipped: u64) {
    if let Some(&previous) = self.recent.back() {
      let gap_ms = now.duration_since(previous).as_millis() as u64;
      if gap_ms > self.longest_gap_ms {
        self.longest_gap_ms = gap_ms;
        self.gap_after_ms = self.last_ms;
      }
      if gap_ms > LATE_MS {
        self.stalls += 1;
        self.last_delay = Some(now);
      }
    }
    if skipped > 0 {
      self.last_delay = Some(now);
    }
    self.skipped += skipped;
    self.presented += 1;
    self.last_ms = Some(time_ms);
    self.recent.push_back(now);
    self.refresh(now);
  }

  /// Refresh even if the decoder stops sending pictures. A blocked queue
  /// should not leave a green, full-speed reading on the last visible frame.
  pub fn refresh(&mut self, now: Instant) -> bool {
    let Some(&last) = self.recent.back() else {
      return false;
    };
    let stalled = now.duration_since(last).as_millis() > LATE_MS as u128;
    let slow = self
      .last_delay
      .is_some_and(|t| now.duration_since(t) < WINDOW);
    if stalled == (self.status == Status::Stalled)
      && !(self.status == Status::OnTime && slow)
      && self
        .published
        .is_some_and(|t| now.duration_since(t) < UPDATE)
    {
      return false;
    }
    self.published = Some(now);
    // Include one sample on or before the window edge. N pictures span N-1
    // intervals. Using the first picture as the origin excludes startup.
    let end = if stalled { now } else { last };
    while self
      .recent
      .get(1)
      .is_some_and(|t| end.duration_since(*t) >= WINDOW)
    {
      self.recent.pop_front();
    }
    let elapsed = end.duration_since(self.recent[0]);
    // A late poll followed by an early poll can briefly fit 31 pictures
    // into a second. Effective playback cannot exceed the output grid at 1x.
    let fps = (elapsed >= WINDOW / 2).then(|| {
      let rate = (self.recent.len() - 1) as f64 / elapsed.as_secs_f64();
      (rate.round() as u64).min(FPS)
    });
    let status = if stalled {
      Status::Stalled
    } else if slow || fps.is_some_and(|n| n + 1 < FPS) {
      Status::Slow
    } else if fps.is_some() {
      Status::OnTime
    } else {
      Status::Measuring
    };
    let changed = self.fps != fps || self.status != status;
    self.fps = fps;
    self.status = status;
    changed
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn playback_rate_uses_presentations_across_repeats_and_limits_history() {
    let start = Instant::now();
    let mut meter = Cadence::default();
    assert!(!meter.refresh(start));
    for frame in 0..=300 {
      let t = frame * 1000 / FPS;
      meter.present(start + Duration::from_millis(t), t % 800, 0);
      if frame == 5 {
        assert_eq!(meter.status, Status::Measuring);
        assert_eq!(meter.fps, None);
      }
    }
    assert_eq!(meter.fps, Some(FPS));
    assert_eq!(meter.status, Status::OnTime);
    assert_eq!(meter.presented, 301);
    assert!(meter.recent.len() < 40);
    assert_eq!(meter.longest_gap_ms, 34);
    assert_eq!(meter.stalls, 0);
  }

  #[test]
  fn catching_up_after_poll_jitter_does_not_exceed_the_output_rate() {
    let mut meter = Cadence::default();
    let start = Instant::now();
    for n in 0..=16 {
      let time_ms = n * 1000 / FPS;
      let jitter = if n == 0 { 12 } else { 0 };
      meter.present(start + Duration::from_millis(time_ms + jitter), time_ms, 0);
    }
    assert_eq!(meter.fps, Some(FPS));
    assert_eq!(meter.status, Status::OnTime);
  }

  #[test]
  fn an_empty_queue_reports_a_stall_without_another_picture_and_recovers() {
    let mut meter = Cadence::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    for n in 0..=30 {
      meter.present(at(n * 1000 / 30), 500 + n * 1000 / 30, 0);
    }
    assert_eq!(meter.status, Status::OnTime);
    assert!(!meter.refresh(at(1139)));
    assert!(meter.refresh(at(1141)));
    assert_eq!(meter.status, Status::Stalled);
    assert!(meter.refresh(at(2100)));
    assert_eq!(meter.fps, Some(0));
    meter.present(at(2120), 1533, 0);
    assert_eq!(meter.status, Status::Slow);
    assert_eq!(meter.stalls, 1);
    assert_eq!(meter.longest_gap_ms, 1120);
    assert_eq!(meter.gap_after_ms, Some(1500));
    for n in 1..=45 {
      meter.present(at(2120 + n * 1000 / 30), 1533 + n * 1000 / 30, 0);
    }
    assert_eq!(meter.status, Status::OnTime);
    assert_eq!(meter.fps, Some(30));
    meter.present(at(3720), 3133, 2);
    assert_eq!(meter.status, Status::Slow);
    assert_eq!(meter.skipped, 2);
    assert_eq!(meter.stalls, 1);
    assert_eq!(meter.presented, 78);
  }
}
