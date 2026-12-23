//! A tracking pass belongs to the original recording, in its locked frame
//! of reference. Bounds are for picking. Aim includes camera damping and
//! can differ from the center of the bounds, especially in a turn.
mod aim;
use crate::{
  Camera, Content, Easing, Error, Horizon, Id, MediaKind, Projection, Span, Time, invalid,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanoramaFollow {
  Ahead,
  Person(u32),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanoramaTracking {
  pub span: Span,
  /// Easing applies to the taking directions only. Bounds stay on the
  /// observation clock for hit testing and never ease through a detection.
  #[serde(default, skip_serializing_if = "linear")]
  pub easing: Easing,
  pub frames: Arc<[FollowFrame]>,
}
fn linear(value: &Easing) -> bool {
  *value == Easing::Linear
}

impl PartialEq for PanoramaTracking {
  fn eq(&self, other: &Self) -> bool {
    self.span == other.span
      && self.easing == other.easing
      && (Arc::ptr_eq(&self.frames, &other.frames) || self.frames == other.frames)
  }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowFrame {
  pub at: Time,
  /// Level camera bearing relative to the start of the recording.
  pub heading: f64,
  /// Framing when following the run, even between subjects.
  pub yaw: f64,
  pub pitch: f64,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub leader: Option<u32>,
  pub people: Vec<TrackedPerson>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackedPerson {
  /// Local to one analysis, independent of draw order.
  pub id: u32,
  pub yaw: f64,
  pub pitch: f64,
  pub width: f64,
  pub height: f64,
  pub aim_yaw: f64,
  pub aim_pitch: f64,
  /// The approach and release of a camera move are not pickable.
  pub visible: bool,
}

impl MediaKind {
  pub fn panorama_tracking(&self) -> Option<&PanoramaTracking> {
    match self {
      Self::Panorama { tracking, .. } => tracking.as_ref(),
      _ => None,
    }
  }
}

impl PanoramaTracking {
  pub(crate) fn validate(&self, id: &Id, duration: Time) -> Result<(), Error> {
    let end = self.span.end()?;
    if end > duration || self.frames.first().is_none_or(|f| f.at != self.span.start) {
      return Err(invalid(
        id,
        "panorama tracking needs samples beginning at the selected source range",
      ));
    }
    let mut last = None;
    let yaw = |y: f64| y.abs() <= 1e7;
    let pitch = |p: f64| p.abs() <= 90.;
    for f in self.frames.iter() {
      if f.at >= end
        || last.is_some_and(|at| at >= f.at)
        || !yaw(f.heading)
        || !yaw(f.yaw)
        || !pitch(f.pitch)
        || f
          .leader
          .is_some_and(|id| !f.people.iter().any(|p| p.id == id && p.visible))
      {
        return Err(invalid(
          id,
          "invalid panorama tracking time, direction or leading person",
        ));
      }
      last = Some(f.at);
      let mut seen = std::collections::BTreeSet::new();
      for p in &f.people {
        if p.id == 0
          || !seen.insert(p.id)
          || !yaw(p.yaw)
          || !pitch(p.pitch)
          || !yaw(p.aim_yaw)
          || !pitch(p.aim_pitch)
          || !(0.001..=180.).contains(&p.width)
          || !(0.001..=180.).contains(&p.height)
        {
          return Err(invalid(
            id,
            "invalid or repeated person in panorama tracking",
          ));
        }
      }
    }
    Ok(())
  }

  pub fn supports(&self, follow: PanoramaFollow) -> bool {
    match follow {
      PanoramaFollow::Ahead => true,
      PanoramaFollow::Person(id) => self
        .frames
        .iter()
        .any(|f| f.people.iter().any(|p| p.id == id && p.visible)),
    }
  }

  /// Sample on the original clock. No playback history or decoder state is
  /// needed to seek, reverse, compare two trims or render out of order.
  pub fn sample(&self, at: Time) -> Option<FollowFrame> {
    if at < self.span.start || at >= self.span.end().ok()? {
      return None;
    }
    let next = self.frames.partition_point(|f| f.at <= at);
    let a = self.frames.get(next.checked_sub(1)?)?;
    if let Some(b) = self.frames.get(next)
      && a.at != at
    {
      let t = at.sample_since(a.at).ok()?.as_seconds() / b.at.sample_since(a.at).ok()?.as_seconds();
      let mut pose = a.between(b, at, t);
      if !linear(&self.easing) {
        aim::interpolate(self, next, &mut pose);
      }
      return Some(pose);
    }
    Some(FollowFrame { at, ..a.clone() })
  }
}

impl FollowFrame {
  fn between(&self, other: &Self, at: Time, t: f64) -> Self {
    let (near, far, w) = if t < 0.5 {
      (self, other, t)
    } else {
      (other, self, 1. - t)
    };
    let lerp = |a: f64, b: f64| a + w * (b - a);
    let turn = |a: f64, b: f64| a + w * ((b - a + 180.).rem_euclid(360.) - 180.);
    let mut people = near.people.clone();
    for a in &mut people {
      if let Some(b) = far.people.iter().find(|p| p.id == a.id) {
        a.yaw = turn(a.yaw, b.yaw);
        a.pitch = lerp(a.pitch, b.pitch);
        a.width = lerp(a.width, b.width);
        a.height = lerp(a.height, b.height);
        a.aim_yaw = turn(a.aim_yaw, b.aim_yaw);
        a.aim_pitch = lerp(a.aim_pitch, b.aim_pitch);
      }
    }
    Self {
      at,
      people,
      leader: near.leader,
      heading: turn(near.heading, far.heading),
      yaw: turn(near.yaw, far.yaw),
      pitch: lerp(near.pitch, far.pitch),
    }
  }
}

impl Content {
  pub fn panorama_frame(&self) -> Option<&FollowFrame> {
    match self {
      Self::Panorama { tracking, .. } => tracking.as_deref(),
      _ => None,
    }
  }
}

impl Camera {
  pub fn with_follow(mut self, follow: Option<PanoramaFollow>) -> Self {
    if let Projection::Panorama(ref mut lens) = self.projection {
      lens.follow = follow;
      if follow.is_some() {
        lens.horizon = Horizon::Locked;
      }
    }
    self
  }

  /// Free inspection and authored turns stay manual. A chosen subject
  /// releases to the forward path when its own track has ended.
  pub fn resolve_follow(mut self, frame: Option<&FollowFrame>) -> Self {
    if let Some(follow) = self.panorama().and_then(|v| v.follow) {
      if let Some(f) = frame {
        let person = match follow {
          PanoramaFollow::Ahead => None,
          PanoramaFollow::Person(id) => f.people.iter().find(|p| p.id == id),
        };
        (self.yaw, self.pitch) = person.map_or((f.yaw, f.pitch), |p| (p.aim_yaw, p.aim_pitch));
      } else if let Projection::Panorama(ref mut lens) = self.projection {
        lens.horizon = Horizon::Level;
        lens.follow = None;
        self.yaw = 0.;
        self.pitch = 0.;
      }
    }
    self
  }
}
