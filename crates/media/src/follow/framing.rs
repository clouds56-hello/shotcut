//! Build an offline, seekable camera move. Use both sides of a turn to
//! damp pole shake without the trailing delay of a playback-time filter.
use super::{
  Observation,
  associate::{Track, link},
  delta,
};
use review_core::{FollowFrame, PanoramaTracking, Span, TrackedPerson};

fn ease(t: f64) -> f64 {
  let x = t.clamp(0., 1.);
  x * x * (3. - 2. * x)
}

fn smooth(values: &[f64], step: f64, seconds: f64) -> Vec<f64> {
  let range = ((3. * seconds / step).ceil() as usize).min(values.len());
  let weights: Vec<_> = (0..=range)
    .map(|i| (-0.5 * (i as f64 * step / seconds).powi(2)).exp())
    .collect();
  (0..values.len())
    .map(|i| {
      let (mut sum, mut w) = (0., 0.);
      for j in i.saturating_sub(range)..=(i + range).min(values.len() - 1) {
        let k = weights[i.abs_diff(j)];
        sum += values[j] * k;
        w += k;
      }
      sum / w
    })
    .collect()
}

/// Limit rates from both directions before rounding the change of velocity.
/// Yaw must already be continuous through the rear seam.
fn path(mut raw: Vec<f64>, step: f64, rate: f64, seconds: f64) -> Vec<f64> {
  let max = rate * step;
  let mut back = raw.clone();
  for i in 1..raw.len() {
    raw[i] = raw[i].clamp(raw[i - 1] - max, raw[i - 1] + max);
    let j = raw.len() - i - 1;
    back[j] = back[j].clamp(back[j + 1] - max, back[j + 1] + max);
  }
  for (a, b) in raw.iter_mut().zip(back) {
    *a = (*a + b) * 0.5;
  }
  smooth(&raw, step, seconds)
}

fn bounds(track: &Track, id: u32, step: f64, frames: &mut [FollowFrame]) {
  let hits = &track.hits;
  let first = hits[0].index;
  let last = hits[hits.len() - 1].index;
  let mut bodies = Vec::with_capacity(last - first + 1);
  for pair in hits.windows(2) {
    let (a, b) = (pair[0], pair[1]);
    for frame in &frames[a.index..b.index] {
      let start = frames[a.index].at.as_seconds();
      let t = (frame.at.as_seconds() - start) / (frames[b.index].at.as_seconds() - start);
      let mix = |a: f64, b: f64| a + (b - a) * t;
      bodies.push(TrackedPerson {
        id,
        visible: true,
        yaw: mix(a.body.yaw, b.body.yaw),
        pitch: mix(a.body.pitch, b.body.pitch),
        width: mix(a.body.width, b.body.width),
        height: mix(a.body.height, b.body.height),
        aim_yaw: 0.,
        aim_pitch: 0.,
      });
    }
  }
  let b = hits[hits.len() - 1].body;
  bodies.push(TrackedPerson {
    id,
    visible: true,
    yaw: b.yaw,
    pitch: b.pitch,
    width: b.width,
    height: b.height,
    aim_yaw: 0.,
    aim_pitch: 0.,
  });
  let yaw = path(bodies.iter().map(|p| p.yaw).collect(), step, 95., 0.28);
  let pitch = path(bodies.iter().map(|p| p.pitch).collect(), step, 45., 0.36);
  for (i, mut p) in bodies.into_iter().enumerate() {
    p.aim_yaw = yaw[i];
    p.aim_pitch = pitch[i];
    frames[first + i].people.push(p);
  }
}

/// Prefer a sustained subject down the run. A close rider beside the
/// mount and brief passers-by should not win merely by filling the frame.
fn select(frames: &mut [FollowFrame], tracks: &[Track], step: f64) {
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
  for (i, f) in frames.iter_mut().enumerate() {
    let score = |p: &TrackedPerson| {
      let t = &tracks[p.id as usize - 1];
      let keep = Some(p.id) == leader;
      let mount = delta(heading[i], p.aim_yaw).abs();
      let offset = if keep && let Some(forward) = last_forward {
        // A pole can point all the way back without the skier moving.
        // A skier passing behind us still leaves the retention cone.
        mount.min(ACQUIRE + delta(forward, p.aim_yaw).abs())
      } else {
        mount
      };
      if offset > if keep { RETAIN } else { ACQUIRE }
        || p.height > if keep { 48. } else { 37. }
        || p.height < 2.5
        || p.pitch.abs() > 36.
        || (t.hits.len() < 4 && tracks.len() > 1)
      {
        return f64::NEG_INFINITY;
      }
      let time = t.hits.len() as f64 * step;
      let remaining = (t.hits[t.hits.len() - 1].index - i) as f64 * step;
      let change = previous_yaw.map_or(0., |yaw| (delta(yaw, p.aim_yaw).abs() / 42.).min(1.));
      1. - offset / 57. - (p.height / 12.).ln().abs() * 0.37 - (p.pitch + 9.).abs() * 0.011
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
      f.yaw = person.yaw;
      previous_yaw = Some(person.aim_yaw);
      if delta(heading[i], person.aim_yaw).abs() <= ACQUIRE {
        last_forward = previous_yaw;
      }
      f.pitch = 0.88 * person.pitch - 1.5;
    } else {
      f.yaw = heading[i];
      previous_yaw = None;
      last_forward = None;
      f.pitch = -10.;
    }
  }
}

fn frame_run(frames: &mut [FollowFrame], step: f64) {
  let mut last = None;
  for i in 0..frames.len() {
    if frames[i].leader.is_none() {
      continue;
    }
    if let Some(j) = last {
      let prev: &FollowFrame = &frames[j];
      let yaw = prev.yaw;
      let pitch = prev.pitch;
      let dy = delta(yaw, frames[i].yaw);
      let dp = frames[i].pitch - pitch;
      if (i - j) as f64 * step <= 2.6 && dy.abs() <= 85. {
        for (n, f) in frames[j + 1..i].iter_mut().enumerate() {
          let w = (n + 1) as f64 / (i - j) as f64;
          f.yaw = yaw + dy * w;
          f.pitch = pitch + dp * w;
        }
      }
    }
    last = Some(i);
  }
  for i in 1..frames.len() {
    let a = frames[i - 1].yaw;
    frames[i].yaw = a + delta(a, frames[i].yaw);
  }
  let yaw = path(frames.iter().map(|f| f.yaw).collect(), step, 54., 0.47);
  let pitch = path(frames.iter().map(|f| f.pitch).collect(), step, 18., 0.58);
  for (i, f) in frames.iter_mut().enumerate() {
    f.yaw = yaw[i];
    f.pitch = pitch[i];
  }
}

/// Release to the automatic move without exposing a stale pick target
/// or jumping directly to a different person on the first missing sample.
fn release(frames: &mut [FollowFrame], index: usize, id: u32, direction: isize, step: f64) {
  let start = &frames[index];
  let mut p = *start
    .people
    .iter()
    .find(|p| p.id == id)
    .expect("track endpoint");
  let (yaw, pitch) = (p.aim_yaw, p.aim_pitch);
  let duration = (delta(start.yaw, yaw).abs() / 64.).clamp(0.85, 2.7);
  p.visible = false;
  let mut prev = yaw;
  for n in 1..=(duration / step).ceil() as usize {
    let Some(i) = index.checked_add_signed(direction * n as isize) else {
      break;
    };
    let Some(f) = frames.get_mut(i) else { break };
    let weight = ease(n as f64 * step / duration);
    prev += delta(prev, f.yaw);
    p.aim_yaw = yaw + (prev - yaw) * weight;
    p.aim_pitch = pitch + (f.pitch - pitch) * weight;
    f.people.push(p);
  }
}

pub(super) fn solve(span: Span, samples: &[Observation], step: f64) -> PanoramaTracking {
  let tracks = link(samples);
  let mut frames: Vec<_> = samples
    .iter()
    .map(|s| FollowFrame {
      at: s.at,
      heading: s.heading,
      yaw: s.heading,
      pitch: -10.,
      leader: None,
      people: vec![],
    })
    .collect();
  for (i, t) in tracks.iter().enumerate() {
    bounds(t, (i + 1) as u32, step, &mut frames);
  }
  select(&mut frames, &tracks, step);
  frame_run(&mut frames, step);
  for (i, t) in tracks.iter().enumerate() {
    let id = (i + 1) as u32;
    release(&mut frames, t.hits[0].index, id, -1, step);
    release(&mut frames, t.hits[t.hits.len() - 1].index, id, 1, step);
  }
  // A millidegree is well below a source pixel. Keep the saved pass compact.
  let round = |x: f64| (x * 1000.).round() / 1000.;
  for f in &mut frames {
    f.yaw = round(f.yaw);
    f.pitch = round(f.pitch);
    f.heading = round(f.heading);
    for p in &mut f.people {
      p.yaw = round(p.yaw);
      p.pitch = round(p.pitch);
      p.width = round(p.width);
      p.height = round(p.height);
      p.aim_yaw = round(p.aim_yaw);
      p.aim_pitch = round(p.aim_pitch);
    }
  }
  PanoramaTracking {
    span,
    easing: review_core::Easing::Monotone,
    frames: frames.into(),
  }
}
