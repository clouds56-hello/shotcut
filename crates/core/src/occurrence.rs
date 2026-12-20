//! Inverse source navigation for all shot and sound placements in a project.
//! Intersect the actual occupied intervals at every step of the graph.
use crate::{Effect, Error, Id, Layer, Motion, Object, Project, Span, Time, invalid};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Occurrence {
  pub sequence: Id,
  pub placement: Id,
  /// Sound and sequence overlays have no enclosing shot.
  pub shot: Option<Id>,
  /// Nearest owner of an enclosing screen overlay, if one is present.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub post: Option<Id>,
  /// Layer and overlay IDs from the outside inward.
  pub layers: Vec<Id>,
  /// The scene cue using this animation, counted once across all roles.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub binding: Option<Id>,
  /// Interval in the sequence and the source time at its start.
  pub span: Span,
  pub offset: Time,
  /// Persistent layer visibility. Temporary review controls are irrelevant.
  pub enabled: bool,
}

impl Occurrence {
  fn intersect(&self, span: Span) -> Result<Option<Self>, Error> {
    let left = self.offset.max(span.start);
    let right = self.offset.plus(self.span.duration)?.min(span.end()?);
    if left >= right {
      return Ok(None);
    }
    let mut nested = self.clone();
    nested.span.start = self.span.start.plus(left.minus(self.offset)?)?;
    nested.span.duration = right.minus(left)?;
    nested.offset = left.minus(span.start)?;
    Ok(Some(nested))
  }

  pub fn sequence_time(&self, source: Time) -> Result<Option<Time>, Error> {
    let range = Span {
      start: self.offset,
      duration: self.span.duration,
    };
    Ok(
      range
        .local(source)?
        .map(|t| self.span.start.plus(t))
        .transpose()?,
    )
  }
}

struct Trace<'a> {
  project: &'a Project,
  wanted: &'a Id,
  users: BTreeSet<Id>,
  remaining: usize,
  uses: Vec<Occurrence>,
}

impl Project {
  /// Authored occurrences include disabled layers and zero-gain sounds.
  /// They describe time mapping, independent of occlusion or opacity.
  pub fn occurrences(&self, id: &Id) -> Result<Vec<Occurrence>, Error> {
    let users = self.dependents(id)?;
    let mut trace = Trace {
      project: self,
      wanted: id,
      users,
      remaining: 65_536,
      uses: vec![],
    };
    for (sequence, entry) in self.entries() {
      let Object::Sequence(s) = &entry.object else {
        continue;
      };
      if !trace.users.contains(sequence) {
        continue;
      }
      for cut in self.cuts(sequence)? {
        trace.record(
          &cut.shot,
          Occurrence {
            sequence: sequence.clone(),
            placement: cut.placement,
            shot: Some(cut.shot.clone()),
            post: None,
            binding: None,
            layers: vec![],
            span: cut.span,
            offset: Time::ZERO,
            enabled: true,
          },
        )?;
      }
      for layer in s.post.iter().filter_map(Effect::overlay) {
        let mut item = Occurrence {
          sequence: sequence.clone(),
          placement: layer.id.clone(),
          shot: None,
          post: Some(sequence.clone()),
          binding: None,
          layers: vec![layer.id.clone()],
          span: layer.span,
          offset: Time::ZERO,
          enabled: layer.visible,
        };
        trace.motion(layer.motion.as_ref(), &item)?;
        item.offset = layer.offset;
        trace.record(&layer.source, item)?;
      }
      for sound in &s.audio {
        trace.record(
          &sound.source,
          Occurrence {
            sequence: sequence.clone(),
            placement: sound.id.clone(),
            shot: None,
            post: None,
            binding: None,
            layers: vec![],
            span: sound.span,
            offset: sound.offset,
            enabled: true,
          },
        )?;
      }
    }
    trace
      .uses
      .sort_by(|a, b| (&a.sequence, a.span.start).cmp(&(&b.sequence, b.span.start)));
    Ok(trace.uses)
  }
}

impl Trace<'_> {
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
      nested.offset = layer.offset.plus(nested.offset)?;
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
      .ok_or_else(|| invalid(self.wanted, "too many placements to expand"))?;
    if id == self.wanted {
      self.uses.push(item);
      return Ok(());
    }
    if !self.users.contains(id) {
      return Ok(());
    }
    match &self.project.get(id)?.object {
      Object::Shot(shot) => {
        self.motion(shot.motion.as_ref(), &item)?;
        for layer in shot.post.iter().filter_map(Effect::overlay) {
          self.layer(&item, layer, Some(id))?;
        }
        item.offset = shot.offset.plus(item.offset)?;
        self.record(&shot.source, item)?;
      }
      Object::Clip(clip) => {
        item.offset = clip.span.start.plus(item.offset)?;
        self.record(&clip.source, item)?;
      }
      Object::Scene2D(scene) | Object::Scene3D(crate::Scene3D { stage: scene, .. }) => {
        for binding in &scene.rig.bindings {
          if let Some(mut cue) = item.intersect(binding.span)? {
            cue.binding = Some(binding.id.clone());
            cue.offset = binding.offset.plus(cue.offset)?;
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
    use crate::Part;
    let Ok(entry) = self.get(&at.object) else {
      return Ok(vec![]);
    };
    if let Object::Sequence(s) = &entry.object {
      if matches!(
        at.part,
        Part::Sound | Part::SoundInput | Part::Gain | Part::AudioOrder
      ) {
        return Ok(
          s.audio
            .iter()
            .filter(|sound| at.item.as_ref().is_none_or(|i| i == &sound.id))
            .map(|sound| Occurrence {
              sequence: at.object.clone(),
              placement: sound.id.clone(),
              shot: None,
              post: None,
              layers: vec![],
              binding: None,
              span: sound.span,
              offset: sound.offset,
              enabled: true,
            })
            .collect(),
        );
      }
      return Ok(
        self
          .cuts(&at.object)?
          .into_iter()
          .filter(|c| at.item.as_ref().is_none_or(|i| i == &c.placement))
          .map(|mut cut| {
            if at.part == Part::Transition
              && let Some(t) = cut.transition
            {
              cut.span.duration = t.duration;
            }
            Occurrence {
              sequence: at.object.clone(),
              placement: cut.placement,
              shot: Some(cut.shot),
              post: None,
              layers: vec![],
              binding: None,
              span: cut.span,
              offset: Time::ZERO,
              enabled: true,
            }
          })
          .collect(),
      );
    }
    let uses = self.occurrences(&at.object)?;
    if let Some(item) = &at.item
      && at.part != Part::Light
      && let Some(stage) = entry.object.stage()
    {
      let Some(layer) = stage.layers.iter().find(|l| &l.id == item) else {
        return Ok(vec![]);
      };
      let mut found = vec![];
      for usage in uses {
        if let Some(mut destination) = usage.intersect(layer.span)? {
          destination.layers.push(layer.id.clone());
          destination.enabled &= layer.visible;
          destination.offset = destination.offset.plus(layer.offset)?;
          found.push(destination);
        }
      }
      return Ok(found);
    }
    Ok(uses)
  }
}
