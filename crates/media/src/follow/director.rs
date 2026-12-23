//! Choose an automatic subject. A selected-person camera bypasses this
//! decision entirely, even when the skier travels behind the mount.
use super::{delta, framing::smooth};
use review_core::{FollowFrame, TrackedPerson};
use std::collections::BTreeMap;

#[derive(Default)]
struct Presence {
  count: usize,
  last: usize,
}

/// Prefer a sustained subject down the run. A close rider beside the
/// mount and brief passers-by should not win merely by filling the frame.
pub(super) fn select(frames: &mut [FollowFrame], step: f64) {
  // Reanalyzing travel may reuse observations with sparse local IDs.
  let mut tracks = BTreeMap::<u32, Presence>::new();
  for (i, frame) in frames.iter().enumerate() {
    for p in frame.people.iter().filter(|p| p.visible) {
      let entry = tracks.entry(p.id).or_default();
      entry.count += 1;
      entry.last = i;
    }
  }
  // Reject alternating pole shake before estimating the run. Reflect a
  // neighbor at either end so a first or last swing has no extra weight.
  let bearings: Vec<_> = frames
    .iter()
    .enumerate()
    .map(|(i, f)| {
      let before = i.checked_sub(1).and_then(|j| frames.get(j));
      let after = frames.get(i + 1);
      let a = before.or(after).unwrap_or(f).heading;
      let b = after.or(before).unwrap_or(f).heading;
      (a + 2. * f.heading + b) * 0.25
    })
    .collect();
  let heading = smooth(&bearings, step, 0.82);
  let mut leader = None;
  let mut challenger = None;
  let mut pending = 0.;
  let mut previous_yaw = None;
  // Only a subject first acquired down the run gets this protection.
  // The last such bearing is fixed in world space while the mount turns.
  let mut last_forward = None;
  const ACQUIRE: f64 = 58.;
  const RETAIN: f64 = 79.;
  let total = frames.len();
  for (i, f) in frames.iter_mut().enumerate() {
    let forward = f.travel_yaw.unwrap_or(heading[i]);
    let moving = f.travel_yaw.is_some();
    let score = |p: &TrackedPerson| {
      if !p.visible {
        return f64::NEG_INFINITY;
      }
      let t = &tracks[&p.id];
      let keep = Some(p.id) == leader;
      let mount = delta(forward, p.aim_yaw).abs();
      let offset = if !moving
        && keep
        && let Some(forward) = last_forward
      {
        // A pole can point all the way back without the skier moving.
        // A skier passing behind us still leaves the retention cone.
        mount.min(ACQUIRE + delta(forward, p.aim_yaw).abs())
      } else {
        mount
      };
      let angle_limit = match (moving, keep) {
        (true, true) => 49.,
        (true, false) => 36.,
        (false, true) => RETAIN,
        (false, false) => ACQUIRE,
      };
      if offset > angle_limit
        || p.height > if keep { 48. } else { 37. }
        || p.height < 2.5
        || p.pitch.abs() > 36.
        || (t.count < 4 && tracks.len() > 1)
        || (moving && !keep && (t.last - i) as f64 * step < 0.6 && i + 3 < total)
      {
        return f64::NEG_INFINITY;
      }
      let time = t.count as f64 * step;
      let remaining = (t.last - i) as f64 * step;
      let change = previous_yaw.map_or(0., |yaw| (delta(yaw, p.aim_yaw).abs() / 42.).min(1.));
      let centrality = if moving { offset / 39. } else { offset / 57. };
      1. - centrality - (p.height / 12.).ln().abs() * 0.37 - (p.pitch + 9.).abs() * 0.011
        + time.min(4.) * 0.14
        + remaining.min(2.) * 0.1
        + if keep { 0.64 } else { -change }
    };
    let best = f
      .people
      .iter()
      .map(|p| (p.id, score(p)))
      .filter(|(_, s)| *s > 0.)
      .max_by(|a, b| a.1.total_cmp(&b.1))
      .map(|(id, _)| id);
    let held = f
      .people
      .iter()
      .any(|p| Some(p.id) == leader && score(p).is_finite());
    if best != challenger {
      challenger = best;
      pending = 0.;
    }
    pending += step;
    if !held || pending >= 0.85 {
      leader = best;
    }
    f.leader = leader;
    if let Some(person) = f.people.iter().find(|p| Some(p.id) == leader) {
      // Avoid panning after someone being overtaken at the side.
      f.yaw = if moving {
        forward + delta(forward, person.aim_yaw).clamp(-32., 32.)
      } else {
        person.yaw
      };
      previous_yaw = Some(person.aim_yaw);
      if delta(heading[i], person.aim_yaw).abs() <= ACQUIRE {
        last_forward = previous_yaw;
      }
      f.pitch = 0.88 * person.pitch - 1.5;
    } else {
      f.yaw = forward;
      previous_yaw = None;
      last_forward = None;
      f.pitch = -10.;
    }
  }
}
