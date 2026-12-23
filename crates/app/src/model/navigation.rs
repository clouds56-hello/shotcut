//! A library selection starts a new inspection. Following links keeps
//! a route back to each time and selection. The main timeline stays live
//! and uses its existing placement anchor during project updates.
use super::*;
use std::collections::BTreeMap;

const MAX_PARENTS: usize = 64;

pub struct KeySteps {
  pub reached: usize,
  pub previous: Option<(Time, Option<Id>)>,
  pub next: Option<(Time, Option<Id>)>,
}

impl Model {
  /// Resolve an authored shot key on the parked sequence clock.
  pub fn timeline_key_at(&self, cut: &Cut, local: Time) -> Time {
    let end = cut.span.end().unwrap_or(cut.span.start);
    let at = cut.span.start.boundary_plus(local).unwrap_or(end);
    if at >= end {
      last_frame_before(end, self.sequence_step()).max(cut.span.start)
    } else {
      at
    }
  }
}
/// The shot being inspected can lag the requested position or originate
/// from an earlier working snapshot. Resolve its keys in that same cut.
pub(crate) struct PictureClock<'a> {
  pub model: &'a Model,
  pub project: &'a Project,
  pub at: Time,
  pub cut: Option<&'a Cut>,
}

impl PictureClock<'_> {
  /// The terminal key can land earlier than a subframe key. Search
  /// the ordered prefix and merge the terminal visit on the view clock.
  /// This also keeps an endpoint outside a filmed trim out of the count.
  pub fn key_steps<K>(
    &self,
    owner: &Id,
    span: review_core::Span,
    local: Time,
    keys: &[K],
    at: impl Fn(&K) -> Time,
  ) -> KeySteps {
    let terminal = keys.last().filter(|key| at(key) == span.duration);
    let ordered = &keys[..keys.len() - usize::from(terminal.is_some())];
    let left = ordered.partition_point(|key| at(key) < local);
    let mut reached = ordered.partition_point(|key| at(key) <= local);
    let current = self.at;
    let resolve = |key: &K, exclusive| {
      self.key_position(owner, span.start.boundary_plus(at(key)).ok()?, exclusive)
    };
    let mut previous = left
      .checked_sub(1)
      .and_then(|i| resolve(&ordered[i], false))
      .filter(|(t, _)| *t < current);
    let mut next = ordered
      .get(reached)
      .and_then(|key| resolve(key, false))
      .filter(|(t, _)| *t > current);
    if let Some(end) = terminal.and_then(|key| resolve(key, true)) {
      reached += usize::from(end.0 <= current);
      if end.0 < current && previous.as_ref().is_none_or(|p| p.0 < end.0) {
        previous = Some(end);
      } else if end.0 > current && next.as_ref().is_none_or(|p| end.0 < p.0) {
        next = Some(end);
      }
    }
    KeySteps {
      reached,
      previous,
      next,
    }
  }

  /// Resolve an authored key in the current inspector. Scene layers live on
  /// the shot's input clock, whereas its camera and overlays use local time.
  /// Stop at the last playable sample when the final key is exclusive.
  fn key_position(&self, owner: &Id, at: Time, exclusive: bool) -> Option<(Time, Option<Id>)> {
    let film = self
      .model
      .source
      .as_ref()
      .and_then(|id| self.project.filmed_input(id));
    let (root, origin, placement) = if let Some(id) = &self.model.source {
      (film.map_or(id, |f| f.id), Time::ZERO, None)
    } else if self.model.sequence.as_ref() == Some(owner) {
      (owner, Time::ZERO, None)
    } else {
      let cut = self.cut?;
      (&cut.shot, cut.span.start, Some(cut.placement.clone()))
    };
    let local = if root == owner {
      at
    } else {
      let shot = self.project.shot(root).ok()?;
      if &shot.source != owner {
        return None;
      }
      shot
        .time_map
        .first_at(at.boundary_since(shot.offset).ok()?)
        .ok()??
    };
    let (local, end) = if let Some(f) = film {
      (local.boundary_since(f.span.start).ok()?, f.span.duration)
    } else {
      (local, self.project.duration(root).ok()??)
    };
    if local > end || (local == end && !exclusive) {
      return None;
    }
    let target = origin.boundary_plus(local).ok()?;
    let time = if exclusive {
      last_frame_before(target, self.model.step()).max(origin)
    } else {
      target
    };
    Some((time, placement))
  }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Detail {
  #[serde(skip_serializing_if = "Option::is_none")]
  performance: Option<PerformanceView>,
  layer: Option<(Id, Id)>,
  framed: bool,
  clip_view: ClipView,
  guides: Option<bool>,
  trails: Option<bool>,
  #[serde(skip_serializing_if = "Option::is_none")]
  motion_point: Option<MotionPoint>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Parent {
  source: Id,
  at: Time,
  scope: Scope,
  detail: Detail,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Navigation {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(super) performance: Option<PerformanceView>,
  pub(super) parts: super::parts::PartNavigation,
  pub lens_curves: bool,
  poses: BTreeMap<Id, [f64; 3]>,
  modes: BTreeMap<Id, Mode>,
  parents: Vec<Parent>,
  parked: Detail,
  tabs: BTreeMap<Id, TabPosition>,
  /// Only a live update carries a temporary repeat to a replacement window.
  #[serde(skip)]
  pub(crate) shot_loops: BTreeMap<Id, Id>,
}

/// A background tab holds only local review choices. Resolve the shot
/// against the latest graph on return, including a moved dissolve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TabPosition {
  at: Time,
  anchor: Option<(Id, Time)>,
  mode: Mode,
  observer: [f64; 3],
  detail: Detail,
  lanes: Option<(Id, Option<Id>)>,
  viewport: [f32; 2],
}

impl Navigation {
  pub fn same_tabs(&self, other: &Self) -> bool {
    self.performance == other.performance
      && self.tabs == other.tabs
      && self.shot_loops == other.shot_loops
      && self.lens_curves == other.lens_curves
  }
}

impl Model {
  pub fn follow_playhead(&mut self) {
    self.viewport.follow(crate::timeline::fraction(self));
  }

  pub(super) fn park_tab(&mut self) {
    let Some(sequence) = self.sequence.as_ref().filter(|_| !self.reference_only()) else {
      return;
    };
    let position = TabPosition {
      at: self.at,
      anchor: self.anchor(),
      mode: self.mode,
      observer: [self.observer.yaw, self.observer.pitch, self.observer.zoom],
      detail: if self.source.is_none() {
        self.detail()
      } else {
        self.navigation.parked.clone()
      },
      lanes: self
        .scene_lanes
        .as_ref()
        .map(|s| (s.tracks.scene.clone(), s.tracks.branch.clone())),
      viewport: [self.viewport.zoom, self.viewport.start],
    };
    // Reopening a deleted A-only sequence first visits its live tab.
    // The signed workspace can already hold the live tab's real pose.
    self
      .navigation
      .tabs
      .entry(sequence.clone())
      .or_insert(position);
  }

  pub(super) fn resume_tab(&mut self) -> bool {
    let saved = self
      .sequence
      .as_ref()
      .and_then(|id| self.navigation.tabs.remove(id));
    let known = saved.is_some();
    self.lane_notice = None;
    self.scene_lanes = None;
    let detail = if let Some(saved) = saved {
      self.restore_anchor(saved.anchor, saved.at);
      self.mode = saved.mode;
      let [yaw, pitch, zoom] = saved.observer;
      let pose = Observer {
        yaw,
        pitch,
        zoom,
        ..Default::default()
      };
      self.observer = if pose.valid() {
        pose
      } else {
        Observer::default()
      };
      self.viewport =
        crate::timeline::Viewport::new(saved.viewport[0], saved.viewport[1]).unwrap_or_default();
      if let Some((scene, branch)) = saved.lanes {
        self.restore_lanes(scene, branch);
      }
      saved.detail
    } else {
      self.at = Time::ZERO;
      self.inspect_outgoing = None;
      self.mode = Mode::Camera;
      self.observer = Observer::default();
      self.viewport = Default::default();
      Detail {
        guides: Some(true),
        trails: Some(false),
        ..Default::default()
      }
    };
    // An agent can remove a sequence while an independent source is
    // open. Park the new tab behind that source without touching it.
    if self.source.is_some() {
      self.navigation.parked = detail;
    } else {
      self.restore_detail(detail);
      self.reveal_part();
    }
    self.reconcile_shot_loop();
    self.follow_playhead();
    known
  }

  pub fn select_sequence(&mut self, id: Id) -> Result<()> {
    if !self.reference_only() && self.sequence.as_ref() == Some(&id) {
      return self.select_source(None);
    }
    let cuts = self.project.cuts(&id)?;
    self.park_tab();
    self.select_source(None)?;
    self.parked = None;
    self.sequence = Some(id);
    self.cuts = cuts;
    self.choose_alignment();
    self.rebuild_tracks()?;
    self.resume_tab();
    Ok(())
  }
}

/// A viewpoint belongs to the object being inspected. The sequence
/// and every input keep different local angles in the workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Viewpoints {
  Film,
  FlatSet,
  SpatialSet,
  Studio,
  Original,
  Plot,
}

impl Viewpoints {
  pub fn of(project: &Project, id: &Id) -> Self {
    let Ok(entry) = project.get(id) else {
      return Self::Original;
    };
    match &entry.object {
      Object::Shot(_) => Self::Film,
      Object::Clip(clip) if project.shot(&clip.source).is_ok() => Self::Film,
      Object::Scene2D(_) => Self::FlatSet,
      Object::Scene3D(_) => Self::SpatialSet,
      Object::Geometry(_) => Self::Studio,
      _ if is_picture(project, id) => Self::Original,
      _ => Self::Plot,
    }
  }

  pub fn modes(self) -> &'static [Mode] {
    match self {
      Self::Film => &[Mode::Camera, Mode::Canvas, Mode::Scene],
      Self::FlatSet | Self::SpatialSet => &[Mode::Canvas, Mode::Scene],
      Self::Studio => &[Mode::Scene],
      Self::Original => &[Mode::Camera],
      Self::Plot => &[],
    }
  }

  pub fn default_mode(self) -> Mode {
    match self {
      Self::FlatSet => Mode::Canvas,
      Self::SpatialSet | Self::Studio => Mode::Scene,
      _ => Mode::Camera,
    }
  }

  /// Only a picture can fall back to another viewpoint. Sound and curves
  /// do not have a frame to identify in the A/B caption.
  pub fn fallback(self, requested: Mode) -> Option<Mode> {
    (!self.modes().is_empty() && !self.modes().contains(&requested)).then(|| self.default_mode())
  }

  pub fn effective(self, requested: Mode) -> Mode {
    if self.modes().contains(&requested) {
      requested
    } else {
      self.default_mode()
    }
  }

  fn observer(self) -> Observer {
    match self {
      Self::Studio | Self::SpatialSet => Model::asset_pose(),
      Self::FlatSet | Self::Original | Self::Plot => Observer {
        include_camera: false,
        ..Observer::default()
      },
      Self::Film => Observer::default(),
    }
  }
}

fn valid_source(project: &Project, id: &Id) -> bool {
  project
    .get(id)
    .is_ok_and(|e| !matches!(e.object, Object::Sequence(_)))
}

fn asset_camera([yaw, pitch, zoom]: [f64; 3]) -> Observer {
  Observer {
    yaw,
    pitch,
    zoom,
    include_camera: false,
    spread: 0.,
    focus: None,
    overview: None,
  }
}

impl Model {
  pub fn asset_pose() -> Observer {
    asset_camera([-28., 18., 1.25])
  }
  pub fn viewpoints(&self) -> Viewpoints {
    self
      .source
      .as_ref()
      .map_or(Viewpoints::Film, |id| Viewpoints::of(&self.project, id))
  }

  pub fn view_mode(&self) -> Mode {
    let Some(id) = &self.source else {
      return self.mode;
    };
    let views = self.viewpoints();
    self
      .navigation
      .modes
      .get(id)
      .copied()
      .map_or_else(|| views.default_mode(), |mode| views.effective(mode))
  }

  pub fn set_view_mode(&mut self, mode: Mode) -> Result<()> {
    let views = self.viewpoints();
    ensure!(
      views.modes().contains(&mode),
      "This input has no {:?} view",
      mode
    );
    if let Some(id) = &self.source {
      if mode == views.default_mode() {
        self.navigation.modes.remove(id);
      } else {
        self.navigation.modes.insert(id.clone(), mode);
      }
    } else {
      self.mode = mode;
    }
    Ok(())
  }

  pub fn observing(&self) -> bool {
    self.view_mode() == Mode::Scene
  }

  /// A saved point belongs to the inspected part. A source comparison
  /// that already has a dedicated guide keeps that guide and its setting.
  pub fn picture_point(&self) -> bool {
    self.motion_point.is_some()
      && self.expanded_layer.is_some()
      && !self.reference_only()
      && !self.preview_pair()
      && match self.view_mode() {
        Mode::Scene => false,
        Mode::Canvas => true,
        Mode::Camera => {
          self.viewpoints() == Viewpoints::Film
            && (self.clip_view == ClipView::Original || self.suggestion().is_none())
        }
      }
  }

  pub fn point_scale(&self) -> Option<crate::magnify::Scale> {
    self
      .motion_point
      .as_ref()?
      .follow
      .filter(|scale| *scale != crate::magnify::Scale::Fit && self.picture_point())
  }

  pub fn stop_following(&mut self) {
    if let Some(point) = self.motion_point.as_mut() {
      point.follow = None;
    }
  }

  pub fn camera_point(&self) -> bool {
    self.view_mode() == Mode::Camera && self.picture_point()
  }

  pub fn guide_view(&self) -> bool {
    self.shot_camera_pair()
      || self.shot_original_pair()
      || self.observing()
      || self.picture_point()
      || self.view_mode() == Mode::Canvas && self.viewpoints() == Viewpoints::Film
  }

  pub fn pose(&self) -> Observer {
    if let Some(id) = &self.source {
      let mut pose = self.viewpoints().observer();
      pose.spread = self.observer.spread;
      if let Some([yaw, pitch, zoom]) = self.navigation.poses.get(id).copied() {
        pose.yaw = yaw;
        pose.pitch = pitch;
        pose.zoom = zoom;
      }
      pose
    } else {
      self.observer
    }
  }
  pub fn set_pose(&mut self, pose: Observer) {
    if let Some(id) = &self.source {
      self
        .navigation
        .poses
        .insert(id.clone(), [pose.yaw, pose.pitch, pose.zoom]);
    } else {
      self.observer = pose
    }
  }
  pub fn reset_pose(&mut self) {
    self.observer.spread = 0.;
    if let Some(id) = &self.source {
      self.navigation.poses.remove(id);
    } else {
      self.observer = Observer::default();
    }
  }
  /// A source may have been shortened since this route was parked.
  /// Use the same local clock that back() restores before indexing.
  pub fn back_target(&self) -> Option<(&Id, Option<Time>)> {
    self.source.as_ref()?;
    if let Some(parent) = self.navigation.parents.last() {
      let end = self.project.duration(&parent.source).ok()?;
      let time = end.map(|duration| {
        if parent.at < duration {
          parent.at
        } else {
          last_frame_before(duration, unindexed_step())
        }
      });
      return Some((&parent.source, time));
    }
    Some((
      self.sequence.as_ref()?,
      (self.total() > Time::ZERO).then_some(self.at),
    ))
  }

  pub fn parent_id(&self) -> Option<&Id> {
    self.navigation.parents.last().map(|p| &p.source)
  }
  pub fn source_path(&self) -> Vec<&Id> {
    self
      .navigation
      .parents
      .iter()
      .map(|p| &p.source)
      .chain(self.source.iter())
      .collect()
  }

  fn detail(&self) -> Detail {
    Detail {
      performance: self.performance().cloned(),
      layer: self.expanded_layer.clone(),
      framed: self.frame_layer,
      clip_view: self.clip_view,
      guides: Some(self.guides),
      trails: Some(self.motion_trails),
      motion_point: self.motion_point.clone(),
    }
  }
  fn restore_detail(&mut self, detail: Detail) {
    self.navigation.performance = detail.performance.filter(|v| {
      self.source.as_ref() == Some(v.link.target()) && v.link.input_time(&self.project).is_some()
    });
    self.guides = detail.guides.unwrap_or(self.guides);
    self.motion_trails = detail.trails.unwrap_or(self.motion_trails);
    self.clip_view = if self.suggestion().is_some() {
      detail.clip_view
    } else {
      ClipView::Original
    };
    self.expanded_layer = detail.layer.filter(|(s, l)| {
      self
        .project
        .get(s)
        .ok()
        .and_then(|e| e.object.layer(l))
        .is_some()
    });
    self.motion_point = detail.motion_point.filter(|point| {
      self
        .expanded_layer
        .as_ref()
        .and_then(|(scene, layer)| self.project.get(scene).ok()?.object.layer(layer))
        .is_some_and(|part| point.matches(&self.project, part))
    });
    self.frame_layer = detail.framed && self.expanded_layer.is_some();
  }

  fn open_source(&mut self, id: Id, at: Time, follow: bool) -> Result<()> {
    let scope =
      Scope::of(&self.project.get(&id)?.object).context("select an asset, clip, scene or shot")?;
    if !follow {
      self.navigation.parents.clear();
    }
    if self.source.as_ref() != Some(&id) {
      if let Some(source) = self.source.clone() {
        if follow {
          if let Some(index) = self.navigation.parents.iter().position(|p| p.source == id) {
            self.navigation.parents.truncate(index);
          } else {
            if self.navigation.parents.len() >= MAX_PARENTS {
              self.navigation.parents.remove(0);
            }
            self.navigation.parents.push(Parent {
              source,
              at: self.source_at,
              scope: self.scope,
              detail: self.detail(),
            });
          }
        }
      } else {
        self.navigation.parked = self.detail();
      }
      self.restore_detail(Detail::default());
    }
    self.navigation.performance = None;
    self.source = Some(id);
    self.table_space = Default::default();
    self.cadence = None;
    self.scope = scope;
    self.map_occurrences();
    self.seek(at);
    Ok(())
  }

  pub fn select_source(&mut self, id: Option<Id>) -> Result<()> {
    if let Some(id) = id {
      return self.open_source(id, Time::ZERO, false);
    }
    self.navigation.parents.clear();
    if self.source.take().is_some() {
      let parked = std::mem::take(&mut self.navigation.parked);
      self.restore_detail(parked);
      self.reveal_part();
    }
    self.source_at = Time::ZERO;
    self.cadence = None;
    self.map_occurrences();
    Ok(())
  }

  pub fn inspect_input(&mut self, id: Id, at: Time) -> Result<()> {
    self.open_source(id, at, true)
  }

  pub fn back(&mut self) -> Result<()> {
    if let Some(parent) = self.navigation.parents.pop() {
      self.source = Some(parent.source);
      self.cadence = None;
      self.scope = parent.scope;
      self.map_occurrences();
      self.seek(parent.at);
      self.restore_detail(parent.detail);
      self.reveal_part();
      Ok(())
    } else {
      self.select_source(None)
    }
  }

  /// Ignore missing assets and stale point-of-view settings in a local
  /// workspace. On deletion keep the closest surviving source visible.
  pub fn reconcile_navigation(&mut self) -> Result<()> {
    self.navigation.parts.reconcile(&self.project);
    self
      .navigation
      .tabs
      .retain(|id, _| self.project.sequence(id).is_ok());
    self.navigation.shot_loops.retain(|sequence, placement| {
      self.project.placement(sequence, placement).is_ok()
        || self.parked.is_some()
          && self.sequence.as_ref() == Some(sequence)
          && self
            .reference
            .as_ref()
            .is_some_and(|a| a.project.placement(sequence, placement).is_ok())
    });
    self.reconcile_shot_loop();
    self.navigation.poses.retain(|id, pose| {
      Viewpoints::of(&self.project, id)
        .modes()
        .contains(&Mode::Scene)
        && asset_camera(*pose).valid()
    });
    self.navigation.modes.retain(|id, mode| {
      let views = Viewpoints::of(&self.project, id);
      views.modes().contains(mode) && views.default_mode() != *mode
    });
    self.navigation.parents.truncate(MAX_PARENTS);
    self
      .navigation
      .parents
      .retain(|parent| valid_source(&self.project, &parent.source));
    if self
      .source
      .as_ref()
      .is_some_and(|id| !valid_source(&self.project, id))
    {
      self.back()?;
    }
    if self.source.is_none() {
      self.navigation.parents.clear();
    }
    self.restore_detail(self.detail());
    Ok(())
  }
}
