//! Cache the lens path once per shot. Placement, playback and timeline
//! magnification never change the local curve or its shared vertical scale.
use super::*;
use review_core::{Cut, Motion, Project};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Default)]
pub struct CameraTrack {
  pub count: usize,
  /// Number of placements supported by a direct clip framing.
  pub suggested: usize,
  pub originals: usize,
  pub strips: Vec<CameraStrip>,
  pub range: Option<[f64; 2]>,
  by_shot: BTreeMap<Id, Arc<CameraCurve>>,
}

pub struct CameraStrip {
  pub index: usize,
  pub curve: Arc<CameraCurve>,
}

pub struct CameraCurve {
  pub keys: Arc<[Time]>,
  pub points: Vec<ZoomPoint>,
}

#[derive(Clone, Copy, Debug)]
pub struct ZoomPoint {
  pub at: Time,
  pub zoom: f64,
}

impl CameraCurve {
  fn new(project: &Project, id: &Id) -> Self {
    let keys = CameraTrack::times(project, id);
    let mut points = Vec::new();
    if let Ok(shot) = project.shot(id) {
      let sample = |at| project.camera_zoom_at(shot, at).ok();
      let mut stops = keys.to_vec();
      stops.extend([Time::ZERO, shot.duration]);
      if matches!(shot.motion, Some(Motion::Input { .. })) {
        // A hold can end between two camera keys.
        stops.extend(shot.time_map.0.iter().map(|k| k.at));
      }
      stops.sort_unstable();
      stops.dedup();
      for (i, &at) in stops.iter().enumerate() {
        if i > 0 && shot.motion.is_some() {
          sample_interval(&mut points, stops[i - 1], at, sample);
        }
        if let Some(zoom) = sample(at) {
          points.push(ZoomPoint { at, zoom });
        }
      }
    }
    Self { keys, points }
  }

  pub fn key_zoom(&self, at: Time) -> Option<f64> {
    let i = self.points.partition_point(|p| p.at <= at);
    self
      .points
      .get(i.checked_sub(1)?)
      .filter(|p| p.at == at)
      .map(|p| p.zoom)
  }
}

/// Only the drawing is sampled. Keys and the playhead always use an exact
/// camera evaluation. Include the left limit so a held key ends vertically.
fn sample_interval(
  points: &mut Vec<ZoomPoint>,
  start: Time,
  end: Time,
  sample: impl Fn(Time) -> Option<f64>,
) {
  let Ok(delta) = end.sample_since(start) else {
    return;
  };
  let Some(first) = points.last().copied() else {
    return;
  };
  // Use a bounded clock for interior drawing samples. Resolved camera
  // keys can already have a denominator close to the clock limit.
  let Ok(ticks) = delta.units_floor(1_000_000_000) else {
    return;
  };
  if ticks < 2 {
    return;
  }
  let mut prev = first;
  let mut flat = true;
  for i in 1..=12 {
    let offset = if i == 12 {
      ticks - 1
    } else {
      (u128::from(ticks) * i / 12) as u64
    };
    let Ok(at) = Time::new(offset, 1_000_000_000).and_then(|dt| start.sample_plus(dt)) else {
      continue;
    };
    if at <= prev.at || at >= end {
      continue;
    }
    let Some(zoom) = sample(at) else { continue };
    if (zoom - prev.zoom).abs() > 1e-8 {
      if flat && prev.at > first.at {
        points.push(prev);
      }
      points.push(ZoomPoint { at, zoom });
      flat = false;
    } else {
      flat = true;
    }
    prev = ZoomPoint { at, zoom };
  }
  if flat && prev.at > first.at && sample(end).is_some_and(|z| (z - prev.zoom).abs() > 1e-8) {
    points.push(prev);
  }
}

impl CameraTrack {
  pub fn build(project: &Project, cuts: &[Cut]) -> Self {
    let mut track = Self::default();
    for (index, cut) in cuts.iter().enumerate() {
      track.originals += usize::from(project.shot_original(&cut.shot).is_some());
      track.suggested += usize::from(project.shot_has_suggestion(&cut.shot));
      let curve = track.by_shot.entry(cut.shot.clone()).or_insert_with(|| {
        let curve = CameraCurve::new(project, &cut.shot);
        for point in &curve.points {
          let range = track.range.get_or_insert([point.zoom; 2]);
          range[0] = range[0].min(point.zoom);
          range[1] = range[1].max(point.zoom);
        }
        Arc::new(curve)
      });
      track.count += curve.keys.len();
      track.strips.push(CameraStrip {
        index,
        curve: curve.clone(),
      });
    }
    track
  }

  pub fn visible(&self) -> bool {
    self.count > 0
      || self
        .range
        .is_some_and(|limits| limits.iter().any(|v| (v - 1.).abs() > 1e-8))
  }

  /// Keep one scale for every shot, including both sides of a join.
  pub fn y(&self, zoom: f64, height: f32) -> f32 {
    let [lo, hi] = self.range.unwrap_or([zoom; 2]);
    let span = (hi - lo).max(0.10);
    let offset = (0.5 * (hi + lo) - zoom) / span;
    height * 0.5 + (height - 10.) * offset.clamp(-0.5, 0.5) as f32
  }

  fn times(project: &Project, id: &Id) -> Arc<[Time]> {
    project
      .camera_keys(id)
      .unwrap_or_default()
      .into_iter()
      .map(|key| key.at)
      .collect()
  }

  pub fn keys(&self, project: &Project, id: &Id) -> Arc<[Time]> {
    self
      .by_shot
      .get(id)
      .map(|curve| curve.keys.clone())
      .unwrap_or_else(|| Self::times(project, id))
  }
}

impl Model {
  pub fn timeline_camera(&self) -> Option<&Cut> {
    if self.reference_only() {
      self
        .sequence_project()
        .cut_at(self.sequence.as_ref()?, self.at)
        .ok()
    } else {
      self.inspected_cut()
    }
  }

  pub fn camera_zoom(&self) -> Option<f64> {
    let cut = self.timeline_camera()?;
    let project = self.sequence_project();
    let shot = project.shot(&cut.shot).ok()?;
    let local = self.at.sample_since(cut.span.start).ok()?;
    project.camera_zoom_at(shot, local).ok()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_step_stays_flat_until_the_next_zoom_key() {
    let first = ZoomPoint {
      at: Time::ZERO,
      zoom: 1.25,
    };
    let end = Time::seconds(4);
    let mut points = vec![first];
    sample_interval(&mut points, first.at, end, |at| {
      Some(if at < end { first.zoom } else { 1.8 })
    });
    assert_eq!(points.len(), 2);
    assert_eq!(points[1].zoom, first.zoom);
    assert!(points[1].at < end);
    assert!(end.minus(points[1].at).unwrap() < Time::millis(1));
  }

  #[test]
  fn curved_intervals_keep_fine_input_clocks_and_a_common_scale() {
    let start = Time::new(1_000_000_001, 3_528_000_000).unwrap();
    let end = start.plus(Time::seconds(2)).unwrap();
    let mut points = vec![ZoomPoint {
      at: start,
      zoom: 1.,
    }];
    sample_interval(&mut points, start, end, |at| {
      let t = at.sample_since(start).ok()?.as_seconds() / 2.;
      Some(1. + t * t)
    });
    assert!(
      points
        .windows(2)
        .all(|p| p[0].at < p[1].at && p[0].zoom < p[1].zoom)
    );
    assert!(points.iter().any(|p| (p.zoom - 1.25).abs() < 1e-7));
    let track = CameraTrack {
      range: Some([1., 2.]),
      ..Default::default()
    };
    assert!(track.visible());
    for h in [28., 34.] {
      assert_eq!(track.y(1.5, h), h * 0.5);
      assert!(track.y(1., h) > track.y(1.25, h));
      assert!(track.y(1.25, h) > track.y(2., h));
    }
    assert!(!CameraTrack::default().visible());
  }
}
