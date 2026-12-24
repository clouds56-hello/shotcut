//! The camera and lens rows share horizontal placement geometry. Each
//! physical quantity uses its own vertical scale across cuts and joins.
use super::*;
use review_core::{Cut, Motion, Project, Shot};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Default)]
pub struct CameraTrack {
  /// Number of placements supported by a direct clip framing.
  pub suggested: usize,
  pub originals: usize,
  pub zoom: CurveTrack,
  pub optics: LensReview,
}

#[derive(Default)]
pub struct CurveTrack {
  pub count: usize,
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
  pub points: Vec<CurvePoint>,
}

#[derive(Clone, Copy, Debug)]
pub struct CurvePoint {
  pub at: Time,
  pub value: f64,
}

impl CameraCurve {
  pub(super) fn sample(
    shot: &Shot,
    keys: Arc<[Time]>,
    sample: impl Fn(Time) -> Option<f64>,
  ) -> Self {
    let mut points = Vec::new();
    let mut stops = keys.to_vec();
    stops.extend([Time::ZERO, shot.duration]);
    let auto_zoom = shot
      .camera
      .panorama()
      .is_some_and(|p| p.auto_zoom.is_some());
    if auto_zoom {
      // The lens can change without a single authored key. Sample about
      // five times per input second, bounded even for a long recording.
      // Keep these drawing stops out of the editable key list.
      let extent = shot.time_map.extent(shot.duration);
      let sections = (extent.as_seconds() / 2.4).ceil().clamp(1., 80.) as u32;
      for i in 1..sections {
        if let Ok(t) = extent.portion(u64::from(i), sections)
          && let Ok(Some(at)) = shot.time_map.first_at(t)
        {
          stops.push(at);
        }
      }
    }
    if auto_zoom || matches!(shot.motion, Some(Motion::Input { .. })) {
      // A hold can end between two camera keys.
      stops.extend(shot.time_map.0.iter().map(|k| k.at));
    }
    stops.sort_unstable();
    stops.dedup();
    let sample = |at: Time| {
      // The recording can end exactly here. Do not draw a jump back to
      // the untracked camera on the excluded boundary.
      let sample_at = if auto_zoom && at == shot.duration {
        at.sample_since(Time::new(1, 1_000_000_000).ok()?)
          .unwrap_or(Time::ZERO)
      } else {
        at
      };
      sample(sample_at)
    };
    for (i, &at) in stops.iter().enumerate() {
      if i > 0 && (shot.motion.is_some() || auto_zoom) {
        sample_interval(&mut points, stops[i - 1], at, sample);
      }
      if let Some(value) = sample(at) {
        points.push(CurvePoint { at, value });
      }
    }
    Self { keys, points }
  }

  pub fn key_value(&self, at: Time) -> Option<f64> {
    let i = self.points.partition_point(|p| p.at <= at);
    self
      .points
      .get(i.checked_sub(1)?)
      .filter(|p| p.at == at)
      .map(|p| p.value)
  }
}

/// Only the drawing is sampled. Keys and the playhead always use an exact
/// camera evaluation. Include the left limit so a held key ends vertically.
fn sample_interval(
  points: &mut Vec<CurvePoint>,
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
    let Some(value) = sample(at) else { continue };
    if (value - prev.value).abs() > 1e-8 {
      if flat && prev.at > first.at {
        points.push(prev);
      }
      points.push(CurvePoint { at, value });
      flat = false;
    } else {
      flat = true;
    }
    prev = CurvePoint { at, value };
  }
  if flat && prev.at > first.at && sample(end).is_some_and(|z| (z - prev.value).abs() > 1e-8) {
    points.push(prev);
  }
}

impl CurveTrack {
  pub(super) fn add(
    &mut self,
    index: usize,
    shot: &Id,
    build: impl FnOnce() -> Result<CameraCurve>,
  ) -> Result<()> {
    let curve = match self.by_shot.entry(shot.clone()) {
      std::collections::btree_map::Entry::Occupied(existing) => existing.into_mut(),
      std::collections::btree_map::Entry::Vacant(slot) => {
        let curve = build()?;
        for point in &curve.points {
          let range = self.range.get_or_insert([point.value; 2]);
          range[0] = range[0].min(point.value);
          range[1] = range[1].max(point.value);
        }
        slot.insert(Arc::new(curve))
      }
    };
    self.count += curve.keys.len();
    self.strips.push(CameraStrip {
      index,
      curve: curve.clone(),
    });
    Ok(())
  }

  fn has_zoom_range(&self) -> bool {
    self
      .range
      .is_some_and(|limits| limits.iter().any(|v| (v - 1.).abs() > 1e-8))
  }

  /// Keep one scale for every shot, including both sides of a join.
  pub fn y(range: Option<[f64; 2]>, value: f64, height: f32) -> f32 {
    let [lo, hi] = range.unwrap_or([value; 2]);
    let span = (hi - lo).max(0.10);
    let offset = (0.5 * (hi + lo) - value) / span;
    height * 0.5 + (height - 10.) * offset.clamp(-0.5, 0.5) as f32
  }
}

impl CameraTrack {
  pub fn build(project: &Project, cuts: &[Cut]) -> Result<Self> {
    let mut track = Self::default();
    for (index, cut) in cuts.iter().enumerate() {
      track.originals += usize::from(project.shot_original(&cut.shot).is_some());
      track.suggested += usize::from(project.shot_has_suggestion(&cut.shot));
      let shot = project.shot(&cut.shot)?;
      track.optics.available |= shot.camera.lens.is_some();
      track.zoom.add(index, &cut.shot, || {
        let keys = Self::times(project, &cut.shot);
        Ok(CameraCurve::sample(shot, keys, |at| {
          project.camera_zoom_at(shot, at).ok()
        }))
      })?;
    }
    Ok(track)
  }

  pub fn visible(&self) -> bool {
    self.zoom.count > 0 || self.zoom.has_zoom_range() || self.optics.available
  }

  fn times(project: &Project, id: &Id) -> Arc<[Time]> {
    project
      .camera_keys(id)
      .unwrap_or_default()
      .into_iter()
      .map(|key| key.at)
      .collect()
  }
}

impl crate::model::PictureClock<'_> {
  pub(crate) fn camera_keys(&self, id: &Id) -> Arc<[Time]> {
    // The timeline moves to the new graph before the monitor does.
    if std::ptr::eq(self.project, self.model.project.as_ref())
      && let Some(curve) = self.model.camera_track.zoom.by_shot.get(id)
    {
      return curve.keys.clone();
    }
    CameraTrack::times(self.project, id)
  }
}

impl Model {
  pub fn camera_zoom(&self) -> Option<f64> {
    self.cut_zoom(self.timeline_cut()?)
  }

  pub fn cut_zoom(&self, cut: &Cut) -> Option<f64> {
    self.cut_zoom_at(cut, self.at)
  }

  pub fn cut_zoom_at(&self, cut: &Cut, at: Time) -> Option<f64> {
    let project = self.sequence_project();
    let shot = project.shot(&cut.shot).ok()?;
    let local = at.sample_since(cut.span.start).ok()?;
    project.camera_zoom_at(shot, local).ok()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_step_stays_flat_until_the_next_zoom_key() {
    let first = CurvePoint {
      at: Time::ZERO,
      value: 1.25,
    };
    let end = Time::seconds(4);
    let mut points = vec![first];
    sample_interval(&mut points, first.at, end, |at| {
      Some(if at < end { first.value } else { 1.8 })
    });
    assert_eq!(points.len(), 2);
    assert_eq!(points[1].value, first.value);
    assert!(points[1].at < end);
    assert!(end.minus(points[1].at).unwrap() < Time::millis(1));
  }

  #[test]
  fn curved_intervals_keep_fine_input_clocks_and_a_common_scale() {
    let start = Time::new(1_000_000_001, 3_528_000_000).unwrap();
    let end = start.plus(Time::seconds(2)).unwrap();
    let mut points = vec![CurvePoint {
      at: start,
      value: 1.,
    }];
    sample_interval(&mut points, start, end, |at| {
      let t = at.sample_since(start).ok()?.as_seconds() / 2.;
      Some(1. + t * t)
    });
    assert!(
      points
        .windows(2)
        .all(|p| p[0].at < p[1].at && p[0].value < p[1].value)
    );
    assert!(points.iter().any(|p| (p.value - 1.25).abs() < 1e-7));
    let track = CurveTrack {
      range: Some([1., 2.]),
      ..Default::default()
    };
    assert!(track.has_zoom_range());
    for h in [28., 34.] {
      assert_eq!(CurveTrack::y(track.range, 1.5, h), h * 0.5);
      assert!(CurveTrack::y(track.range, 1., h) > CurveTrack::y(track.range, 1.25, h));
      assert!(CurveTrack::y(track.range, 1.25, h) > CurveTrack::y(track.range, 2., h));
    }
    assert!(!CameraTrack::default().visible());
  }
}
