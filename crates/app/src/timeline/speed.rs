//! Per-shot input rates. The same curve can be placed repeatedly and
//! remains on one vertical scale across both rows of a dissolve.
use review_core::{Cut, Project, Time, TimeMap};
use review_render::Point;
use std::{collections::BTreeMap, sync::Arc};

/// One exact quadratic per interval. A step stays vertical and both
/// ends of a hold sit at zero on the common scale.
#[derive(Clone, Default)]
pub struct SpeedProfile {
  pub arcs: Arc<[[Point; 3]]>,
  pub peak: f32,
}
impl SpeedProfile {
  pub fn new(map: &TimeMap, duration: Time) -> Self {
    let mut peak = 0f32;
    let end = duration.as_seconds();
    if end <= 0. {
      return Self::default();
    }
    let mut arcs = Vec::with_capacity(map.0.len().saturating_sub(1));
    for section in map.sections() {
      let a = (section.start.as_seconds() / end) as f32;
      let b = (section.end.as_seconds() / end) as f32;
      arcs.push([
        [a, section.first as f32],
        [(a + b) * 0.5, section.control() as f32],
        [b, section.last as f32],
      ]);
      peak = peak.max(section.peak() as f32);
    }
    Self {
      arcs: arcs.into(),
      peak,
    }
  }
}

pub struct SpeedStrip {
  pub index: usize,
  pub curve: SpeedProfile,
}

pub struct SpeedTrack {
  pub rows: Vec<Vec<SpeedStrip>>,
  pub peak: f32,
}

impl SpeedTrack {
  pub fn build(project: &Project, cuts: &[Cut]) -> Self {
    let mut curves = BTreeMap::new();
    let mut rows: Vec<Vec<SpeedStrip>> = Vec::new();
    let mut peak = 1.0f32;
    for (index, cut) in cuts.iter().enumerate() {
      let Ok(shot) = project.shot(&cut.shot) else {
        continue;
      };
      if shot.time_map.is_empty() {
        continue;
      }
      let curve = curves
        .entry(&cut.shot)
        .or_insert_with(|| SpeedProfile::new(&shot.time_map, shot.duration));
      peak = peak.max(curve.peak);
      let strip = SpeedStrip {
        index,
        curve: curve.clone(),
      };
      // Allocate a second row only for genuinely overlapping time maps.
      if let Some(row) = rows.iter_mut().find(|row| {
        row
          .last()
          .is_none_or(|s| cuts[s.index].span.end().is_ok_and(|t| t <= cut.span.start))
      }) {
        row.push(strip);
      } else {
        rows.push(vec![strip]);
      }
    }
    Self { rows, peak }
  }
}
