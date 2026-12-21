//! Inverse source navigation for all shot and sound placements in a project.
//! Intersect the actual occupied intervals at every step of the graph.
use crate::{Effect, Error, Id, Layer, Motion, Object, Project, Span, Time, TimeMap, invalid};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
mod point;
pub use point::*;
mod tracks;
pub use tracks::*;
mod trajectory;
pub use trajectory::*;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Occurrence {
  pub sequence: Id,
  pub placement: Id,
  /// Sound and sequence overlays have no enclosing shot.
  pub shot: Option<Id>,
  /// Nearest owner of an enclosing screen overlay, if one is present.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub post: Option<Id>,
  /// A table has a static sample, with a separate interval of influence.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub grade: Option<Id>,
  /// Layer and overlay IDs from the outside inward.
  pub layers: Vec<Id>,
  /// The scene cue using this animation, counted once across all roles.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub binding: Option<Id>,
  /// Interval in the sequence and the source time at its start.
  pub span: Span,
  pub offset: Time,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub clocks: Vec<ClockStep>,
  /// Persistent layer visibility. Temporary review controls are irrelevant.
  pub enabled: bool,
}

/// A route from the sequence clock down to a particular input. Simple
/// selections keep their original constant-offset representation.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ClockStep {
  pub start: Time,
  pub offset: Time,
  #[serde(skip_serializing_if = "TimeMap::is_empty")]
  pub time_map: TimeMap,
}

impl Occurrence {
  fn map(&mut self, start: Time, offset: Time, time_map: &TimeMap) -> Result<(), Error> {
    if self.clocks.is_empty() && !time_map.is_empty() {
      self.clocks.push(ClockStep {
        start: self.span.start,
        offset: self.offset,
        time_map: TimeMap::default(),
      });
    }
    if !self.clocks.is_empty()
      && (start != Time::ZERO || offset != Time::ZERO || !time_map.is_empty())
    {
      self.clocks.push(ClockStep {
        start,
        offset,
        time_map: time_map.clone(),
      });
    }
    self.offset = time_map
      .with_offset(self.offset.sample_since(start)?, offset)?
      .input;
    Ok(())
  }

  fn translate(&mut self, offset: Time) -> Result<(), Error> {
    self.map(Time::ZERO, offset, &TimeMap::default())
  }

  /// Allow the right boundary internally for intersection and for finding
  /// the end of an occurrence which settles on a held frame.
  fn forward(&self, at: Time) -> Result<Time, Error> {
    Ok(self.forward_timing(at)?.input)
  }

  fn forward_timing(&self, at: Time) -> Result<crate::Timing, Error> {
    let mut timing = crate::Timing {
      input: at,
      speed: 1.,
      holding: false,
      interval: None,
    };
    if self.clocks.is_empty() {
      timing.input = self.offset.sample_plus(at.sample_since(self.span.start)?)?;
      return Ok(timing);
    }
    for step in &self.clocks {
      let next = step
        .time_map
        .with_offset(timing.input.sample_since(step.start)?, step.offset)?;
      timing.input = next.input;
      timing.speed *= next.speed;
      timing.holding |= next.holding;
    }
    Ok(timing)
  }

  /// The combined playback rate includes every enclosing time map.
  pub fn input_timing(&self, at: Time) -> Result<Option<crate::Timing>, Error> {
    if self.span.local(at)?.is_none() {
      return Ok(None);
    }
    if self.grade.is_some() {
      return Ok(Some(crate::Timing {
        input: Time::ZERO,
        speed: 0.,
        holding: true,
        interval: None,
      }));
    }
    self.forward_timing(at).map(Some)
  }

  pub fn input_time(&self, at: Time) -> Result<Option<Time>, Error> {
    Ok(self.input_timing(at)?.map(|timing| timing.input))
  }

  /// Return the earliest sequence time that reaches a boundary in the
  /// input, clamped to this occurrence's own half-open window.
  fn boundary(&self, source: Time) -> Result<Time, Error> {
    if source <= self.offset {
      return Ok(self.span.start);
    }
    let end = self.span.end()?;
    if self.clocks.is_empty() {
      let delta = source.boundary_since(self.offset)?;
      return Ok(
        self
          .span
          .start
          .boundary_plus(delta.min(self.span.duration))?,
      );
    }
    if source > self.forward(end)? {
      return Ok(end);
    }
    let mut time = source;
    for step in self.clocks.iter().rev() {
      let input = time.max(step.offset).boundary_since(step.offset)?;
      let Some(local) = step.time_map.first_at(input)? else {
        return Ok(end);
      };
      time = step.start.boundary_plus(local)?;
    }
    Ok(time.clamp(self.span.start, end))
  }

  fn intersect(&self, span: Span) -> Result<Option<Self>, Error> {
    let start = self.boundary(span.start)?;
    let end = self.boundary(span.end()?)?;
    if start >= end {
      return Ok(None);
    }
    let mut nested = self.clone();
    nested.span = Span {
      start,
      duration: end.minus(start)?,
    };
    nested.offset = self.forward(start)?;
    nested.map(span.start, Time::ZERO, &TimeMap::default())?;
    Ok(Some(nested))
  }

  pub fn sequence_time(&self, source: Time) -> Result<Option<Time>, Error> {
    if self.grade.is_some() {
      return Ok((source == Time::ZERO).then_some(self.span.start));
    }
    if source < self.offset {
      return Ok(None);
    }
    let time = self.boundary(source)?;
    Ok((time < self.span.end()?).then_some(time))
  }
}

impl Occurrence {
  fn placed(sequence: &Id, cut: &crate::Cut) -> Self {
    Self {
      sequence: sequence.clone(),
      placement: cut.placement.clone(),
      shot: Some(cut.shot.clone()),
      post: None,
      binding: None,
      grade: None,
      layers: vec![],
      span: cut.span,
      offset: Time::ZERO,
      clocks: vec![],
      enabled: true,
    }
  }
}

impl Project {
  /// Map a single cut to camera recording clocks. This is also useful
  /// for upcoming input changes inside a shot. Walk this cut only,
  /// regardless of how many other sequences use the same recordings.
  pub fn recording_routes(
    &self,
    sequence: &Id,
    cut: &crate::Cut,
  ) -> Result<Vec<(Id, Occurrence)>, Error> {
    let mut paths = Vec::new();
    let mut trace = Trace {
      project: self,
      origin: &cut.shot,
      remaining: 65_536,
      visit: &mut |id, item| {
        if !item.enabled {
          return false;
        }
        match self.get(id).map(|entry| &entry.object) {
          Ok(Object::Media(media)) => {
            if matches!(media.media, crate::MediaKind::Video { .. }) {
              paths.push((id.clone(), item.clone()));
            }
            false
          }
          Ok(Object::Shot(_) | Object::Clip(_) | Object::Scene2D(_) | Object::Scene3D(_)) => true,
          _ => false,
        }
      },
    };
    trace.record(&cut.shot, Occurrence::placed(sequence, cut))?;
    Ok(paths)
  }
}

struct Trace<'a> {
  project: &'a Project,
  origin: &'a Id,
  remaining: usize,
  visit: &'a mut dyn FnMut(&Id, &Occurrence) -> bool,
}

impl Project {
  /// Authored occurrences include disabled layers and zero-gain sounds.
  /// They describe time mapping, independent of occlusion or opacity.
  pub fn occurrences(&self, id: &Id) -> Result<Vec<Occurrence>, Error> {
    self.trace_occurrences(id, None)
  }

  fn trace_occurrences(&self, id: &Id, in_sequence: Option<&Id>) -> Result<Vec<Occurrence>, Error> {
    let users = self.dependents(id)?;
    let mut uses = Vec::new();
    let mut trace = Trace {
      project: self,
      origin: id,
      remaining: 65_536,
      visit: &mut |current, item| {
        if current == id {
          uses.push(item.clone());
          false
        } else {
          users.contains(current)
        }
      },
    };
    for (sequence, entry) in self.entries() {
      let Object::Sequence(s) = &entry.object else {
        continue;
      };
      if in_sequence.is_some_and(|required| required != sequence) || !users.contains(sequence) {
        continue;
      }
      trace.sequence(sequence, s)?;
    }
    uses.sort_by(|a, b| (&a.sequence, a.span.start).cmp(&(&b.sequence, b.span.start)));
    Ok(uses)
  }
}

/// Counts authored routes, including disabled layers. Each sequence
/// is expanded once even when thousands of selections are visible.
/// An incomplete walk cannot be used to infer that an input is unused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceUses {
  counts: BTreeMap<Id, usize>,
  sequence: Option<Id>,
}

impl SourceUses {
  pub fn sequence(&self) -> Option<&Id> {
    self.sequence.as_ref()
  }
  pub fn count(&self, source: &Id) -> usize {
    self.counts.get(source).copied().unwrap_or_default()
  }
}

impl Project {
  pub fn source_uses(&self, only: Option<&Id>) -> Result<SourceUses, Error> {
    let mut counts = SourceUses {
      counts: BTreeMap::new(),
      sequence: only.cloned(),
    };
    let mut remaining = 1_048_576usize;
    let mut count = |sequence: &Id, s: &crate::Sequence| -> Result<(), Error> {
      let mut trace = Trace {
        project: self,
        origin: sequence,
        remaining,
        visit: &mut |id, _| {
          *counts.counts.entry(id.clone()).or_default() += 1;
          true
        },
      };
      trace.sequence(sequence, s)?;
      remaining = trace.remaining;
      Ok(())
    };
    if let Some(sequence) = only {
      count(sequence, self.sequence(sequence)?)?;
    } else {
      for (sequence, entry) in self.entries() {
        if let Object::Sequence(s) = &entry.object {
          count(sequence, s)?;
        }
      }
    }
    Ok(counts)
  }
}

impl Trace<'_> {
  fn sequence(&mut self, sequence: &Id, s: &crate::Sequence) -> Result<(), Error> {
    for cut in self.project.cuts(sequence)? {
      self.record(&cut.shot, Occurrence::placed(sequence, &cut))?;
    }
    for (pass, grade) in s.post.iter().filter_map(Effect::grade) {
      if let Some(lut) = &grade.lut
        && let Some(duration) = self.project.duration(sequence)?
        && duration > Time::ZERO
      {
        self.record(
          &lut.source,
          Occurrence {
            sequence: sequence.clone(),
            placement: pass.clone(),
            shot: None,
            post: Some(sequence.clone()),
            grade: Some(pass.clone()),
            binding: None,
            layers: vec![],
            span: Span {
              start: Time::ZERO,
              duration,
            },
            offset: Time::ZERO,
            clocks: vec![],
            enabled: grade.active_table().is_some(),
          },
        )?;
      }
    }
    for layer in s.post.iter().filter_map(Effect::overlay) {
      let mut item = Occurrence {
        sequence: sequence.clone(),
        placement: layer.id.clone(),
        shot: None,
        post: Some(sequence.clone()),
        binding: None,
        grade: None,
        layers: vec![layer.id.clone()],
        span: layer.span,
        offset: Time::ZERO,
        clocks: vec![],
        enabled: layer.visible,
      };
      self.motion(layer.motion.as_ref(), &item)?;
      item.map(Time::ZERO, layer.offset, &layer.time_map)?;
      self.record(&layer.source, item)?;
    }
    for sound in &s.audio {
      self.record(
        &sound.source,
        Occurrence {
          sequence: sequence.clone(),
          placement: sound.id.clone(),
          shot: None,
          post: None,
          binding: None,
          grade: None,
          layers: vec![],
          span: sound.span,
          offset: sound.offset,
          clocks: vec![],
          enabled: true,
        },
      )?;
    }
    Ok(())
  }
  fn motion(&mut self, motion: Option<&Motion>, occurrence: &Occurrence) -> Result<(), Error> {
    if let Some(Motion::Asset { id }) = motion {
      self.record(id, occurrence.clone())?;
    }
    Ok(())
  }

  fn layer(&mut self, item: &Occurrence, layer: &Layer, post: Option<&Id>) -> Result<(), Error> {
    if let Some(mut nested) = item.intersect(layer.span)? {
      if let Some(id) = post {
        nested.post = Some(id.clone());
      }
      nested.layers.push(layer.id.clone());
      nested.enabled &= layer.visible;
      self.motion(layer.motion.as_ref(), &nested)?;
      nested.map(Time::ZERO, layer.offset, &layer.time_map)?;
      if let Some(texture) = layer.material.as_ref().and_then(|m| m.texture.as_ref()) {
        self.record(texture, nested.clone())?;
      }
      self.record(&layer.source, nested)?;
    }
    Ok(())
  }

  fn record(&mut self, id: &Id, mut item: Occurrence) -> Result<(), Error> {
    self.remaining = self
      .remaining
      .checked_sub(1)
      .ok_or_else(|| invalid(self.origin, "too many placements to expand"))?;
    if !(self.visit)(id, &item) {
      return Ok(());
    }
    match &self.project.get(id)?.object {
      Object::Shot(shot) => {
        self.motion(shot.motion.as_ref(), &item)?;
        for (pass, grade) in shot.post.iter().filter_map(Effect::grade) {
          if let Some(lut) = &grade.lut {
            let mut applied = item.clone();
            applied.post = Some(id.clone());
            applied.grade = Some(pass.clone());
            applied.offset = Time::ZERO;
            applied.clocks.clear();
            applied.enabled &= grade.active_table().is_some();
            self.record(&lut.source, applied)?;
          }
        }
        for layer in shot.post.iter().filter_map(Effect::overlay) {
          self.layer(&item, layer, Some(id))?;
        }
        item.map(Time::ZERO, shot.offset, &shot.time_map)?;
        self.record(&shot.source, item)?;
      }
      Object::Clip(clip) => {
        item.translate(clip.span.start)?;
        self.record(&clip.source, item)?;
      }
      Object::Scene2D(scene) | Object::Scene3D(crate::Scene3D { stage: scene, .. }) => {
        for binding in &scene.rig.bindings {
          if let Some(mut cue) = item.intersect(binding.span)? {
            cue.binding = Some(binding.id.clone());
            cue.translate(binding.offset)?;
            self.motion(Some(&binding.motion), &cue)?;
          }
        }
        for layer in &scene.layers {
          self.layer(&item, layer, None)?;
        }
      }
      Object::Geometry(_)
      | Object::Title(_)
      | Object::Animation(_)
      | Object::Media(_)
      | Object::Sequence(_) => {}
    }
    Ok(())
  }
}

impl Project {
  /// Find the actual review destinations for one changed component. A
  /// nested layer may only be present for part of an enclosing shot.
  pub fn component_uses(&self, at: &crate::Address) -> Result<Vec<Occurrence>, Error> {
    self.affected(at, None)
  }

  /// A named order alone identifies the entire list. The comparison
  /// additionally knows which IDs participated in this particular move.
  pub fn change_uses(&self, change: &crate::ComponentChange) -> Result<Vec<Occurrence>, Error> {
    self.affected(&change.at, change.ordered.as_deref())
  }

  fn affected(
    &self,
    at: &crate::Address,
    ordered: Option<&BTreeSet<Id>>,
  ) -> Result<Vec<Occurrence>, Error> {
    use crate::Part;
    let matches =
      |id: &Id| at.item.as_ref().is_none_or(|i| i == id) && ordered.is_none_or(|m| m.contains(id));
    let Ok(entry) = self.get(&at.object) else {
      return Ok(vec![]);
    };
    if let Object::Sequence(s) = &entry.object {
      if matches!(
        at.part,
        Part::Sound
          | Part::SoundInput
          | Part::Gain
          | Part::Balance
          | Part::Envelope
          | Part::AudioOrder
      ) {
        return Ok(
          s.audio
            .iter()
            .filter(|sound| matches(&sound.id))
            .map(|sound| Occurrence {
              sequence: at.object.clone(),
              placement: sound.id.clone(),
              shot: None,
              post: None,
              layers: vec![],
              binding: None,
              grade: None,
              span: sound.span,
              offset: sound.offset,
              clocks: vec![],
              enabled: true,
            })
            .collect(),
        );
      }
      return Ok(
        self
          .cut_list(&at.object)?
          .iter()
          .filter(|c| at.part == Part::Grade || matches(&c.placement))
          .cloned()
          .map(|mut cut| {
            if at.part == Part::Transition {
              // A hard cut has no overlap. Its first frame is the
              // counterpart of a dissolve or a wipe on the other side.
              cut.span.duration = cut
                .transition
                .map_or(s.frame_duration.min(cut.span.duration), |t| t.duration);
            }
            Occurrence {
              sequence: at.object.clone(),
              placement: cut.placement,
              shot: Some(cut.shot),
              post: None,
              layers: vec![],
              binding: None,
              grade: None,
              span: cut.span,
              offset: Time::ZERO,
              clocks: vec![],
              enabled: true,
            }
          })
          .collect(),
      );
    }
    let uses = self.occurrences(&at.object)?;
    if (at.item.is_some() || ordered.is_some())
      && !matches!(at.part, Part::Light | Part::LightOrder)
      && let Some(stage) = entry.object.stage()
    {
      let layers = stage
        .layers
        .iter()
        .filter(|l| matches(&l.id))
        .collect::<Vec<_>>();
      if layers.len().saturating_mul(uses.len()) > 65_536 {
        return Err(invalid(
          &at.object,
          "too many layer placements to inspect together",
        ));
      }
      let mut found = vec![];
      for usage in uses {
        for layer in &layers {
          if let Some(mut destination) = usage.intersect(layer.span)? {
            destination.layers.push(layer.id.clone());
            destination.enabled &= layer.visible;
            destination.map(Time::ZERO, layer.offset, &layer.time_map)?;
            found.push(destination);
          }
        }
      }
      return Ok(found);
    }
    Ok(uses)
  }
}
