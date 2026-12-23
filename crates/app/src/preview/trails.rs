//! Each pane keeps one inspection for the picture it actually shows.
//! Orbit, framing the selected part and zoom only reproject the result.
mod focus;
pub(crate) use focus::{Kind as FocusKind, MarkedFocus};
mod offset;
pub(super) mod overview;
use super::{Model, Overlay, Preview};
use crate::job::Job;
use review_core::{Anchor, AnchorSpace, MotionPath, PathRequest, PathScope, Project, Time};
use serde_json::{Value, json};
use std::sync::{
  Arc, OnceLock, Weak,
  atomic::{AtomicBool, Ordering},
};

const SAMPLES: u16 = 192;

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
  focus: OnceLock<Option<focus::Plot>>,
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

/// A bare scene can be present even though there is nothing to trace.
/// Keep this separate from an absent picture or a pending path.
enum Selection<'a> {
  Path(Choice<'a>),
  MissingPart,
  NoCamera,
}

impl<'a> Selection<'a> {
  fn path(self) -> Option<Choice<'a>> {
    match self {
      Self::Path(want) => Some(want),
      Self::MissingPart | Self::NoCamera => None,
    }
  }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Subject {
  Automatic,
  Point,
  Unmatched,
}

struct Choice<'a> {
  graph: &'a Arc<Project>,
  scope: PathScope,
  target: Option<Anchor>,
  at: Time,
  subject: Subject,
  reading: Option<Arc<Reading>>,
}

/// Small, frame-owned data. Do not retain a solved scene or a render
/// surface just to inspect a sparse or between-frame sample.
pub struct Reading {
  scope: PathScope,
  target: Option<Anchor>,
  sample: review_core::PathSample,
  /// Only a paused replacement can bring a new overview along with
  /// its exact sample. Normal frame queues carry no path allocation.
  prepared: Option<Arc<overview::Projection>>,
}

impl Reading {
  fn capture(
    project: &Project,
    picture: &review_core::Picture,
    query: &PathRequest,
    prepared: Option<Arc<overview::Projection>>,
  ) -> Option<Arc<Self>> {
    let sample = project.picture_motion(query, picture).ok()?;
    Some(Arc::new(Self {
      scope: query.scope.clone(),
      target: query.target.clone(),
      sample,
      prepared,
    }))
  }
}

impl Choice<'_> {
  /// Both the immediate sample and the background path must use
  /// exactly the same subject, including an explicit camera-only read.
  fn request(self, samples: Option<u16>) -> PathRequest {
    PathRequest {
      scope: self.scope,
      camera_only: self.target.is_none(),
      target: self.target,
      at: Some(self.at),
      samples,
    }
  }

  fn key(&self) -> Key {
    Key {
      graph: Arc::downgrade(self.graph),
      scope: self.scope.clone(),
      target: self.target.clone(),
    }
  }

  fn matches(&self, key: &Key) -> bool {
    key.graph.ptr_eq(&Arc::downgrade(self.graph))
      && key.scope == self.scope
      && key.target == self.target
  }
}

/// Only a scene exposed by the displayed shot has selectable parts.
/// In the outer shot a filmed insert is a single flat image.
fn selection<'a>(m: &'a Model, p: &'a Preview, reference: bool) -> Option<Selection<'a>> {
  let still = p.latest.as_ref()?;
  if (still.epoch != p.epoch && p.held.is_none()) || !m.observing() {
    return None;
  }
  let Overlay::Scene(_, reading) = &p.image(reference)?.as_ref().ok()?.overlay else {
    return None;
  };
  let graph = p.held.as_ref().map_or(&m.project, |old| &old.project);
  let mut selection = with_project(m, reference, still.at, graph)?;
  if let Selection::Path(want) = &mut selection {
    want.reading = reading
      .as_ref()
      .filter(|r| r.scope == want.scope && r.target == want.target && r.sample.at == want.at)
      .cloned();
  }
  Some(selection)
}

fn choice<'a>(m: &'a Model, p: &'a Preview, reference: bool) -> Option<Choice<'a>> {
  selection(m, p, reference)?.path()
}

fn at_time(m: &Model, reference: bool, time: Time) -> Option<Selection<'_>> {
  with_project(m, reference, time, &m.project)
}

fn with_project<'a>(
  m: &'a Model,
  reference: bool,
  time: Time,
  live: &'a Arc<Project>,
) -> Option<Selection<'a>> {
  let graph = if reference {
    &m.reference.as_ref()?.project
  } else {
    live
  };
  let (scope, at, owner, filming) = if let Some(id) = &m.source {
    let film = graph.filmed_input(id);
    let owner = film.map_or(id, |film| &film.shot.source);
    (
      PathScope::Source { id: id.clone() },
      time,
      owner,
      film.map(|film| (film.id, film.shot)),
    )
  } else {
    let pos = m.path_position(reference, time)?;
    let shot = graph.shot(&pos.cut.shot).ok()?;
    (
      PathScope::Placement {
        sequence: m.sequence.clone()?,
        placement: pos.cut.placement.clone(),
        inside: None,
      },
      pos.at,
      &shot.source,
      Some((&pos.cut.shot, shot)),
    )
  };
  let (target, subject) = subject(m, reference, graph, owner, filming);
  if target.is_none() && filming.is_none() {
    return if reference && m.selected_part().is_some() {
      Some(Selection::MissingPart)
    } else if reference && m.viewpoints() == crate::model::Viewpoints::Film {
      Some(Selection::NoCamera)
    } else {
      None
    };
  }
  Some(Selection::Path(Choice {
    graph,
    scope,
    target,
    at,
    subject,
    reading: None,
  }))
}

/// The selected layer can survive a replacement of the shot's stage.
/// Use the same correspondence as the outline, then measure the
/// same material point or each camera's own tracking anchor. A missing match
/// must not silently fall back to an unrelated tracked layer.
fn subject(
  m: &Model,
  reference: bool,
  graph: &Project,
  owner: &review_core::Id,
  filming: Option<(&review_core::Id, &review_core::Shot)>,
) -> (Option<Anchor>, Subject) {
  let following = filming
    .and_then(|(_, shot)| shot.tracking.as_ref())
    .map(|t| &t.target);
  let Some(part @ (scene, id)) = m.expanded_layer.as_ref() else {
    return (following.cloned(), Subject::Automatic);
  };
  if scene != owner {
    let Some((shot, _)) = filming
      .filter(|(shot, _)| reference && m.project.shot(shot).is_ok_and(|s| s.source == *scene))
    else {
      return (following.cloned(), Subject::Automatic);
    };
    if super::matching_layer(&m.project, graph, shot, part).is_none() {
      return (None, Subject::Unmatched);
    }
  }
  let Some(layer) = graph.get(owner).ok().and_then(|e| e.object.layer(id)) else {
    return (None, Subject::Unmatched);
  };
  let uv = if let Some(mark) = &m.motion_point {
    if !mark.matches(graph, layer) {
      return (None, Subject::Unmatched);
    }
    mark.uv
  } else if let Some(anchor) = following.filter(|a| a.layer == *id) {
    return (Some(anchor.clone()), Subject::Automatic);
  } else {
    [0.5; 2]
  };
  let target = Anchor {
    layer: id.clone(),
    depth: 0.5,
    uv,
    space: if layer.mesh.is_some() {
      AnchorSpace::Surface
    } else {
      AnchorSpace::Rigid
    },
  };
  let kind = if m.motion_point.is_some() {
    Subject::Point
  } else {
    Subject::Automatic
  };
  (Some(target), kind)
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
  /// Adopt the path used to frame this very surface. A superseded
  /// calculation must not overwrite it on the next poll.
  fn adopt(&mut self, want: &Choice<'_>) -> Option<(Key, Arc<overview::Projection>)> {
    let projection = want.reading.as_ref()?.prepared.as_ref()?;
    if self.key.as_ref().is_some_and(|k| want.matches(k))
      && matches!(&self.data,Some(Ok(path)) if Arc::ptr_eq(path,&projection.path))
    {
      return None;
    }
    let key = want.key();
    *self = Self::default();
    self.key = Some(key.clone());
    self.fixed = stationary(&projection.path);
    self.data = Some(Ok(projection.path.clone()));
    Some((key, projection.clone()))
  }

  fn poll(
    &mut self,
    desired: Option<Choice<'_>>,
    playing: bool,
    retain: bool,
    scene: bool,
  ) -> bool {
    let mut changed = false;
    if let Some(result) = Job::take(&mut self.resolving)
      && !self.cancel.load(Ordering::Acquire)
    {
      self.focus.take();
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
      self.focus.take();
      changed = true;
    }
    let Some(want) = desired else { return changed };
    if self.resolving.is_some() {
      return changed;
    }
    let include_time = scene && want.reading.is_none();
    let needs_exact = include_time
      && !playing
      && matches!(&self.data,Some(Ok(path)) if path.samples.binary_search_by_key(&want.at,|s|s.at).is_err());
    if matches && self.data.is_some() && !needs_exact {
      return changed;
    }
    let graph = want.graph.clone();
    self.key = Some(want.key());
    let mut query = want.request(Some(SAMPLES));
    // Both a frame-owned reading and a projected Camera or Canvas mark
    // supply their own exact time. Keep navigation on a stable grid.
    if !include_time {
      query.at = None;
    }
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
  pub unmatched: bool,
  pub marked: bool,
  pub fixed: bool,
  reading: Option<Arc<Reading>>,
}

impl Trail {
  /// Optical distance and defocus belong to the actual target and
  /// taking camera. The observer spacing affects neither value.
  pub fn point_depth(&self, p: &Preview, reference: bool) -> Option<review_core::PointDepth> {
    let point = self.exact()?.point.as_ref()?;
    if !self.show_part || !point.active {
      return None;
    }
    let Overlay::Scene(guides, _) = &p.image(reference)?.as_ref().ok()?.overlay else {
      return None;
    };
    Some(guides.point_depth(point.world))
  }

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
impl Key {
  fn reuse(&mut self, old: &Arc<Project>, want: &Choice<'_>) {
    if self.graph.ptr_eq(&Arc::downgrade(old))
      && self.scope == want.scope
      && self.target == want.target
    {
      self.graph = Arc::downgrade(want.graph);
    }
  }
}

impl Trails {
  /// The entire active shot, including its motion, survived the edit.
  /// Transfer the numeric path and its projected bounds together.
  pub(super) fn reuse(&mut self, m: &Model, p: &mut Preview, old: &Arc<Project>) {
    if !(m.observing() && m.motion_trails || focus::working(m, p).is_some()) {
      return;
    }
    let Some(want) = p.at().and_then(|at| at_time(m, false, at)?.path()) else {
      return;
    };
    if let Some(key) = &mut self.panes[0].key {
      key.reuse(old, &want);
    }
    p.framing.reuse(old, &want);
  }

  pub fn path_message(&self, m: &Model, p: &Preview, reference: bool) -> Option<&str> {
    let want = match selection(m, p, reference)? {
      Selection::MissingPart => return Some("No match"),
      Selection::NoCamera => return Some("No camera path in A"),
      Selection::Path(want) => want,
    };
    let pane = &self.panes[usize::from(reference)];
    if !want.matches(pane.key.as_ref()?) {
      return None;
    }
    pane.data.as_ref()?.as_ref().err().map(String::as_str)
  }

  pub fn poll(&mut self, m: &Model, p: &mut Preview, playing: bool) -> bool {
    let mut changed = false;
    for reference in [false, true] {
      let pane = &mut self.panes[usize::from(reference)];
      let desired = if !m.observing() && !reference {
        focus::working(m, p)
      } else if m.motion_trails && m.guides {
        choice(m, p, reference)
      } else {
        None
      };
      if let Some((key, projection)) = desired.as_ref().and_then(|want| pane.adopt(want)) {
        p.framing.adopt(reference, key, projection);
        changed = true;
        continue;
      }
      let retain = m.motion_trails
        && m.observing()
        && (m.viewpoints() == crate::model::Viewpoints::Film || m.selected_part().is_some())
        && (!reference || m.reference.is_some());
      changed |= pane.poll(desired, playing, retain, m.observing());
    }
    // Compute the numeric overlay once per path. It has no independent
    // render job and never runs the pose solver during paint.
    let pane = &self.panes[0];
    if pane.focus.get().is_none()
      && let Some(Ok(path)) = &pane.data
      && let Some(want) = focus::working(m, p)
      && pane.key.as_ref().is_some_and(|key| want.matches(key))
    {
      pane
        .focus
        .get_or_init(|| focus::Plot::build(want.graph, path));
      changed = true;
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
      unmatched: desired.subject == Subject::Unmatched,
      marked: desired.subject == Subject::Point,
    })
  }

  pub fn status(&self, m: &Model, p: &Preview) -> Value {
    let side = |reference: bool| {
      let pane = &self.panes[usize::from(reference)];
      let Some(trail) = self.get(m, p, reference) else {
        if !m.motion_trails || !m.guides {
          return Value::Null;
        }
        match selection(m, p, reference) {
          Some(Selection::MissingPart) => {
            return json!({
              "pending":false,"unmatched":true,"show_part":false,"source":m.source,
              "samples":0,"target":null,"exact":null,"marked":false,"point_depth":null
            });
          }
          Some(Selection::Path(_)) => {}
          _ => return Value::Null,
        }
        let error = self.path_message(m, p, reference);
        return json!({"pending":error.is_none(),"error":error});
      };
      let path = &trail.data;
      let exact = trail.exact();
      json!({"pending":pane.resolving.is_some(),"scope":path.scope,"shot":path.shot,"source":path.source,
        "at":trail.at,"span":path.span,"target":path.target,"show_part":trail.show_part,
        "unmatched":trail.unmatched,"marked":trail.marked,"point_depth":trail.point_depth(p,reference),
        "samples":path.samples.len(),"sparse":path.sparse,"exact":exact})
    };
    json!({"enabled":m.motion_trails,"point":m.motion_point,"offset":self.point_offset(m,p),
      "a":side(true),"b":side(false)})
  }
}
