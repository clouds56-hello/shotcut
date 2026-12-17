//! Non-destructive editing decisions, independent of files, the GPU and the UI.
mod camera;
mod video;
pub(crate) use video::ClipVideo;
#[cfg(test)]
mod tests;
use crate::{
  compositor::{Color, Filters, Grade, Layer},
  fades::{FadeCurve, FadeEdge, FadeEnvelope},
  timing::{Alignment, Media, Speed, Timeline, Transition, TransitionCurve, TransitionKind},
};
pub use camera::{CameraPath, Intent, guides, recommend};
use serde::{Deserialize, Serialize};
use std::{
  collections::{BTreeMap, HashSet},
  ops::Range,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Recipe {
  pub shots: BTreeMap<String, ShotEffects>,
  pub transitions: Vec<Join>,
  pub look: Look,
  #[serde(skip_serializing_if = "TrackMix::is_default")]
  pub mixer: TrackMix,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub scene: Option<Box<crate::scene::Stage>>,
}

/// A2 keeps its existing music controls and source-relative automation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrackMix {
  pub a1: AudioGain,
  pub main: AudioGain,
}

impl TrackMix {
  fn is_default(&self) -> bool {
    *self == Self::default()
  }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Join {
  pub from: String,
  pub to: String,
  pub kind: TransitionKind,
  #[serde(default, skip_serializing_if = "Alignment::is_overlap")]
  pub alignment: Alignment,
  #[serde(default, skip_serializing_if = "TransitionCurve::is_linear")]
  pub curve: TransitionCurve,
  #[serde(default)]
  pub duration_ms: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct ShotEffects {
  #[serde(skip_serializing_if = "ClipVideo::is_default")]
  pub video: ClipVideo,
  #[serde(skip_serializing_if = "ClipAudio::is_default")]
  pub audio: ClipAudio,
  pub camera: Option<CameraPath>,
  pub color: Color,
  pub filters: Filters,
  pub grade_keys: Vec<GradeKey>,
  pub speed: Speed,
  pub bypass: Bypass,
}

/// Muting a placement, track or bus keeps its fader position intact.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AudioGain {
  pub gain_db: f64,
  pub muted: bool,
}

impl AudioGain {
  pub const MIN_DB: f64 = -60.;
  pub const MAX_DB: f64 = 12.;

  fn validate(self, name: &str) -> Result<(), String> {
    if !(Self::MIN_DB..=Self::MAX_DB).contains(&self.gain_db) {
      return Err(format!("Set {name} gain between -60 dB and +12 dB."));
    }
    Ok(())
  }

  pub fn amplitude(self) -> f64 {
    if self.muted {
      0.
    } else {
      10_f64.powf(self.gain_db / 20.)
    }
  }
}

/// Balance affects only the two channels of one placement. Keep centered
/// clips byte-compatible with recipes saved before balance was available.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClipAudio {
  pub gain_db: f64,
  pub muted: bool,
  #[serde(skip_serializing_if = "centered")]
  pub balance: i16,
  #[serde(skip_serializing_if = "no_fade")]
  pub fade_in_ms: u64,
  #[serde(skip_serializing_if = "no_fade")]
  pub fade_out_ms: u64,
  #[serde(skip_serializing_if = "FadeCurve::linear")]
  pub fade_in_midpoint_pct: FadeCurve,
  #[serde(skip_serializing_if = "FadeCurve::linear")]
  pub fade_out_midpoint_pct: FadeCurve,
}

fn no_fade(ms: &u64) -> bool {
  *ms == 0
}

fn centered(balance: &i16) -> bool {
  *balance == 0
}

impl ClipAudio {
  pub const MAX_BALANCE: i16 = 100;

  pub fn is_default(&self) -> bool {
    *self == Self::default()
  }

  pub(crate) fn envelope(self, start: u64, end: u64) -> FadeEnvelope {
    FadeEnvelope::new(start, end, self.fade_in_ms, self.fade_out_ms)
      .with_curves(self.fade_in_midpoint_pct, self.fade_out_midpoint_pct)
  }

  pub(crate) fn fades(self, timing: &Timeline, row: usize) -> FadeEnvelope {
    self.envelope(timing.start_ms(row), timing.end_ms(row))
  }

  pub(crate) fn with_fade(mut self, span: FadeEnvelope, edge: FadeEdge, ms: u64) -> Self {
    // The first edit after a trim starts from the visible fitted pair.
    if span.duration(edge) != ms {
      (self.fade_in_ms, self.fade_out_ms) = span.with_duration(edge, ms);
      self.fade_in_midpoint_pct = self.fade_in_midpoint_pct.for_duration(self.fade_in_ms);
      self.fade_out_midpoint_pct = self.fade_out_midpoint_pct.for_duration(self.fade_out_ms);
    }
    self
  }

  fn level(self) -> AudioGain {
    AudioGain {
      gain_db: self.gain_db,
      muted: self.muted,
    }
  }

  fn validate(self) -> Result<(), String> {
    self.level().validate("A1 clip")?;
    self.fade_in_midpoint_pct.validate(self.fade_in_ms)?;
    self.fade_out_midpoint_pct.validate(self.fade_out_ms)?;
    if self.fade_in_ms.checked_add(self.fade_out_ms).is_none() {
      return Err("The clip fade durations are too large.".into());
    }
    if !(-Self::MAX_BALANCE..=Self::MAX_BALANCE).contains(&self.balance) {
      return Err("Set clip balance between -100 (left) and +100 (right).".into());
    }
    Ok(())
  }

  pub fn amplitude(self) -> f64 {
    self.level().amplitude()
  }

  /// Linear stereo balance retains channel separation. Center is unity on
  /// both sides. Moving left attenuates the right channel and vice versa.
  pub fn stereo(self) -> [f64; 2] {
    let gain = self.amplitude();
    let pan = f64::from(self.balance) / f64::from(Self::MAX_BALANCE);
    [gain * (1. - pan.max(0.)), gain * (1. + pan.min(0.))]
  }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Bypass {
  pub camera: bool,
  pub color: bool,
  pub filters: bool,
  pub speed: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
  pub color: Color,
  pub filters: Filters,
  pub grade_keys: Vec<GradeKey>,
  pub bypass: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GradeKey {
  pub time_ms: u64,
  pub grade: Grade,
}

fn validate_grade(color: Color, filters: &Filters, keys: &[GradeKey]) -> Result<(), String> {
  color.validate()?;
  filters.validate()?;
  let mut last = None;
  for k in keys {
    if last.is_some_and(|v| v >= k.time_ms) {
      return Err("Grade keys must be in strictly increasing time order.".into());
    }
    last = Some(k.time_ms);
    k.grade.validate()?;
  }
  Ok(())
}

fn evaluate(color: Color, filters: &Filters, keys: &[GradeKey], t: f64) -> Grade {
  let n = keys.partition_point(|k| k.time_ms as f64 <= t);
  if n == 0 {
    return Grade {
      color,
      filters: filters.clone(),
    };
  }
  let a = &keys[n - 1];
  let Some(b) = keys.get(n) else {
    return a.grade.clone();
  };
  let u = (t - a.time_ms as f64) / (b.time_ms - a.time_ms) as f64;
  let mix = |x: f64, y: f64| x + (y - x) * u;
  let (x, y) = (a.grade.color, b.grade.color);
  let color = Color {
    exposure: mix(x.exposure, y.exposure),
    temperature: mix(x.temperature, y.temperature),
    tint: mix(x.tint, y.tint),
    contrast: mix(x.contrast, y.contrast),
    highlights: mix(x.highlights, y.highlights),
    shadows: mix(x.shadows, y.shadows),
    saturation: mix(x.saturation, y.saturation),
  };
  let (x, y) = (&a.grade.filters, &b.grade.filters);
  let filters = Filters {
    grain: mix(x.grain, y.grain),
    glow: mix(x.glow, y.glow),
    vignette: mix(x.vignette, y.vignette),
    sharpen: mix(x.sharpen, y.sharpen),
    lut: x.lut.clone(),
    lut_strength: mix(x.lut_strength, y.lut_strength),
  };
  Grade { color, filters }
}

impl Recipe {
  pub fn luts(&self) -> impl Iterator<Item = &str> {
    std::iter::once((&self.look.filters, &self.look.grade_keys))
      .chain(self.shots.values().map(|s| (&s.filters, &s.grade_keys)))
      .flat_map(|(filter, keys)| {
        std::iter::once(filter).chain(keys.iter().map(|k| &k.grade.filters))
      })
      .filter_map(|f| f.lut.as_deref())
  }

  pub fn is_empty(&self) -> bool {
    self.shots.is_empty()
      && self.transitions.is_empty()
      && self.look == Look::default()
      && self.mixer.is_default()
      && self.scene.is_none()
  }
  // A fixed edit can change the blend and A1 handles, but the retained
  // pictures still line up with an existing score or finished mix.
  fn overlaps(&self) -> impl Iterator<Item = (&str, &str, u64)> {
    self
      .transitions
      .iter()
      .filter(|j| j.alignment.is_overlap() && j.duration_ms != 0)
      .map(|j| (j.from.as_str(), j.to.as_str(), j.duration_ms))
  }

  pub(crate) fn same_overlaps(&self, other: &Self) -> bool {
    self.overlaps().eq(other.overlaps())
  }

  pub fn changes_time(&self) -> bool {
    self.overlaps().next().is_some()
      || self
        .shots
        .keys()
        .any(|id| self.speed(id) != Speed::default())
  }

  pub fn audio(&self, id: &str) -> ClipAudio {
    self.shots.get(id).map(|s| s.audio).unwrap_or_default()
  }

  pub fn speed(&self, id: &str) -> Speed {
    self
      .shots
      .get(id)
      .filter(|s| !s.bypass.speed)
      .map(|s| s.speed.clone())
      .unwrap_or_default()
  }
  pub fn transition(&self, from: &str, to: &str) -> Transition {
    self
      .transitions
      .iter()
      .find(|j| j.from == from && j.to == to)
      .map(|j| Transition {
        kind: j.kind,
        alignment: j.alignment,
        curve: j.curve,
        duration_ms: j.duration_ms,
      })
      .unwrap_or_default()
  }
  pub fn layer(&self, id: &str, source_ms: f64, shot_ms: f64) -> Layer {
    let Some(s) = self.shots.get(id) else {
      return Layer::default();
    };
    let camera = s
      .camera
      .as_ref()
      .filter(|_| !s.bypass.camera)
      .map(|p| p.at(source_ms, shot_ms))
      .unwrap_or_default();
    let mut grade = evaluate(s.color, &s.filters, &s.grade_keys, shot_ms);
    if s.bypass.color {
      grade.color = Color::default()
    }
    if s.bypass.filters {
      grade.filters = Filters::default()
    }
    Layer {
      camera,
      grade,
      ..Layer::default()
    }
  }
  pub fn grade(&self, timeline_ms: f64) -> Grade {
    let g = &self.look;
    if g.bypass {
      Grade::default()
    } else {
      evaluate(g.color, &g.filters, &g.grade_keys, timeline_ms)
    }
  }

  pub fn retain(&mut self, ids: &[String]) {
    self.shots.retain(|id, _| ids.contains(id));
    self
      .transitions
      .retain(|j| ids.windows(2).any(|w| w[0] == j.from && w[1] == j.to));
  }

  pub fn timeline<'a>(
    &self,
    rows: impl IntoIterator<Item = (&'a str, Range<u64>)>,
  ) -> Result<Timeline, String> {
    self.timeline_with_media(
      rows
        .into_iter()
        .map(|(id, range)| (id, range, Media::Unlinked)),
    )
  }

  pub(crate) fn timeline_with_media<'a>(
    &self,
    rows: impl IntoIterator<Item = (&'a str, Range<u64>, Media)>,
  ) -> Result<Timeline, String> {
    let rows: Vec<_> = rows.into_iter().collect();
    validate_grade(self.look.color, &self.look.filters, &self.look.grade_keys)?;
    if let Some(scene) = &self.scene {
      scene.validate()?;
    }
    self.mixer.a1.validate("A1 track")?;
    self.mixer.main.validate("Main")?;
    let ids: HashSet<_> = rows.iter().map(|(id, ..)| *id).collect();
    if !self.is_empty() && rows.len() != ids.len() {
      return Err("Use unique shot IDs for effects.".into());
    }
    for (id, s) in &self.shots {
      if !ids.contains(id.as_str()) {
        return Err(format!("Unknown shot {id}."));
      }
      if let Some(p) = &s.camera {
        p.validate()?
      }
      s.video.validate()?;
      s.audio.validate()?;
      validate_grade(s.color, &s.filters, &s.grade_keys)?;
      s.speed.validate()?;
    }
    let mut joins = HashSet::new();
    for j in &self.transitions {
      if !joins.insert(&j.from) || !rows.windows(2).any(|w| w[0].0 == j.from && w[1].0 == j.to) {
        return Err("Transitions need a unique, adjacent pair in timeline order.".into());
      }
      self.transition(&j.from, &j.to).validate()?;
    }
    Timeline::with_media(rows.iter().enumerate().map(|(i, (id, range, media))| {
      (
        range.clone(),
        self.speed(id),
        rows
          .get(i + 1)
          .map(|(next, ..)| self.transition(id, next))
          .unwrap_or_default(),
        *media,
      )
    }))
  }
}

impl From<&crate::library::Clip> for Media {
  fn from(clip: &crate::library::Clip) -> Self {
    if clip.image_sha256.is_some() {
      Self::Still
    } else {
      Self::Video {
        start: clip.start_ms,
        end: clip.end_ms,
      }
    }
  }
}
