//! Inverse source navigation for all shot and sound placements in a project.
//! Intersect the actual occupied intervals at every step of the graph.
use crate::{Error, Id, Motion, Object, Project, Span, Time, invalid};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Occurrence {
  pub sequence: Id,
  pub placement: Id,
  /// Audio placements have no enclosing shot.
  pub shot: Option<Id>,
  /// Layer IDs from the outermost scene inward.
  pub layers: Vec<Id>,
  /// Interval in the sequence and the source time at its start.
  pub span: Span,
  pub offset: Time,
  /// Persistent layer visibility. Temporary review controls are irrelevant.
  pub enabled: bool,
}

impl Occurrence {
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
            layers: vec![],
            span: cut.span,
            offset: Time::ZERO,
            enabled: true,
          },
        )?;
      }
      for sound in &s.audio {
        trace.record(
          &sound.source,
          Occurrence {
            sequence: sequence.clone(),
            placement: sound.id.clone(),
            shot: None,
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
        item.offset = shot.offset.plus(item.offset)?;
        self.record(&shot.source, item)?;
      }
      Object::Clip(clip) => {
        item.offset = clip.span.start.plus(item.offset)?;
        self.record(&clip.source, item)?;
      }
      Object::Scene2D(scene) => {
        let end = item.offset.plus(item.span.duration)?;
        for layer in &scene.layers {
          let left = item.offset.max(layer.span.start);
          let right = end.min(layer.span.end()?);
          if left >= right {
            continue;
          }
          let mut nested = item.clone();
          nested.layers.push(layer.id.clone());
          nested.enabled &= layer.visible;
          nested.span.start = item.span.start.plus(left.minus(item.offset)?)?;
          nested.span.duration = right.minus(left)?;
          nested.offset = left.minus(layer.span.start)?;
          self.motion(layer.motion.as_ref(), &nested)?;
          nested.offset = layer.offset.plus(nested.offset)?;
          self.record(&layer.source, nested)?;
        }
      }
      Object::Animation(_) | Object::Media(_) | Object::Sequence(_) => {}
    }
    Ok(())
  }
}
