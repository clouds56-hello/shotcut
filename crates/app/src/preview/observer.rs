//! Scheduling for Scene inspection. One pair is on screen while the
//! worker draws its replacement. The model holds the newest input, so
//! later mouse moves need neither a queue of their own nor a cancellation.
use super::{Model, Observer};
use std::time::{Duration, Instant};

/// The controls shared by both panes. Focus and motion bounds are
/// evaluated independently in the pictures for each side.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct ViewAngle {
  pub yaw: f64,
  pub pitch: f64,
  pub zoom: f64,
  pub spread: f32,
  pub include_camera: bool,
}

impl From<Observer> for ViewAngle {
  fn from(pose: Observer) -> Self {
    Self {
      yaw: pose.yaw,
      pitch: pose.pitch,
      zoom: pose.zoom,
      spread: pose.spread,
      include_camera: pose.include_camera,
    }
  }
}

impl ViewAngle {
  pub(super) fn requested(model: &Model) -> Option<Self> {
    model.observing().then(|| model.pose().into())
  }
}

// Wheel and socket input have no mouse-up. A short quiet period avoids
// rebuilding 400 ms of projections between successive changes. It never
// delays the current image or changes the user's resolution.
const QUIET: Duration = Duration::from_millis(120);

#[derive(Default)]
pub(super) struct Orbit {
  pub scheduled: Option<ViewAngle>,
  pub rendering: bool,
  last_move: Option<Instant>,
}

impl Orbit {
  pub fn schedule(&mut self, next: Option<ViewAngle>) -> bool {
    debug_assert!(!self.rendering);
    let changed = self.scheduled.is_some() && self.scheduled != next;
    self.scheduled = next;
    self.rendering = changed && next.is_some();
    if self.rendering {
      self.last_move = Some(Instant::now());
    }
    changed
  }

  pub fn active(&self) -> bool {
    self.rendering || self.last_move.is_some_and(|t| t.elapsed() < QUIET)
  }

  pub fn lookahead(&self, limit: u64) -> u64 {
    if self.rendering {
      0
    } else if self.active() {
      limit.min(1)
    } else {
      limit
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_the_next_playback_slot_is_needed_between_turns() {
    let mut orbit = Orbit::default();
    let mut angle = ViewAngle::from(Observer::default());
    assert!(!orbit.schedule(Some(angle)));
    assert_eq!(orbit.lookahead(10), 10);
    angle.yaw += 12.;
    assert!(orbit.schedule(Some(angle)));
    assert_eq!(orbit.lookahead(10), 0);
    orbit.rendering = false;
    assert!(!orbit.schedule(Some(angle)));
    assert_eq!(orbit.lookahead(10), 1);
    assert_eq!(orbit.lookahead(0), 0);
    orbit.last_move = Some(Instant::now() - QUIET);
    assert_eq!(orbit.lookahead(10), 10);
    assert!(!orbit.active());
  }
}
