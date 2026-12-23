//! Choose an automatic subject. A selected-person camera bypasses this
//! decision entirely, even when the skier travels behind the mount.
use super::{delta, framing::smooth};
use review_core::{FollowFrame, PanoramaTracking, TrackedPerson};
use std::collections::BTreeMap;

#[derive(Default)]
struct Presence {
  count: usize,
  last: usize,
}

const KEEP_AHEAD: f64 = 49.;
const MIN_FOLLOW_SECONDS: f64 = 1.;

/// Score a continuous stretch in front of the moving camera. Ignore a
/// short pass across the centre when enough of the run is known. Losing
/// the ground estimate or reaching the end does not imply a turn away.
fn outlook(
  future: &[FollowFrame],
  step: f64,
  subject: u32,
  identify: impl Fn(u32) -> u32,
  keeping: bool,
) -> Option<f64> {
  let mut score = 0.;
  let mut last = 0.;
  let mut missed = 0;
  for (index, frame) in future.iter().enumerate() {
    let seconds = (index + 1) as f64 * step;
    if seconds > 2.4 + 0.5 * step {
      break;
    }
    let Some(bearing) = frame.travel_yaw else {
      break;
    };
    let next = frame
      .people
      .iter()
      .find(|q| q.visible && identify(q.id) == subject);
    if let Some(p) = next
      && delta(bearing, p.aim_yaw).abs() <= KEEP_AHEAD
      && (2.0..=48.).contains(&p.height)
      && p.pitch.abs() <= 36.
    {
      let angle = delta(bearing, p.aim_yaw).abs();
      score += (0.18 - 0.003 * angle) * step;
      last = seconds;
      missed = 0;
    } else {
      missed += 1;
      if next.is_some() || missed > 2 || seconds - last > 0.65 {
        if !keeping && last + 0.5 * step < MIN_FOLLOW_SECONDS {
          return None;
        }
        break;
      }
    }
  }
  Some(score)
}

/// Prefer a sustained subject down the run. A close rider beside the
/// mount and brief passers-by should not win merely by filling the frame.
pub(super) fn select(frames: &mut [FollowFrame], step: f64, prior: Option<&PanoramaTracking>) {
  // Reanalyzing travel may reuse observations with sparse local IDs.
  let identity = |id: u32| prior.map_or(id, |p| p.subject(id));
  let mut tracks = BTreeMap::<u32, Presence>::new();
  for (i, frame) in frames.iter().enumerate() {
    for p in frame.people.iter().filter(|p| p.visible) {
      let entry = tracks.entry(identity(p.id)).or_default();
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
  // Only a subject first acquired down the run gets this protection.
  // The last such bearing is fixed in world space while the mount turns.
  let mut last_forward = None;
  let mut last_seen: Option<(usize, TrackedPerson)> = None;
  const ACQUIRE: f64 = 58.;
  const RETAIN: f64 = 79.;
  let total = frames.len();
  for i in 0..total {
    let (f, remaining) = frames[i..].split_first_mut().unwrap();
    let forward = f.travel_yaw.unwrap_or(heading[i]);
    let moving = f.travel_yaw.is_some();
    // A crossing can briefly cover the leader. Keep the decision if
    // the same person is about to reappear on course. Leave this frame
    // without a leader so neither the picker nor the saved pass sees
    // an invented box. The camera fit handles the short interval.
    if let (Some(chosen), Some((last, body))) = (leader, last_seen)
      && !f
        .people
        .iter()
        .any(|p| p.visible && identity(p.id) == chosen)
      && remaining.iter().take(2).enumerate().find_map(|(n, next)| {
        let j = i + n + 1;
        let q = next
          .people
          .iter()
          .find(|q| q.visible && identity(q.id) == chosen)?;
        let guide = next.travel_yaw.unwrap_or(heading[j]);
        Some(
          body.can_bridge_gap(q, j - last - 1, (j - last) as f64 * step)
            && delta(guide, q.aim_yaw).abs() <= KEEP_AHEAD,
        )
      }) == Some(true)
    {
      f.leader = None;
      f.yaw = forward;
      f.pitch = -10.;
      continue;
    }
    let score = |p: &TrackedPerson| {
      if !p.visible {
        return f64::NEG_INFINITY;
      }
      let subject = identity(p.id);
      let t = &tracks[&subject];
      let keep = Some(subject) == leader;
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
        (true, true) => KEEP_AHEAD,
        (true, false) => 36.,
        (false, true) => RETAIN,
        (false, false) => ACQUIRE,
      };
      if offset > angle_limit
        || p.height > if keep { 48. } else { 37. }
        || p.height < if keep { 2. } else { 2.5 }
        || p.pitch.abs() > 36.
        || (t.count < 4 && tracks.len() > 1)
        || (moving && !keep && (t.last - i) as f64 * step < 0.6 && i + 3 < total)
      {
        return f64::NEG_INFINITY;
      }
      let time = t.count as f64 * step;
      let support = if moving {
        let Some(value) = outlook(remaining, step, subject, identity, keep) else {
          return f64::NEG_INFINITY;
        };
        value
      } else {
        ((t.last - i) as f64 * step).min(2.) * 0.1
      };
      let change = last_seen.map_or(0., |(_, prev)| {
        (delta(prev.aim_yaw, p.aim_yaw).abs() / 42.).min(1.)
      });
      let centrality = if moving { offset / 39. } else { offset / 57. };
      1. - centrality - (p.height / 12.).ln().abs() * 0.37 - (p.pitch + 9.).abs() * 0.011
        + time.min(4.) * 0.14
        + support
        + if keep { 0.64 } else { -change }
    };
    let mut held = false;
    let best = f
      .people
      .iter()
      .map(|p| {
        let id = identity(p.id);
        let value = score(p);
        held |= Some(id) == leader && value.is_finite();
        (id, value)
      })
      .filter(|(_, s)| *s > 0.)
      .max_by(|a, b| a.1.total_cmp(&b.1))
      .map(|(id, _)| id);
    if best != challenger {
      challenger = best;
      pending = 0.;
    }
    pending += step;
    if !held || pending >= 0.85 {
      leader = best;
    }
    let active = f
      .people
      .iter()
      .find(|p| p.visible && Some(identity(p.id)) == leader);
    f.leader = active.map(|p| p.id);
    if let Some(person) = active {
      // Avoid panning after someone being overtaken at the side.
      f.yaw = if moving {
        forward + delta(forward, person.aim_yaw).clamp(-32., 32.)
      } else {
        person.yaw
      };
      last_seen = Some((i, *person));
      if delta(heading[i], person.aim_yaw).abs() <= ACQUIRE {
        last_forward = Some(person.aim_yaw);
      }
      f.pitch = 0.88 * person.pitch - 1.5;
    } else {
      f.yaw = forward;
      last_seen = None;
      last_forward = None;
      f.pitch = -10.;
    }
  }
}
