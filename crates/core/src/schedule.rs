//! Placement time is compiled when a document is validated. Repeated
//! evaluation and A/B alignment do not rebuild an entire long sequence.
mod overview;

pub use overview::{PictureCounts, SceneLayout, ShotFeature, ShotOverview, ShotRows, ShotSetup};

use crate::{Easing, Error, Id, Project, Sequence, Span, Time, invalid};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Blend {
  #[default]
  Dissolve,
  /// Interpolate premultiplied sRGB values instead of linear light.
  DisplayDissolve,
  Wipe {
    direction: Direction,
    #[serde(default)]
    feather: f64,
  },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
  Left,
  Right,
  Up,
  Down,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
  /// A placement ID, so a reorder cannot silently transfer the transition.
  pub from: Id,
  pub duration: Time,
  #[serde(default)]
  pub blend: Blend,
  #[serde(default)]
  pub easing: Easing,
}

impl Transition {
  pub fn progress(&self, local: Time) -> f64 {
    if local >= self.duration {
      return 1.;
    }
    self
      .easing
      .progress(local.fraction(Time::ZERO, self.duration))
  }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Cut {
  pub placement: Id,
  pub shot: Id,
  pub span: Span,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub transition: Option<Transition>,
}

impl Cut {
  pub fn transition_at(&self, at: Time) -> Option<(&Transition, f64)> {
    let transition = self.transition.as_ref()?;
    let local = at.sample_since(self.span.start).ok()?;
    (local < transition.duration).then(|| (transition, transition.progress(local)))
  }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Schedule {
  pub cuts: Vec<Cut>,
  pub overview: ShotOverview,
  pub end: Time,
  by_placement: BTreeMap<Id, usize>,
  sound: crate::SoundIndex,
  by_sound: BTreeMap<Id, usize>,
}

impl Schedule {
  pub fn compile(project: &Project, id: &Id, seq: &Sequence) -> Result<Self, Error> {
    let mut result = Self {
      by_sound: seq
        .audio
        .iter()
        .enumerate()
        .map(|(pos, s)| (s.id.clone(), pos))
        .collect(),
      sound: crate::SoundIndex::new(seq.audio.iter().map(|s| s.span))?,
      ..Self::default()
    };
    for p in &seq.shots {
      if result
        .by_placement
        .insert(p.id.clone(), result.cuts.len())
        .is_some()
      {
        return Err(invalid(id, format!("duplicate placement ID '{}'", p.id)));
      }
      let shot = project.shot(&p.shot)?;
      let duration = shot.duration;
      let mut start = result.end;
      if let Some(t) = &p.transition {
        let issue = |reason: &str| {
          invalid(
            id,
            format!("transition '{}' to '{}': {reason}", t.from, p.id),
          )
        };
        let Some(previous) = result.cuts.last().filter(|c| c.placement == t.from) else {
          return Err(issue("expected adjacent placements in this order"));
        };
        if t.duration == Time::ZERO
          || t.duration >= duration
          || t.duration >= previous.span.duration
        {
          return Err(issue(
            "overlap must be positive and shorter than both shots",
          ));
        }
        if t.easing == Easing::Hold {
          return Err(issue("choose linear or smooth interpolation"));
        }
        if let Blend::Wipe { feather, .. } = t.blend
          && !(0.0..=1.0).contains(&feather)
        {
          return Err(issue("wipe feather must be between zero and one"));
        }
        start = start.minus(t.duration)?;
        if previous.transition_at(start).is_some() {
          return Err(issue("overlaps the preceding transition"));
        }
      }
      // Every overlay must have exact sequence endpoints, even after a
      // fractional overlap shifts its parent shot to a different grid.
      for overlay in shot.post.iter().filter_map(crate::Effect::overlay) {
        start.plus(overlay.span.start)?;
        start.plus(overlay.span.end()?)?;
      }
      let span = Span { start, duration };
      result.end = span.end()?;
      result.cuts.push(Cut {
        placement: p.id.clone(),
        shot: p.shot.clone(),
        span,
        transition: p.transition.clone(),
      });
    }
    result.overview = ShotOverview::compile(project, &result.cuts)?;
    Ok(result)
  }

  pub fn index_at(&self, at: Time) -> Option<usize> {
    if at >= self.end {
      return None;
    }
    self
      .cuts
      .partition_point(|cut| cut.span.start <= at)
      .checked_sub(1)
  }
}

impl Project {
  pub(crate) fn schedule(&self, id: &Id) -> Result<&Schedule, Error> {
    self
      .schedules
      .get(id)
      .ok_or_else(|| invalid(id, "expected a sequence"))
  }

  /// Zero-based sequence order, including the first side of an overlap.
  pub fn shot_position(&self, id: &Id, placement: &Id) -> Option<usize> {
    self.schedules.get(id)?.by_placement.get(placement).copied()
  }
  pub fn sound_position(&self, id: &Id, placement: &Id) -> Option<usize> {
    self.schedules.get(id)?.by_sound.get(placement).copied()
  }
  pub fn sound_index(&self, id: &Id) -> Result<&crate::SoundIndex, Error> {
    Ok(&self.schedule(id)?.sound)
  }

  pub fn cuts(&self, id: &Id) -> Result<Vec<Cut>, Error> {
    Ok(self.cut_list(id)?.to_vec())
  }

  /// The compiled placement order, including overlaps, without copying a long edit.
  pub fn cut_list(&self, id: &Id) -> Result<&[Cut], Error> {
    Ok(&self.schedule(id)?.cuts)
  }

  pub fn placement(&self, id: &Id, placement: &Id) -> Result<&Cut, Error> {
    let schedule = self.schedule(id)?;
    let i = schedule
      .by_placement
      .get(placement)
      .ok_or_else(|| invalid(id, format!("unknown placement '{placement}'")))?;
    Ok(&schedule.cuts[*i])
  }

  pub fn cut_at(&self, id: &Id, at: Time) -> Result<&Cut, Error> {
    let schedule = self.schedule(id)?;
    let i = schedule
      .index_at(at)
      .ok_or_else(|| invalid(id, format!("{at} is outside the sequence")))?;
    Ok(&schedule.cuts[i])
  }
}
