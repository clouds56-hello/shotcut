//! The preview is derived from the curve at mouse-down. Moving back to the
//! starting point restores the original values, even after hitting a limit.
use super::*;
use crate::review::music::placement::{Plan, Target};

enum Selection {
  Key(usize),
  Segment(Range<usize>),
}

pub(in crate::review::music) struct Gesture {
  pub initial: VolumeCurve,
  base: VolumeCurve,
  pub preview: VolumeCurve,
  selection: Selection,
  source_ms: u64,
  origin_y: Pixels,
  span: f32,
}

impl Gesture {
  pub(super) fn begin(
    curve: &VolumeCurve,
    source_ms: u64,
    insert: bool,
    hit: Option<usize>,
    origin_y: Pixels,
    span: f32,
    duration: u64,
  ) -> Result<Self, String> {
    let i = curve.keys().partition_point(|k| k.source_ms < source_ms);
    let mut base = curve.clone();
    let selection = if let Some(i) = hit {
      Selection::Key(i)
    } else if insert || curve.is_empty() {
      base = curve.set(
        VolumeKey {
          source_ms,
          gain_percent: curve.percent(source_ms),
        },
        duration,
      )?;
      Selection::Key(i)
    } else {
      Selection::Segment(i.saturating_sub(1)..(i + 1).min(curve.keys().len()))
    };
    Ok(Self {
      initial: curve.clone(),
      preview: base.clone(),
      base,
      selection,
      source_ms,
      origin_y,
      span,
    })
  }

  pub fn handle(&self) -> &'static str {
    match self.selection {
      Selection::Key(_) => "volume_key",
      Selection::Segment(_) => "volume_segment",
    }
  }

  pub fn active(&self, index: usize) -> bool {
    match &self.selection {
      Selection::Key(i) => *i == index,
      Selection::Segment(span) => span.contains(&index),
    }
  }

  pub fn moved(&self, y: Pixels) -> bool {
    (y - self.origin_y).abs() >= px(2.)
  }

  pub fn anchor(&self, region: Region) -> (i128, (u64, u64)) {
    let anchor = region.tape_in_ms + (self.source_ms - region.source_in_ms);
    let Selection::Key(i) = self.selection else {
      return (i128::from(anchor), (anchor, anchor));
    };
    let keys = self.base.keys();
    let from = keys[..i]
      .last()
      .map_or(0, |k| k.source_ms + 1)
      .max(region.source_in_ms);
    let to = keys
      .get(i + 1)
      .map_or(region.source_out_ms, |k| k.source_ms)
      .min(region.source_out_ms);
    let time = |source| region.tape_in_ms + (source - region.source_in_ms);
    (i128::from(anchor), (time(from), time(to - 1)))
  }

  pub fn plan(&self, placement: Placement, tape_ms: u64, target: Target) -> Plan {
    let source_ms = tape_ms.saturating_add_signed(-placement.start_ms);
    Plan {
      tape_ms,
      source_ms,
      hit: None,
      target,
      start_ms: placement.start_ms,
      delta_ms: i128::from(source_ms) - i128::from(self.source_ms),
    }
  }

  pub fn update(&mut self, plan: Plan, y: Pixels, free: bool, duration: u64) {
    let mut keys = self.base.keys().to_vec();
    let from = self.base.percent(self.source_ms);
    let shift = f32::from(self.origin_y - y) / self.span;
    let to = graph::percent(graph::height(from) + shift);
    let to = if !free && self.moved(y) && to.abs_diff(100) <= 4 {
      100
    } else {
      to
    };
    match &self.selection {
      Selection::Key(i) => {
        keys[*i] = VolumeKey {
          source_ms: plan.source_ms,
          gain_percent: to,
        };
      }
      Selection::Segment(indices) => {
        let mut delta = i32::from(to) - i32::from(from);
        // Keep the relative difference between the two ends of the line.
        for k in &keys[indices.clone()] {
          delta = delta.clamp(
            -i32::from(k.gain_percent),
            i32::from(VolumeCurve::MAX_GAIN) - i32::from(k.gain_percent),
          );
        }
        for k in &mut keys[indices.clone()] {
          k.gain_percent = (i32::from(k.gain_percent) + delta) as u16;
        }
      }
    }
    self.preview =
      VolumeCurve::new(keys, duration).expect("volume drag stays inside neighboring keys");
  }
}
