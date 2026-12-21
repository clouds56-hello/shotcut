//! Each pane keeps one inspection for the picture it actually shows.
//! Orbit, framing the selected part and zoom only reproject the result.
pub(super) mod overview;
use super::{Model, Overlay, Preview};
use crate::job::Job;
use review_core::{Anchor, AnchorSpace, MotionPath, PathRequest, PathScope, Project, Time};
use serde_json::{Value, json};
use std::sync::{
  Arc, Weak,
  atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub struct Trails {
  panes: [Pane; 2],
}

#[derive(Default)]
struct Pane {
  key: Option<Key>,
  resolving: Option<Job<Option<MotionPath>>>,
  cancel: Arc<AtomicBool>,
  fixed: bool,
  data: Option<Result<Arc<MotionPath>, String>>,
}

impl Drop for Pane {
  fn drop(&mut self) {
    self.cancel.store(true, Ordering::Release)
  }
}

#[derive(Clone)]
struct Key {
  graph: Weak<Project>,
  scope: PathScope,
  target: Option<Anchor>,
}

struct Choice<'a> {
  graph: &'a Arc<Project>,
  scope: PathScope,
  target: Option<Anchor>,
  at: Time,
  reading: Option<Arc<Reading>>,
}

/// Small, frame-owned data. Do not retain a solved scene or a render
/// surface just to inspect a sparse or between-frame sample.
pub struct Reading {
  scope: PathScope,
  target: Option<Anchor>,
  sample: review_core::PathSample,
}

impl Reading {
  pub(super) fn capture(
    project: &Project,
    picture: &review_core::Picture,
    query: &PathRequest,
  ) -> Option<Arc<Self>> {
    let sample = project.picture_motion(query, picture).ok()?;
    Some(Arc::new(Self {
      scope: query.scope.clone(),
      target: query.target.clone(),
      sample,
    }))
  }
}

impl Choice<'_> {
  fn matches(&self, key: &Key) -> bool {
    key.graph.ptr_eq(&Arc::downgrade(self.graph))
      && key.scope == self.scope
      && key.target == self.target
  }
}

/// Only a scene exposed by the displayed shot has selectable parts.
/// In the outer shot a filmed insert is a single flat image.
fn choice<'a>(m: &'a Model, p: &Preview, reference: bool) -> Option<Choice<'a>> {
  let still = p.latest.as_ref()?;
  if still.epoch != p.epoch || !m.observing() {
    return None;
  }
  let Overlay::Scene(_, reading) = &p.image(reference)?.as_ref().ok()?.overlay else {
    return None;
  };
  let mut want = at_time(m, reference, still.at)?;
  want.reading = reading
    .as_ref()
    .filter(|r| r.scope == want.scope && r.target == want.target && r.sample.at == want.at)
    .cloned();
  Some(want)
}

fn at_time(m: &Model, reference: bool, time: Time) -> Option<Choice<'_>> {
  let graph = if reference {
    &m.reference.as_ref()?.project
  } else {
    &m.project
  };
  let (scope, at, owner, shot) = if let Some(id) = &m.source {
    let film = graph.filmed_input(id);
    let owner = film.map_or(id, |film| &film.shot.source);
    (
      PathScope::Source { id: id.clone() },
      time,
      owner,
      film.map(|film| film.shot),
    )
  } else {
    let pos = m.position_at(reference, time)?.ok()?;
    let shot = graph.shot(&pos.cut.shot).ok()?;
    (
      PathScope::Placement {
        sequence: m.sequence.clone()?,
        placement: pos.cut.placement.clone(),
        inside: None,
      },
      pos.at,
      &shot.source,
      Some(shot),
    )
  };
  let following = shot
    .and_then(|s| s.tracking.as_ref())
    .map(|track| &track.target);
  let target = if let Some((_, id)) = m
    .expanded_layer
    .as_ref()
    .filter(|(scene, _)| scene == owner)
  {
    let stage = graph.get(owner).ok()?.object.stage()?;
    let part = stage.layers.iter().find(|l| l.id == *id);
    part.map(|layer| {
      following
        .filter(|a| a.layer == *id)
        .cloned()
        .unwrap_or_else(|| Anchor {
          layer: id.clone(),
          depth: 0.5,
          uv: [0.5; 2],
          space: if layer.mesh.is_some() {
            AnchorSpace::Surface
          } else {
            AnchorSpace::Rigid
          },
        })
    })
  } else {
    following.cloned()
  };
  if target.is_none() && shot.is_none() {
    return None;
  }
  Some(Choice {
    graph,
    scope,
    target,
    at,
    reading: None,
  })
}

fn stationary(path: &MotionPath) -> bool {
  let Some(first) = path.samples.first() else {
    return false;
  };
  let Some(start) = first.camera else {
    return false;
  };
  path.samples.iter().skip(1).all(|sample| match first.eye {
    Some(eye) => sample.eye == Some(eye),
    // A parallel beam's displayed handle also moves when its direction changes.
    None => sample
      .camera
      .is_some_and(|c| c.pivot() == start.pivot() && c.pitch == start.pitch && c.yaw == start.yaw),
  })
}

impl Pane {
  fn poll(&mut self, desired: Option<Choice<'_>>, playing: bool, retain: bool) -> bool {
    let mut changed = false;
    if let Some(result) = Job::take(&mut self.resolving)
      && !self.cancel.load(Ordering::Acquire)
    {
      self.data = match result {
        Ok(Some(path)) => {
          self.fixed = stationary(&path);
          Some(Ok(Arc::new(path)))
        }
        Ok(None) => None,
        Err(error) => Some(Err(format!("{error:#}"))),
      };
      changed = true;
    }
    // A changed orbit briefly has no current surface. Retain the
    // bounded numeric path and check it against the next actual picture.
    if desired.is_none() && retain {
      return changed;
    }
    let matches = desired
      .as_ref()
      .is_some_and(|d| self.key.as_ref().is_some_and(|k| d.matches(k)));
    if !matches && self.key.take().is_some() {
      self.cancel.store(true, Ordering::Release);
      self.data = None;
      changed = true;
    }
    let Some(want) = desired else { return changed };
    if self.resolving.is_some() {
      return changed;
    }
    let needs_exact = want.reading.is_none()
      && !playing
      && matches!(&self.data,Some(Ok(path)) if path.samples.binary_search_by_key(&want.at,|s|s.at).is_err());
    if matches && self.data.is_some() && !needs_exact {
      return changed;
    }
    let graph = want.graph.clone();
    let query = PathRequest {
      scope: want.scope,
      target: want.target,
      at: Some(want.at),
      samples: Some(192),
    };
    self.key = Some(Key {
      scope: query.scope.clone(),
      target: query.target.clone(),
      graph: Arc::downgrade(&graph),
    });
    self.cancel = Arc::default();
    let cancel = self.cancel.clone();
    self.resolving = Some(Job::start(move || {
      Ok(graph.motion_path_while(&query, || !cancel.load(Ordering::Acquire))?)
    }));
    true
  }
}

#[derive(Clone)]
pub struct Trail {
  pub data: Arc<MotionPath>,
  pub at: Time,
  pub show_part: bool,
  pub fixed: bool,
  reading: Option<Arc<Reading>>,
}

impl Trail {
  pub fn exact(&self) -> Option<&review_core::PathSample> {
    if let Some(value) = &self.reading {
      return Some(&value.sample);
    }
    let sample = self
      .data
      .samples
      .binary_search_by_key(&self.at, |s| s.at)
      .ok()?;
    self.data.samples.get(sample)
  }
}
impl Trails {
  pub fn error(&self, m: &Model, p: &Preview, reference: bool) -> Option<&str> {
    let pane = &self.panes[usize::from(reference)];
    if !choice(m, p, reference)?.matches(pane.key.as_ref()?) {
      return None;
    }
    pane.data.as_ref()?.as_ref().err().map(String::as_str)
  }

  pub fn poll(&mut self, m: &Model, p: &mut Preview, playing: bool) -> bool {
    let mut changed = false;
    for reference in [false, true] {
      let pane = &mut self.panes[usize::from(reference)];
      let desired = if m.motion_trails && m.guides {
        choice(m, p, reference)
      } else {
        None
      };
      let retain = m.motion_trails
        && m.observing()
        && (m.viewpoints() == crate::model::Viewpoints::Film || m.selected_part().is_some())
        && (!reference || m.reference.is_some());
      changed |= pane.poll(desired, playing, retain);
    }
    if changed {
      p.framing.sync(&self.panes, m);
    }
    // The playing queue drains naturally. A pause may land on an older
    // buffered picture just after the path arrived. Refresh that instant
    // once, including when P was switched off during playback.
    if !playing
      && m.observing()
      && p.latest.as_ref().is_some_and(|shown| {
        shown.epoch == p.epoch
          && shown.at == m.current()
          && shown.framing_generation != p.framing.generation
      })
    {
      p.advance_epoch();
      p.request(m, super::FrameChange::Continue, false);
      changed = true;
    }
    changed
  }
  pub fn get(&self, m: &Model, p: &Preview, reference: bool) -> Option<Trail> {
    if !m.motion_trails || !m.guides {
      return None;
    }
    let pane = &self.panes[usize::from(reference)];
    let desired = choice(m, p, reference)?;
    if !desired.matches(pane.key.as_ref()?) {
      return None;
    }
    let data = pane.data.as_ref()?.as_ref().ok()?.clone();
    let show_part = data.target.as_ref().is_some_and(|a| {
      reference && m.archived_sequence().is_some()
        || m
          .visibility
          .mask(desired.graph, &data.source)
          .visible(&a.layer)
    });
    Some(Trail {
      data,
      at: desired.at,
      reading: desired.reading,
      fixed: pane.fixed,
      show_part,
    })
  }

  pub fn status(&self, m: &Model, p: &Preview) -> Value {
    let side = |reference: bool| {
      let pane = &self.panes[usize::from(reference)];
      let Some(trail) = self.get(m, p, reference) else {
        if !m.motion_trails || !m.guides || choice(m, p, reference).is_none() {
          return Value::Null;
        }
        let error = self.error(m, p, reference);
        return json!({"pending":error.is_none(),"error":error});
      };
      let path = &trail.data;
      let exact = trail.exact();
      json!({"pending":pane.resolving.is_some(),"scope":path.scope,"shot":path.shot,"source":path.source,
        "at":trail.at,"span":path.span,"target":path.target,"show_part":trail.show_part,
        "samples":path.samples.len(),"sparse":path.sparse,"exact":exact})
    };
    json!({"enabled":m.motion_trails,"a":side(true),"b":side(false)})
  }
}
