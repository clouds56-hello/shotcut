//! Carry an evaluated placement into the render queue. Only the render
//! worker projects its coverage, once per inspection direction.
use super::{Key, Pane, Subject, at_time};
use crate::model::Model;
use review_core::{MotionPath, PathRequest, Picture, Time};
use review_render::{Observer, Overview};
use std::sync::{Arc, OnceLock};

#[derive(Default)]
pub(in crate::preview) struct Framing {
  sides: [Option<Published>; 2],
  pub(in crate::preview) generation: u64,
}

struct Published {
  key: Key,
  direction: (f64, f64, bool),
  projection: Arc<Projection>,
}

struct Projection {
  path: Arc<MotionPath>,
  bounds: OnceLock<Overview>,
}

pub(in crate::preview) struct Inspection {
  pub query: PathRequest,
  frame: Option<Arc<Projection>>,
}

fn direction(pose: Observer) -> (f64, f64, bool) {
  (pose.yaw, pose.pitch, pose.include_camera)
}

impl Published {
  fn new(key: Key, pose: Observer, path: Arc<MotionPath>) -> Self {
    Self {
      key,
      direction: direction(pose),
      projection: Arc::new(Projection {
        path,
        bounds: OnceLock::new(),
      }),
    }
  }

  fn project(&mut self, pose: Observer) -> Arc<Projection> {
    if self.direction != direction(pose) {
      self.direction = direction(pose);
      self.projection = Arc::new(Projection {
        path: self.projection.path.clone(),
        bounds: OnceLock::new(),
      });
    }
    self.projection.clone()
  }
}

impl Framing {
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
        *side = Some(Published::new(key.clone(), m.pose(), path.clone()));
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
      Some(Box::new(Inspection {
        query: want.request(None),
        frame,
      }))
    })
  }
}

impl Inspection {
  pub(in crate::preview) fn frame(&self, picture: &Picture, pose: &mut Observer) {
    if pose.focus.is_none()
      && let Some(frame) = &self.frame
    {
      pose.overview = Some(
        *frame
          .bounds
          .get_or_init(|| pose.overview(picture, &frame.path)),
      );
    }
  }
}
