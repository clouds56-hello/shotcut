//! Build an offline, seekable camera move. Use both sides of a turn to
//! damp pole shake without the trailing delay of a playback-time filter.
use super::{
  Observation,
  associate::{Track, link},
  delta,
};
use review_core::{FollowFrame, PanoramaTracking, Span, TrackedPerson};

pub(super) fn smooth(values: &[f64], step: f64, seconds: f64) -> Vec<f64> {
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
pub(super) fn path(mut raw: Vec<f64>, step: f64, rate: f64, seconds: f64) -> Vec<f64> {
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

/// Use the same fit for fresh detections and reviewed connections. The
/// original angular bounds remain independent of the taking direction.
pub(super) fn fit_person(bodies: &mut [TrackedPerson], step: f64) {
  let mut yaw = Vec::with_capacity(bodies.len());
  let mut pitch = Vec::with_capacity(bodies.len());
  let mut steep = Vec::with_capacity(bodies.len());
  for p in bodies.iter() {
    let last = yaw.last().copied().unwrap_or(p.yaw);
    yaw.push(last + delta(last, p.yaw));
    // Near the lens an entire body may not fit in the shot. Move the
    // anchor toward the upper torso before damping to leave headroom.
    let lift = ((p.height - 28.) * 0.31).clamp(0., p.height * 0.18);
    pitch.push((p.pitch + lift).min(90.));
    // Near a pole of the sphere a small change in position turns into
    // a large change in azimuth, seen mostly as a roll of the picture.
    steep.push(((p.pitch.abs() - 42.) / 20.).clamp(0., 1.));
  }
  let overhead = steep.iter().any(|&w| w > 0.).then(|| {
    (
      smooth(&steep, step, 0.4),
      path(yaw.clone(), step, 58., 0.54),
    )
  });
  let yaw = path(yaw, step, 95., 0.28);
  let pitch = path(pitch, step, 45., 0.36);
  for (i, p) in bodies.iter_mut().enumerate() {
    p.aim_yaw = overhead
      .as_ref()
      .map_or(yaw[i], |(w, slow)| yaw[i] + w[i] * (slow[i] - yaw[i]));
    p.aim_pitch = pitch[i].clamp(-90., 90.);
  }
}

/// Fit at a fixed cadence. Fill missing positions only in the local
/// smoothing buffer so the two ends of a gap share a tangent. The caller
/// decides which positions correspond to usable observations.
pub(super) fn fitted(
  samples: impl IntoIterator<Item = (usize, TrackedPerson)>,
  step: f64,
) -> Vec<TrackedPerson> {
  let mut bodies = Vec::new();
  let mut previous: Option<(usize, TrackedPerson)> = None;
  for (index, b) in samples {
    if let Some((start, a)) = previous {
      for i in start + 1..index {
        let t = (i - start) as f64 / (index - start) as f64;
        let mix = |x: f64, y: f64| x + t * (y - x);
        bodies.push(TrackedPerson {
          yaw: a.yaw + t * delta(a.yaw, b.yaw),
          pitch: mix(a.pitch, b.pitch),
          width: mix(a.width, b.width),
          height: mix(a.height, b.height),
          visible: false,
          ..a
        });
      }
    }
    bodies.push(b);
    previous = Some((index, b));
  }
  fit_person(&mut bodies, step);
  bodies
}

fn bounds(track: &Track, id: u32, step: f64, frames: &mut [FollowFrame]) {
  let first = track.hits[0].index;
  let samples = track.hits.iter().map(|hit| {
    let b = hit.body;
    (
      hit.index,
      TrackedPerson {
        id,
        visible: true,
        yaw: b.yaw,
        pitch: b.pitch,
        width: b.width,
        height: b.height,
        aim_yaw: b.yaw,
        aim_pitch: b.pitch,
      },
    )
  });
  for (i, p) in fitted(samples, step).into_iter().enumerate() {
    frames[first + i].people.push(p);
  }
}

/// Keep unobstructed interpolated bounds. When an actual detection
/// covers that position, the prediction must not steal the click.
fn remove_hidden_predictions(frame: &mut FollowFrame) {
  if frame.people.iter().all(|p| p.visible) {
    return;
  }
  let seen: Vec<_> = frame.people.iter().filter(|p| p.visible).copied().collect();
  frame.people.retain_mut(|p| {
    if p.visible {
      return true;
    }
    if seen.iter().any(|other| {
      other.height >= p.height * 0.9
        && delta(other.yaw, p.yaw).abs() <= other.width * 0.50
        && (other.pitch - p.pitch).abs() <= other.height * 0.50
    }) {
      return false;
    }
    p.visible = true;
    true
  });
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

pub(super) fn people(samples: &[Observation], step: f64) -> Vec<FollowFrame> {
  let tracks = link(samples);
  let mut frames: Vec<_> = samples
    .iter()
    .map(|s| FollowFrame {
      at: s.at,
      heading: s.heading,
      travel_yaw: None,
      yaw: s.heading,
      pitch: -10.,
      leader: None,
      people: vec![],
    })
    .collect();
  for (i, t) in tracks.iter().enumerate() {
    bounds(t, (i + 1) as u32, step, &mut frames);
  }
  for frame in &mut frames {
    remove_hidden_predictions(frame);
  }
  frames
}

pub(super) fn rounded(x: f64) -> f64 {
  (x * 1000.).round() / 1000.
}

pub(super) fn direct(
  span: Span,
  mut frames: Vec<FollowFrame>,
  step: f64,
  measurements: &[Option<super::travel::Motion>],
  previous: Option<&PanoramaTracking>,
) -> PanoramaTracking {
  let bearings = super::travel::bearings(measurements, step);
  for (frame, bearing) in frames.iter_mut().zip(bearings) {
    frame.travel_yaw = bearing;
  }
  super::director::select(&mut frames, step, previous);
  frame_run(&mut frames, step);

  // A millidegree is well below a source pixel. Keep the saved pass compact.
  let round = rounded;
  for f in &mut frames {
    f.yaw = round(f.yaw);
    f.pitch = round(f.pitch);
    f.travel_yaw = f.travel_yaw.map(round);
    // A direction update may reuse higher precision measurements. Even
    // subpixel changes would release a compatible monitor selection.
    if previous.is_some() {
      continue;
    }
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
    easing: previous.map_or(review_core::Easing::Monotone, |p| p.easing),
    subjects: previous.map(|p| p.subjects.clone()).unwrap_or_default(),
    frames: frames.into(),
  }
}
