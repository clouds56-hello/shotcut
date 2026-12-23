//! Sample the taking direction on the recording clock. At a crossing the
//! two nearest observations can be several analysis ticks apart. Only
//! real observations may set the direction, the tangents or a pick region.
use super::{FollowFrame, PanoramaTracking, TrackedPerson};
use crate::{Easing, Key, Time};

#[derive(Clone, Copy)]
struct Aim {
  at: Time,
  yaw: f64,
  pitch: f64,
}

fn turn(a: f64, b: f64) -> f64 {
  (b - a + 180.).rem_euclid(360.) - 180.
}

fn curve(points: [Option<Aim>; 4], at: Time, easing: Easing) -> (f64, f64) {
  // Unwrap just the neighbourhood used for the two monotone tangents.
  let key = Key {
    at,
    value: 0.,
    easing,
  };
  let (mut yaw, mut pitch) = ([key; 4], [key; 4]);
  let mut count = 0;
  for p in points.into_iter().flatten() {
    let value = if count == 0 {
      p.yaw
    } else {
      let previous = yaw[count - 1].value;
      previous + turn(previous, p.yaw)
    };
    yaw[count] = Key {
      at: p.at,
      value,
      easing,
    };
    pitch[count] = Key {
      at: p.at,
      value: p.pitch,
      easing,
    };
    count += 1;
  }
  let sample = |keys: &[Key]| Key::sample(&keys[..count], at).expect("two bounding keys");
  (sample(&yaw), sample(&pitch))
}

#[derive(Clone, Copy)]
struct Sighting {
  index: usize,
  at: Time,
  body: TrackedPerson,
}

fn turn_limit(seconds: f64) -> f64 {
  (95. * seconds).min(32.)
}

impl TrackedPerson {
  /// Check raw positions before fitting a confirmed subject across a
  /// short interruption. Previous camera paths can disagree at the cut.
  pub fn can_fit_gap(&self, next: &Self, missed: usize, seconds: f64) -> bool {
    self.visible
      && next.visible
      && (1..=2).contains(&missed)
      && seconds > 0.
      && seconds <= 0.65
      && turn(self.yaw, next.yaw).hypot(next.pitch - self.pitch) <= turn_limit(seconds)
  }

  /// Playback must also check the actual camera directions. An authored
  /// or independently fitted pair of endpoints could contain a jump.
  pub fn can_bridge_gap(&self, next: &Self, missed: usize, seconds: f64) -> bool {
    self.can_fit_gap(next, missed, seconds)
      && turn(self.aim_yaw, next.aim_yaw).hypot(next.aim_pitch - self.aim_pitch)
        <= turn_limit(seconds)
  }
}

impl Sighting {
  fn aim(self) -> Aim {
    Aim {
      at: self.at,
      yaw: self.body.aim_yaw,
      pitch: self.body.aim_pitch,
    }
  }

  fn connects(self, next: Self) -> bool {
    if next.index == self.index + 1 {
      return true;
    }
    self.body.can_bridge_gap(
      &next.body,
      next.index - self.index - 1,
      next.at.interval_seconds(self.at),
    )
  }
}

fn follow(track: &PanoramaTracking, next: usize, pose: &mut FollowFrame, a: Sighting) {
  let id = track.subject(a.body.id);
  let sighting = |index: usize| {
    let frame = track.frames.get(index)?;
    let body = *frame
      .people
      .iter()
      .find(|p| p.visible && track.subject(p.id) == id)?;
    Some(Sighting {
      index,
      at: frame.at,
      body,
    })
  };
  // At most two absent samples, even on a denser observation grid.
  let before = |i: usize| (i.saturating_sub(3)..i).rev().find_map(sighting);
  let after = |i: usize| (i..i + 3).find_map(sighting);
  let Some(b) = after(a.index + 1) else { return };
  if b.index < next || !a.connects(b) {
    return;
  }
  let gap = a.index + 1 < b.index;
  if !gap && track.easing == Easing::Linear {
    return;
  }
  let points = [
    before(a.index).filter(|p| p.connects(a)).map(Sighting::aim),
    Some(a.aim()),
    Some(b.aim()),
    after(b.index + 1)
      .filter(|p| b.connects(*p))
      .map(Sighting::aim),
  ];
  let (yaw, pitch) = curve(points, pose.at, track.easing);
  if let Some(p) = pose.people.iter_mut().find(|p| p.id == id) {
    (p.aim_yaw, p.aim_pitch) = (yaw, pitch);
  } else if gap {
    // A transient aim only. No box can be picked at a missing observation.
    pose.people.push(TrackedPerson {
      id,
      visible: false,
      aim_yaw: yaw,
      aim_pitch: pitch,
      ..a.body
    });
  }
}

pub(super) fn interpolate(track: &PanoramaTracking, next: usize, pose: &mut FollowFrame) {
  if next == track.frames.len() {
    return;
  }
  let between = track.frames[next - 1].at != pose.at;
  let curved = between && track.easing != Easing::Linear;
  if curved {
    let point = |index: usize| {
      track.frames.get(index).map(|f| Aim {
        at: f.at,
        yaw: f.yaw,
        pitch: f.pitch,
      })
    };
    let points = [
      next.checked_sub(2).and_then(point),
      point(next - 1),
      point(next),
      point(next + 1),
    ];
    (pose.yaw, pose.pitch) = curve(points, pose.at, track.easing);
  }
  // Only identities observed on the left can span this instant. A stored
  // release or another skier behind the same part of the image cannot.
  for index in next.saturating_sub(3)..next {
    let frame = &track.frames[index];
    if frame.at == pose.at {
      continue;
    }
    for &body in frame.people.iter().filter(|p| p.visible) {
      follow(
        track,
        next,
        pose,
        Sighting {
          index,
          at: frame.at,
          body,
        },
      );
    }
  }
}
