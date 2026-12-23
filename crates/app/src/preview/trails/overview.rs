//! Carry an evaluated placement into the render queue. Only the render
//! worker projects its coverage, once per inspection direction.
use super::{Key, Pane, Reading, SAMPLES, Subject, at_time};
use crate::model::Model;
use review_core::{MotionPath, PathRequest, Picture, Project, Time};
use review_render::{Observer, Overview};
use std::sync::{Arc, OnceLock};

#[derive(Default)]
pub(in crate::preview) struct Framing {
  sides: [Option<Published>; 2],
  pub(in crate::preview) generation: u64,
}

struct Published {
  key: Key,
  projection: Arc<Projection>,
}

pub(super) struct Projection {
  pub(super) path: Arc<MotionPath>,
  direction: (f64, f64, bool),
  bounds: OnceLock<Overview>,
}

pub(in crate::preview) struct Inspection {
  pub query: PathRequest,
  frame: Option<Arc<Projection>>,
}

fn direction(pose: Observer) -> (f64, f64, bool) {
  (pose.yaw, pose.pitch, pose.include_camera)
}

impl Projection {
  fn new(path: Arc<MotionPath>, pose: Observer) -> Arc<Self> {
    Arc::new(Self {
      path,
      direction: direction(pose),
      bounds: OnceLock::new(),
    })
  }
}

impl Published {
  fn project(&mut self, pose: Observer) -> Arc<Projection> {
    if self.projection.direction != direction(pose) {
      self.projection = Projection::new(self.projection.path.clone(), pose);
    }
    self.projection.clone()
  }
}

impl Framing {
  /// The displayed picture already includes these bounds. No change
  /// to the framing generation or follow-up render is needed.
  pub(super) fn adopt(&mut self, reference: bool, key: Key, projection: Arc<Projection>) {
    self.sides[usize::from(reference)] = Some(Published { key, projection });
  }

  pub(super) fn reuse(&mut self, old: &Arc<super::Project>, want: &super::Choice<'_>) {
    if let Some(side) = &mut self.sides[0] {
      side.key.reuse(old, want);
    }
  }

  /// Publish both sides together. Keep the previous frame on screen
  /// until the new camera and surface are ready.
  pub(super) fn sync(&mut self, panes: &[Pane; 2], m: &Model) {
    let mut refresh = false;
    for (side, pane) in self.sides.iter_mut().zip(panes) {
      let Some(Ok(path)) = &pane.data else {
        if pane.resolving.is_none() {
          refresh |= side.take().is_some();
        }
        continue;
      };
      if side
        .as_ref()
        .is_some_and(|s| Arc::ptr_eq(path, &s.projection.path))
      {
        continue;
      }
      if let Some(key) = &pane.key {
        *side = Some(Published {
          key: key.clone(),
          projection: Projection::new(path.clone(), m.pose()),
        });
        refresh = true;
      }
    }
    if refresh {
      self.generation = self.generation.wrapping_add(1);
    }
  }

  pub(in crate::preview) fn requests(
    &mut self,
    m: &Model,
    at: Time,
    refresh: bool,
  ) -> [Option<Box<Inspection>>; 2] {
    let scene = m.observing();
    if !(scene && m.motion_trails || m.picture_point()) {
      return [None, None];
    }
    [false, true].map(|reference| {
      let want = at_time(m, reference, at)?.path()?;
      // Other views only need the exact marked point. Never schedule
      // an overview or substitute the camera's subject in those views.
      if !scene {
        return (want.subject == Subject::Point).then(|| {
          Box::new(Inspection {
            query: want.request(None),
            frame: None,
          })
        });
      }
      let frame = self.sides[usize::from(reference)]
        .as_mut()
        .filter(|view| want.matches(&view.key))
        .map(|view| view.project(m.pose()));
      let prepare = refresh && !reference && m.guides && frame.is_none();
      Some(Box::new(Inspection {
        query: want.request(prepare.then_some(SAMPLES)),
        frame,
      }))
    })
  }
}

impl Inspection {
  /// On a parked live edit the render worker can evaluate B before it
  /// draws the new pair. Cancellation is checked between poses. Ordinary
  /// seeks, orbit and playback never wait for a path to be sampled.
  pub(in crate::preview) fn observe(
    &self,
    project: &Project,
    picture: &Picture,
    pose: &mut Observer,
    current: &dyn Fn() -> bool,
  ) -> Option<Arc<Reading>> {
    let prepared = self.query.samples.and_then(|_| {
      let mut request = self.query.clone();
      request.at = None;
      let path = project.motion_path_while(&request, current).ok()??;
      Some(Projection::new(Arc::new(path), *pose))
    });
    if pose.focus.is_none()
      && let Some(frame) = self.frame.as_ref().or(prepared.as_ref())
    {
      pose.overview = Some(
        *frame
          .bounds
          .get_or_init(|| pose.overview(picture, &frame.path)),
      );
    }
    Reading::capture(project, picture, &self.query, prepared)
  }
}
