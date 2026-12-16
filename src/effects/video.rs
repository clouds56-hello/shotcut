//! V1 uses the time of the placed shot. A still, a speed change and a
//! held frame all advance the same opacity envelope.
use super::*;
use crate::render::clock::{frame_at, frame_start};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ClipVideo {
  pub opacity_pct: u8,
  pub fade_in_ms: u64,
  pub fade_out_ms: u64,
}

impl Default for ClipVideo {
  fn default() -> Self {
    Self {
      opacity_pct: 100,
      fade_in_ms: 0,
      fade_out_ms: 0,
    }
  }
}

impl ClipVideo {
  pub fn is_default(&self) -> bool {
    *self == Self::default()
  }

  pub(super) fn validate(self) -> Result<(), String> {
    if self.opacity_pct > 100 {
      return Err("Set clip opacity between 0 and 100 percent.".into());
    }
    if self.fade_in_ms.checked_add(self.fade_out_ms).is_none() {
      return Err("The video fade durations are too large.".into());
    }
    Ok(())
  }

  pub fn fades(self, timeline: &Timeline, row: usize) -> FadeEnvelope {
    FadeEnvelope::new(
      timeline.start_ms(row),
      timeline.end_ms(row),
      self.fade_in_ms,
      self.fade_out_ms,
    )
  }

  pub fn with_fade(mut self, span: FadeEnvelope, edge: FadeEdge, ms: u64) -> Self {
    if span.duration(edge) != ms {
      (self.fade_in_ms, self.fade_out_ms) = span.with_duration(edge, ms);
    }
    self
  }

  pub fn black_frames(span: FadeEnvelope) -> (u64, u64) {
    let first = if span.start_ms == 0 {
      0
    } else {
      frame_start(frame_at(span.start_ms - 1) + 1)
    };
    let last = frame_start(frame_at(span.end_ms.saturating_sub(1)));
    (first, last)
  }

  /// Use the first and last actual sequence frames as the black endpoints.
  /// The other two endpoints stay at the exact requested handle positions.
  /// Sampling part of a clip never restarts either fade.
  pub fn opacity(self, span: FadeEnvelope, time: u64) -> f64 {
    if time < span.start_ms || time >= span.end_ms {
      return 0.;
    }
    let level = f64::from(self.opacity_pct) / 100.;
    if !span.active() {
      return level;
    }
    let (first, last) = Self::black_frames(span);
    if (span.fade_in_ms > 0 && time <= first) || (span.fade_out_ms > 0 && time >= last) {
      return 0.;
    }
    let head = span.time(FadeEdge::In);
    let tail = span.time(FadeEdge::Out);
    if time < head {
      return level * (time - first) as f64 / (head - first) as f64;
    }
    if time >= tail {
      return level * (last - time) as f64 / (last - tail) as f64;
    }
    level
  }
}

impl Recipe {
  pub fn video(&self, id: &str) -> ClipVideo {
    self
      .shots
      .get(id)
      .map(|shot| shot.video)
      .unwrap_or_default()
  }

  pub fn program_layer(
    &self,
    id: &str,
    timing: &Timeline,
    point: crate::timing::Point,
    time: u64,
  ) -> Layer {
    let local = time.saturating_sub(timing.start_ms(point.row));
    let mut layer = self.layer(id, point.source_ms, local as f64);
    let video = self.video(id);
    layer.opacity = video.opacity(video.fades(timing, point.row), time);
    layer
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn video_fades_keep_existing_recipes_stable_and_reject_invalid_edits() {
    let settings: ClipVideo = serde_json::from_value(json!({"fade_in_ms":200})).unwrap();
    assert_eq!(settings.opacity_pct, 100);
    let mut recipe = Recipe::default();
    let shot = recipe.shots.entry("a".into()).or_default();
    assert!(serde_json::to_value(&*shot).unwrap().get("video").is_none());
    shot.video = settings;
    assert_eq!(
      serde_json::to_value(&*shot).unwrap()["video"]["fade_in_ms"],
      200
    );
    recipe.timeline([("a", 0..1000)]).unwrap();
    for input in [
      json!({"opacity_pct":101}),
      json!({"fade_in_ms":u64::MAX,"fade_out_ms":1}),
    ] {
      recipe.shots.get_mut("a").unwrap().video = serde_json::from_value(input).unwrap();
      assert!(recipe.timeline([("a", 0..1000)]).is_err());
    }
  }

  #[test]
  fn video_fades_use_output_frames_and_fit_shortened_placements() {
    let settings = ClipVideo {
      opacity_pct: 80,
      fade_in_ms: 400,
      fade_out_ms: 400,
    };
    let span = FadeEnvelope::new(1000, 2000, 400, 400);
    for (time, expected) in [
      (999, 0.),
      (1000, 0.),
      (1200, 0.4),
      (1400, 0.8),
      (1600, 0.8),
      (1783, 0.4),
      (1966, 0.),
      (1999, 0.),
      (2000, 0.),
    ] {
      assert!((settings.opacity(span, time) - expected).abs() < 1e-9);
    }
    let cropped = FadeEnvelope::new(1010, 1510, 400, 400);
    assert_eq!(settings.opacity(cropped, 1033), 0.);
    assert_eq!(settings.opacity(cropped, 1260), 0.8);
    assert_eq!(settings.opacity(cropped, 1500), 0.);
    assert_eq!(settings.with_fade(cropped, FadeEdge::In, 250), settings);
    let edited = settings.with_fade(cropped, FadeEdge::In, 180);
    assert_eq!((edited.fade_in_ms, edited.fade_out_ms), (180, 250));
    assert_eq!(settings.opacity(FadeEnvelope::new(0, 1, 100, 100), 0), 0.);
    let short = FadeEnvelope::new(1010, 1510, 5, 5);
    for (at, level) in [(1033, 0.), (1066, 0.8), (1466, 0.8), (1500, 0.)] {
      assert_eq!(settings.opacity(short, at), level);
    }
  }
}
