//! Plan the focal length on the recording clock. The output is an
//! ordinary monotone curve in log zoom. No playback state is involved.
use super::{FollowFrame, PanoramaFollow, PanoramaTracking, TrackedPerson, aim::Sighting};
use crate::{Easing, Key, Panorama, PanoramaCorrection, PanoramaZoom, Size, Time, ZoomResponse};
use std::{
  cell::RefCell,
  sync::{Arc, Weak},
};

// Work in log focal length so a push and the corresponding pull have
// the same speed. Time constants are in source seconds, independent of
// the sampling cadence and playback direction.
// Around 22.5% of the frame, allow roughly 20–25% before moving.
const BAND: f64 = 0.11;
const MEDIAN_RADIUS: f64 = 0.62;
const PUSH_LOOKAHEAD: f64 = 1.2;
const GAP_HOLD: f64 = 1.;
const GAP_FADE: f64 = 5.;
const EDGE: f64 = 0.72;

#[derive(Clone, Copy, PartialEq)]
struct Lens {
  follow: PanoramaFollow,
  roll: f64,
  aspect: f64,
  base: f64,
  correction: PanoramaCorrection,
  config: PanoramaZoom,
}

#[derive(Clone, Copy)]
struct Point {
  at: Time,
  // A long loss of a personal lock consumes no camera motion time.
  time: f64,
  target: f64,
  ceiling: f64,
}

fn tangent(fov: f64) -> f64 {
  (0.5 * fov.to_radians()).tan()
}

/// A single implausibly large box would survive the target median via
/// the edge constraint. Check scale against the same person's adjacent
/// sightings. Keep the measured center, identity and pick region intact.
fn scale_for_lens(track: &PanoramaTracking, index: usize, body: TrackedPerson) -> TrackedPerson {
  let [left, here, right] = [index.checked_sub(1), Some(index), Some(index + 1)]
    .map(|i| i.and_then(|i| track.frames.get(i)));
  let (Some(left), Some(here), Some(right)) = (left, here, right) else {
    return body;
  };
  if right.at.interval_seconds(left.at) > 0.65 {
    return body;
  }
  let id = track.subject(body.id);
  let same = |f: &FollowFrame| {
    f.people
      .iter()
      .copied()
      .find(|p| p.visible && track.subject(p.id) == id)
  };
  let (Some(a), Some(b)) = (same(left), same(right)) else {
    return body;
  };
  let t = here.at.fraction(left.at, right.at);
  let size = |raw: f64, first: f64, last: f64| {
    if raw > 2. * first.max(last) || raw < 0.5 * first.min(last) {
      first + t * (last - first)
    } else {
      raw
    }
  };
  TrackedPerson {
    width: size(body.width, a.width, b.width),
    height: size(body.height, a.height, b.height),
    ..body
  }
}

impl Lens {
  // The value that controls the size of objects at the center is the
  // inverse local magnification. The ordinary tangent works only for
  // perspective. Planning in screen space keeps the same speed and
  // tolerance through both ends of the automatic correction ramp.
  fn radius(self, tan: f64) -> f64 {
    let map = self.correction.at_tangent(tan);
    (1. + map.compression()) * map.half_width()
  }

  fn multiplier(self, value: f64) -> f64 {
    if self.correction == PanoramaCorrection::Perspective {
      return value.exp();
    }
    let target = self.radius(self.base) / value.exp();
    if self.correction == PanoramaCorrection::Auto
      && target <= tangent(PanoramaCorrection::START_FOV)
    {
      return self.base / target;
    }
    // Invert the same monotone map used by framing and the GPU.
    let mut lo = tangent(self.config.min_fov);
    let mut hi = tangent(self.config.max_fov);
    for _ in 0..44 {
      let mid = 0.5 * (lo + hi);
      if self.radius(mid) < target {
        lo = mid
      } else {
        hi = mid
      }
    }
    self.base / (0.5 * (lo + hi))
  }

  /// At a given Panini distance the projected size and safe margin are
  /// independent of the lens width. Only Auto between the joins needs
  /// a search. Transform each contour just once per observation.
  fn measure(self, p: &TrackedPerson, yaw: f64, pitch: f64) -> (f64, f64) {
    let view = Panorama::rotation(yaw, pitch, self.roll).inverse();
    let rays = p.contour().map(|[yaw, pitch]| {
      let r = Panorama::ray(view, yaw, pitch);
      (r, r.x.hypot(r.y))
    });
    if rays.iter().any(|(ray, _)| ray.x <= 1e-6) {
      let wide = self.radius(tangent(self.config.max_fov));
      return (wide, wide);
    }
    let demand = |d: f64| {
      let mut top = f64::INFINITY;
      let mut bottom = f64::NEG_INFINITY;
      let mut side = 0_f64;
      for (ray, horizontal) in &rays {
        let depth = ray.x + d * horizontal;
        let y = ray.z / depth * self.aspect;
        top = top.min(y);
        bottom = bottom.max(y);
        side = side.max(ray.y.abs() / depth);
      }
      let target = (bottom - top) * 0.5 / self.config.target_height;
      let edge = side.max(-top).max(bottom) / EDGE;
      [target * (1. + d), edge * (1. + d)]
    };
    let [size, edge] = match self.correction {
      PanoramaCorrection::Perspective => demand(0.),
      PanoramaCorrection::Panini(d) => demand(d),
      PanoramaCorrection::Auto => {
        let start = tangent(PanoramaCorrection::START_FOV);
        let end = tangent(PanoramaCorrection::FULL_FOV);
        let narrow = demand(0.);
        let fit = |i: usize| {
          if narrow[i] <= start {
            return narrow[i];
          }
          let wide = demand(PanoramaCorrection::MAX_AUTO)[i];
          if wide >= self.radius(end) {
            return wide;
          }
          let (mut lo, mut hi) = (start, end);
          for _ in 0..32 {
            let mid = (lo + hi) * 0.5;
            let map = self.correction.at_tangent(mid);
            let d = map.compression();
            if demand(d)[i] > map.half_width() * (1. + d) {
              lo = mid;
            } else {
              hi = mid;
            }
          }
          self.radius(hi)
        };
        [fit(0), fit(1)]
      }
    };
    (size, edge)
  }

  fn path(self, track: &PanoramaTracking) -> Vec<Key> {
    let mut points = Vec::with_capacity(track.frames.len());
    let mut last: Option<Sighting> = None;
    let mut time = 0.;
    let base = self.radius(self.base);
    let tight = (base / self.radius(tangent(self.config.min_fov))).ln();
    let wide = (base / self.radius(tangent(self.config.max_fov))).ln();
    // Leave the hold filter one band to work with at the stops. Clipping
    // its input at the stop would keep a receding person needlessly small.
    let demand = |radius: f64| (base / radius).ln().clamp(wide - BAND, tight + BAND);
    let mut blank = 0;
    for (index, f) in track.frames.iter().enumerate() {
      let measure =
        |body, yaw, pitch| self.measure(&scale_for_lens(track, index, body), yaw, pitch);
      let measured = match self.follow {
        PanoramaFollow::Person(id) => {
          let Some(&body) = f
            .people
            .iter()
            .find(|p| p.visible && track.subject(p.id) == id)
          else {
            continue;
          };
          let sighting = Sighting {
            index,
            at: f.at,
            body,
          };
          if let Some(prev) = last
            && prev.connects(sighting, track)
          {
            time += f.at.interval_seconds(prev.at);
          }
          last = Some(sighting);
          Some(measure(body, body.aim_yaw, body.aim_pitch))
        }
        PanoramaFollow::Ahead => {
          time = f.at.interval_seconds(track.span.start);
          f.leader
            .and_then(|id| f.people.iter().find(|p| p.visible && p.id == id))
            .map(|p| measure(*p, f.yaw, f.pitch))
        }
      };
      let (target, ceiling) = measured
        .map_or((0_f64.clamp(wide, tight), tight + BAND), |(size, edge)| {
          (demand(size), demand(edge).max(wide))
        });
      let point = Point {
        at: f.at,
        time,
        target,
        ceiling,
      };
      if measured.is_none() {
        blank += 1;
      } else if blank > 0 {
        fill_gap(&mut points, blank, Some(point));
        blank = 0;
      }
      points.push(point);
    }
    if blank > 0 {
      fill_gap(&mut points, blank, None);
    }
    plan(&points, wide, tight, self.config.response)
  }
}

// Let each reliable framing fade towards the normal field of view
// across empty terrain. This also prepares for a distant new leader
// before their first observation. A personal lock never takes this path.
fn fill_gap(points: &mut [Point], count: usize, next: Option<Point>) {
  let (prefix, gap) = points.split_at_mut(points.len() - count);
  let prev = prefix.last().copied();
  for p in gap {
    let extend = |q: Point| {
      let distance = (p.time - q.time).abs();
      let fade = ((distance - GAP_HOLD) / GAP_FADE).clamp(0., 1.);
      q.target + fade * (p.target - q.target)
    };
    p.target = match (prev, next) {
      (Some(a), Some(b)) => {
        let t = p.at.fraction(a.at, b.at);
        (1. - t) * extend(a) + t * extend(b)
      }
      (Some(q), None) | (None, Some(q)) => extend(q),
      (None, None) => p.target,
    };
  }
}

// A crouch or a fleeting foreground detection should not pull the lens
// away from its setting. Use elapsed time, including on sparse passes.
fn median(points: &[Point]) -> Vec<f64> {
  let mut window = Vec::new();
  points
    .iter()
    .map(|p| {
      let start = points.partition_point(|q| q.time < p.time - MEDIAN_RADIUS);
      let end = points.partition_point(|q| q.time <= p.time + MEDIAN_RADIUS);
      window.clear();
      window.extend(points[start..end].iter().map(|q| q.target));
      window.sort_unstable_by(f64::total_cmp);
      (window[(window.len() - 1) / 2] + window[window.len() / 2]) * 0.5
    })
    .collect()
}

// The largest speed-limited curve below all the supplied values.
// Forward and reverse passes let us widen before an approaching edge.
fn below(points: &[Point], values: &mut [f64], rate: f64) {
  for i in 1..values.len() {
    values[i] = values[i].min(values[i - 1] + rate * (points[i].time - points[i - 1].time));
  }
  for i in (1..values.len()).rev() {
    values[i - 1] = values[i - 1].min(values[i] + rate * (points[i].time - points[i - 1].time));
  }
}

fn hold(values: impl Iterator<Item = f64>) -> Vec<f64> {
  let mut held: Option<f64> = None;
  values
    .map(|v| {
      let z = held.unwrap_or(v).clamp(v - BAND, v + BAND);
      held = Some(z);
      z
    })
    .collect()
}

// A distant next leader can make the symmetric fit push in while the
// current rider is still approaching. Wait if that would exceed the
// height tolerance. Only delay a push, never force a zoom reversal.
fn defer_push(points: &[Point], target: &[f64], curve: &mut [f64], rate: f64) {
  let mut end = 1;
  for i in 1..points.len() {
    while end < points.len() && points[end].at.interval_seconds(points[i].at) <= PUSH_LOOKAHEAD {
      end += 1;
    }
    let limit = target[i..end].iter().copied().fold(f64::INFINITY, f64::min) + BAND;
    let last = curve[i - 1];
    let step = rate * (points[i].time - points[i - 1].time);
    curve[i] = curve[i].min(limit.clamp(last, last + step));
  }
}

// A faster response can chase small fluctuations on a close subject.
// Confirm a reversal only after crossing the full size tolerance. On
// each leg remove the extra pushes by widening towards a running
// minimum. This preserves the edge constraints and never steepens a step.
fn quiet_reversals(curve: &mut [f64]) {
  fn settle(leg: &mut [f64], rising: bool) {
    if rising {
      for i in (1..leg.len()).rev() {
        leg[i - 1] = leg[i - 1].min(leg[i]);
      }
    } else {
      for i in 1..leg.len() {
        leg[i] = leg[i].min(leg[i - 1]);
      }
    }
  }
  let (mut start, mut extreme) = (0, 0);
  let mut rising = false;
  for i in 1..curve.len() {
    let change = curve[i] - curve[extreme];
    let advance = if rising { change } else { -change };
    if advance >= 0. {
      extreme = i;
    } else if advance <= -2. * BAND {
      settle(&mut curve[start..=extreme], rising);
      rising = !rising;
      start = extreme;
      extreme = i;
    }
  }
  settle(&mut curve[start..=extreme], rising);
  settle(&mut curve[extreme..], !rising);
}

fn plan(points: &[Point], lower: f64, upper: f64, response: ZoomResponse) -> Vec<Key> {
  if points.is_empty() {
    return vec![];
  }
  // A close pass can change apparent height several times over in a
  // few seconds. Use the same median and size tolerance for both lenses.
  let (rate, sigma) = match response {
    ZoomResponse::Smooth => (0.20, 0.76),
    ZoomResponse::Quick => (0.40, 0.48),
  };
  let target = median(points);
  let mut wide = target.clone();
  let mut tight: Vec<_> = target.iter().map(|v| -v).collect();
  below(points, &mut wide, rate);
  below(points, &mut tight, rate);
  // Balance anticipation and lag. Framing safety takes precedence over
  // the ideal size, even at a crossing between two different leaders.
  for ((w, t), p) in wide.iter_mut().zip(tight).zip(points) {
    *w = ((*w - t) * 0.5).min(p.ceiling);
  }
  below(points, &mut wide, rate);
  let mut curve = hold(wide.iter().copied());
  let backward = hold(wide.iter().rev().copied());
  for ((z, b), p) in curve.iter_mut().zip(backward.into_iter().rev()).zip(points) {
    *z = ((*z + b) * 0.5).min(p.ceiling).clamp(lower, upper);
  }
  below(points, &mut curve, rate);
  defer_push(points, &target, &mut curve, rate);
  if response == ZoomResponse::Quick {
    quiet_reversals(&mut curve);
  }
  rounded(points, &curve, sigma)
}

/// Smooth a linearly interpolated curve on a uniform clock. Fixed taps
/// prevent dense clusters of observations from biasing the result.
fn rounded(points: &[Point], curve: &[f64], sigma: f64) -> Vec<Key> {
  let sample = |t: f64| {
    let i = points.partition_point(|p| p.time <= t);
    if i == 0 || i == points.len() {
      return curve[i.saturating_sub(1)];
    }
    let a = points[i - 1].time;
    let w = (t - a) / (points[i].time - a);
    curve[i - 1] + w * (curve[i] - curve[i - 1])
  };
  let taps: [_; 25] = std::array::from_fn(|i| {
    let x = (i as f64 - 12.) * 0.25;
    (x * sigma, (-0.5 * x * x).exp())
  });
  let sum: f64 = taps.iter().map(|(_, w)| w).sum();
  points
    .iter()
    .map(|p| {
      let value = taps
        .iter()
        .map(|(dt, w)| w * sample(p.time + dt))
        .sum::<f64>()
        / sum;
      Key {
        at: p.at,
        value,
        easing: Easing::Monotone,
      }
    })
    .collect()
}

/// A few simultaneous views cover the taking camera, an override and a
/// comparison. Keep only weak references to each immutable observation
/// buffer. Editing it with Arc::make_mut also invalidates the weak key.
struct Path {
  frames: Weak<[FollowFrame]>,
  subjects: Vec<Vec<u32>>,
  lens: Lens,
  keys: Vec<Key>,
}

thread_local! {
  static PATHS: RefCell<Vec<Path>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn sample(
  track: &PanoramaTracking,
  at: Time,
  view: Panorama,
  roll: f64,
  gate: Size,
  config: PanoramaZoom,
) -> Option<f64> {
  if !config.valid() || gate.width == 0 || gate.height == 0 {
    return None;
  }
  let lens = Lens {
    follow: view.follow?,
    correction: view.correction(),
    roll,
    aspect: f64::from(gate.width) / f64::from(gate.height),
    base: tangent(view.horizontal_fov),
    config,
  };
  PATHS.with_borrow_mut(|paths| {
    let frames = Arc::downgrade(&track.frames);
    paths.retain(|path| path.frames.strong_count() > 0);
    let position = paths
      .iter()
      .position(|p| p.frames.ptr_eq(&frames) && p.lens == lens && p.subjects == track.subjects);
    let path = match position {
      Some(i) => paths.remove(i),
      None => Path {
        frames,
        subjects: track.subjects.clone(),
        lens,
        keys: lens.path(track),
      },
    };
    let result = Key::sample(&path.keys, at).map(|v| lens.multiplier(v));
    if paths.len() == 6 {
      paths.remove(0);
    }
    paths.push(path);
    result
  })
}
