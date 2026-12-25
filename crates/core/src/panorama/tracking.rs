//! A tracking pass belongs to the original recording, in its locked frame
//! of reference. Bounds are for picking. Aim includes camera damping and
//! can differ from the center of the bounds, especially in a turn.
mod aim;
mod zoom;
use crate::{
  Camera, Content, Easing, Error, Horizon, Id, MediaKind, Panorama, PanoramaZoom, Projection, Size,
  Span, Time, invalid,
};
use serde::{Deserialize, Serialize};
use std::{
  collections::{BTreeMap, BTreeSet},
  sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanoramaFollow {
  Ahead,
  Person(u32),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanoramaTracking {
  pub span: Span,
  /// Easing applies to the taking directions only. Bounds stay on the
  /// observation clock for hit testing and never ease through a detection.
  #[serde(default, skip_serializing_if = "linear")]
  pub easing: Easing,
  /// Each list holds chronological, disjoint runs of one reviewed subject.
  /// The first number identifies the subject. Raw samples retain their
  /// original numbers so existing shots and monitor picks keep working.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub subjects: Vec<Vec<u32>>,
  pub frames: Arc<[FollowFrame]>,
}
fn linear(value: &Easing) -> bool {
  *value == Easing::Linear
}

impl PartialEq for PanoramaTracking {
  fn eq(&self, other: &Self) -> bool {
    self.span == other.span
      && self.easing == other.easing
      && self.subjects == other.subjects
      && (Arc::ptr_eq(&self.frames, &other.frames) || self.frames == other.frames)
  }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowFrame {
  pub at: Time,
  /// Level camera bearing relative to the start of the recording.
  pub heading: f64,
  /// Estimated travel bearing in the same locked coordinates, when
  /// supported by the downward optical flow.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub travel_yaw: Option<f64>,
  /// Framing when following the run, even between subjects.
  pub yaw: f64,
  pub pitch: f64,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub leader: Option<u32>,
  pub people: Vec<TrackedPerson>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackedPerson {
  /// Local to one analysis, independent of draw order.
  pub id: u32,
  pub yaw: f64,
  pub pitch: f64,
  pub width: f64,
  pub height: f64,
  pub aim_yaw: f64,
  pub aim_pitch: f64,
  /// Only observations can be picked. An invisible sample may carry a
  /// temporary camera direction between two sightings of this person.
  pub visible: bool,
}

impl TrackedPerson {
  pub(super) fn contour(&self) -> impl Iterator<Item = [f64; 2]> {
    [-0.5, 0., 0.5].into_iter().flat_map(move |dx| {
      [-0.5, 0.5].map(|dy| {
        [
          self.yaw + dx * self.width,
          (self.pitch + dy * self.height).clamp(-90., 90.),
        ]
      })
    })
  }

  /// Horizontal and vertical extent in the unit focal plane, with the
  /// taking gate's aspect applied to the vertical coordinate.
  pub fn projected_bounds(
    &self,
    view: euclid::default::Rotation3D<f64>,
    aspect: f64,
  ) -> Option<[f64; 4]> {
    self.bounds_in(aspect, |yaw, pitch| Panorama::project(view, yaw, pitch))
  }

  pub(super) fn bounds_in(
    &self,
    aspect: f64,
    project: impl Fn(f64, f64) -> Option<[f64; 2]>,
  ) -> Option<[f64; 4]> {
    let mut left = f64::INFINITY;
    let mut top = f64::INFINITY;
    let mut right = f64::NEG_INFINITY;
    let mut bottom = f64::NEG_INFINITY;
    for [yaw, pitch] in self.contour() {
      let [x, y] = project(yaw, pitch)?;
      left = left.min(x);
      right = right.max(x);
      top = top.min(y * aspect);
      bottom = bottom.max(y * aspect);
    }
    Some([left, top, right, bottom])
  }
}

impl MediaKind {
  pub fn panorama_tracking(&self) -> Option<&PanoramaTracking> {
    match self {
      Self::Panorama { tracking, .. } => tracking.as_ref(),
      _ => None,
    }
  }
}

impl PanoramaTracking {
  pub(crate) fn validate(&self, id: &Id, duration: Time) -> Result<(), Error> {
    let end = self.span.end()?;
    if end > duration || self.frames.first().is_none_or(|f| f.at != self.span.start) {
      return Err(invalid(
        id,
        "panorama tracking needs samples beginning at the selected source range",
      ));
    }
    let mut ranges = BTreeMap::new();
    let mut last = None;
    let yaw = |y: f64| y.abs() <= 1e7;
    let pitch = |p: f64| p.abs() <= 90.;
    for f in self.frames.iter() {
      if f.at >= end
        || last.is_some_and(|at| at >= f.at)
        || !yaw(f.heading)
        || f.travel_yaw.is_some_and(|angle| !yaw(angle))
        || !yaw(f.yaw)
        || !pitch(f.pitch)
        || f
          .leader
          .is_some_and(|id| !f.people.iter().any(|p| p.id == id && p.visible))
      {
        return Err(invalid(
          id,
          "invalid panorama tracking time, direction or leading person",
        ));
      }
      last = Some(f.at);
      let mut seen = BTreeSet::new();
      for p in &f.people {
        if p.id == 0
          || !seen.insert(p.id)
          || !yaw(p.yaw)
          || !pitch(p.pitch)
          || !yaw(p.aim_yaw)
          || !pitch(p.aim_pitch)
          || !(0.001..=180.).contains(&p.width)
          || !(0.001..=180.).contains(&p.height)
        {
          return Err(invalid(
            id,
            "invalid or repeated person in panorama tracking",
          ));
        }
        if p.visible && !self.subjects.is_empty() {
          ranges.entry(p.id).or_insert((f.at, f.at)).1 = f.at;
        }
      }
    }
    let mut assigned = BTreeSet::new();
    for group in &self.subjects {
      if group.len() < 2 {
        return Err(invalid(id, "a panorama subject needs at least two tracks"));
      }
      let mut previous = None;
      for &number in group {
        let Some(&(start, end)) = ranges.get(&number) else {
          return Err(invalid(id, "a linked track has no visible observations"));
        };
        if !assigned.insert(number) || previous.is_some_and(|at| at >= start) {
          return Err(invalid(
            id,
            "linked tracks must be distinct, chronological and nonoverlapping",
          ));
        }
        previous = Some(end);
      }
    }
    Ok(())
  }

  /// A saved choice can refer to any member, including one made before
  /// the reviewer connected the tracks.
  pub fn subject(&self, number: u32) -> u32 {
    self
      .subjects
      .iter()
      .find(|g| g.contains(&number))
      .map_or(number, |g| g[0])
  }

  pub fn supports(&self, follow: PanoramaFollow) -> bool {
    match follow {
      PanoramaFollow::Ahead => true,
      PanoramaFollow::Person(id) => self
        .frames
        .iter()
        .any(|f| f.people.iter().any(|p| p.id == id && p.visible)),
    }
  }

  /// Sample on the original clock. No playback history or decoder state is
  /// needed to seek, reverse, compare two trims or render out of order.
  pub fn sample(&self, at: Time) -> Option<FollowFrame> {
    if at < self.span.start || at >= self.span.end().ok()? {
      return None;
    }
    let next = self.frames.partition_point(|f| f.at <= at);
    let a = self.frames.get(next.checked_sub(1)?)?;
    let between = self.frames.get(next).filter(|_| a.at != at);
    let mut pose = if let Some(b) = between {
      let t = at.sample_since(a.at).ok()?.as_seconds() / b.at.sample_since(a.at).ok()?.as_seconds();
      a.between(b, at, t, self)
    } else {
      FollowFrame { at, ..a.clone() }
    };
    // Stored release estimates cannot take over a lock or hide a
    // real observation from a different fragment of the same track.
    pose.people.retain(|p| p.visible);
    if !self.subjects.is_empty() {
      for p in &mut pose.people {
        p.id = self.subject(p.id);
      }
      pose.leader = pose.leader.map(|id| self.subject(id));
    }
    aim::interpolate(self, next, &mut pose);
    Some(pose)
  }
}

impl FollowFrame {
  fn between(&self, other: &Self, at: Time, t: f64, pass: &PanoramaTracking) -> Self {
    let (near, far, w) = if t < 0.5 {
      (self, other, t)
    } else {
      (other, self, 1. - t)
    };
    let lerp = |a: f64, b: f64| a + w * (b - a);
    let turn = |a: f64, b: f64| a + w * ((b - a + 180.).rem_euclid(360.) - 180.);
    let mut people = near.people.clone();
    for a in &mut people {
      let id = pass.subject(a.id);
      if let Some(b) = far
        .people
        .iter()
        .find(|p| p.visible == a.visible && pass.subject(p.id) == id)
      {
        a.yaw = turn(a.yaw, b.yaw);
        a.pitch = lerp(a.pitch, b.pitch);
        a.width = lerp(a.width, b.width);
        a.height = lerp(a.height, b.height);
        a.aim_yaw = turn(a.aim_yaw, b.aim_yaw);
        a.aim_pitch = lerp(a.aim_pitch, b.aim_pitch);
      }
    }
    Self {
      at,
      people,
      leader: near.leader,
      heading: turn(near.heading, far.heading),
      travel_yaw: match (near.travel_yaw, far.travel_yaw) {
        (Some(a), Some(b)) => Some(turn(a, b)),
        (a, _) => a,
      },
      yaw: turn(near.yaw, far.yaw),
      pitch: lerp(near.pitch, far.pitch),
    }
  }
}

impl Content {
  pub fn panorama_frame(&self) -> Option<&FollowFrame> {
    match self {
      Self::Panorama { tracking, .. } => tracking.as_deref(),
      _ => None,
    }
  }
}

impl Camera {
  pub fn with_follow(mut self, follow: Option<PanoramaFollow>) -> Self {
    if let Projection::Panorama(ref mut lens) = self.projection {
      lens.follow = follow;
      if follow.is_some() {
        lens.horizon = Horizon::Locked;
      } else {
        lens.auto_zoom = None;
      }
    }
    self
  }

  /// Enabling the driver starts from the declared field of view.
  /// Turning it off on a resolved camera freezes the displayed zoom.
  pub fn with_auto_zoom(mut self, config: Option<PanoramaZoom>) -> Self {
    if let Projection::Panorama(ref mut lens) = self.projection {
      lens.auto_zoom = config;
      if config.is_some() {
        self.zoom = 1.;
      }
    }
    self
  }
}

impl PanoramaTracking {
  /// Evaluate a saved or temporary lock on the original recording clock.
  /// A seek must find the same bearing as continuous playback.
  pub fn camera_at(&self, camera: Camera, at: Time) -> Option<Camera> {
    self.camera_in(camera, at, Panorama::GATE)
  }

  pub fn camera_in(&self, camera: Camera, at: Time, gate: Size) -> Option<Camera> {
    self.resolve(camera, at, self.sample(at).as_ref(), gate)
  }

  fn resolve(
    &self,
    mut camera: Camera,
    at: Time,
    frame: Option<&FollowFrame>,
    gate: Size,
  ) -> Option<Camera> {
    match camera.panorama().and_then(|v| v.follow) {
      None => (),
      Some(PanoramaFollow::Ahead) => {
        if let Some(f) = frame {
          (camera.yaw, camera.pitch) = (f.yaw, f.pitch);
        } else if let Projection::Panorama(ref mut lens) = camera.projection {
          lens.horizon = Horizon::Level;
          lens.follow = None;
          if lens.auto_zoom.take().is_some() {
            camera.zoom = 1.;
          }
          camera.yaw = 0.;
          camera.pitch = 0.;
        }
      }
      Some(PanoramaFollow::Person(id)) => {
        let id = self.subject(id);
        camera = camera.with_follow(Some(PanoramaFollow::Person(id)));
        let observed = |f: &FollowFrame| {
          f.people
            .iter()
            .find(|p| p.visible && self.subject(p.id) == id)
            .map(|p| (p.aim_yaw, p.aim_pitch))
        };
        // Normalized samples can also carry an aim during a short gap.
        // Only observed directions are safe to use from the raw pass.
        let current = frame.and_then(|f| f.people.iter().find(|p| p.id == id));
        (camera.yaw, camera.pitch) = current.map(|p| (p.aim_yaw, p.aim_pitch)).or_else(|| {
          // During a loss hold the last observed aim, even when the
          // automatic director has acquired another skier. Before the
          // first observation use that first bearing, never a new ID.
          let next = self.frames.partition_point(|f| f.at <= at);
          self.frames[..next]
            .iter()
            .rev()
            .find_map(observed)
            .or_else(|| self.frames[next..].iter().find_map(observed))
        })?;
      }
    }
    if let Some(view) = camera.panorama()
      && let Some(config) = view.auto_zoom
    {
      camera.zoom = zoom::sample(
        self,
        at,
        view.follow?,
        view.horizontal_fov,
        camera.roll,
        gate,
        config,
      )?;
    }
    Some(camera)
  }
}

impl crate::Project {
  /// A monitor override and a one-off render resolve against the exact
  /// sampled picture, including its clip offset and any shot retiming.
  pub fn panorama_view(&self, camera: Camera, content: &Content) -> Result<Camera, Error> {
    self.panorama_view_in(camera, content, Panorama::GATE)
  }

  /// Use the taking gate before any preview reduction or letterboxing.
  pub fn panorama_view_in(
    &self,
    camera: Camera,
    content: &Content,
    gate: Size,
  ) -> Result<Camera, Error> {
    if camera.panorama().and_then(|v| v.follow).is_none() {
      return Ok(camera);
    }
    let Content::Panorama {
      input, tracking, ..
    } = content
    else {
      return Ok(camera);
    };
    self
      .panorama_media(&input.media)
      .and_then(MediaKind::panorama_tracking)
      .and_then(|pass| pass.resolve(camera, input.at, tracking.as_deref(), gate))
      .ok_or_else(|| invalid(&input.media, "no matching panorama track"))
  }
}
