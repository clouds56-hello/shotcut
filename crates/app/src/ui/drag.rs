//! One primary-button gesture owns the pointer across the whole window.
//! GPUI can deliver a final coordinate only on mouse-up.
use super::{Action, Context, Pixels, Review, Time, Window};
use crate::magnify::Pan;
use gpui::{MouseMoveEvent, MouseUpEvent, Point};

pub(crate) enum Drag {
  Grade(Box<crate::review::color::GradeDrag>),
  Orbit {
    start: Point<Pixels>,
    yaw: f64,
    pitch: f64,
    pick: Option<Box<super::monitor::ScenePick>>,
  },
  Look {
    start: Point<Pixels>,
    center: Point<Pixels>,
    view: Box<crate::model::Look>,
    mapping: review_core::PanoramaMapping,
    pick: Option<u32>,
    turning: bool,
    width: f32,
  },
  Pan(Pan),
  Scrub {
    left: f32,
    width: f32,
    resume: bool,
    last: Option<Time>,
  },
}

/// GPUI uses f32 coordinates. A painted grid tick can round just
/// below the frame it represents. Recover the exact rational instant
/// inside coordinate precision and leave free positions between ticks.
pub(super) fn at_x(x: Pixels, start: f32, width: f32, duration: Time, grid: Option<Time>) -> Time {
  let fraction = ((f64::from(f32::from(x)) - f64::from(start)) / f64::from(width)).clamp(0., 1.);
  if fraction >= 1. {
    return duration;
  }
  let length = duration.as_seconds();
  let seconds = fraction * length;
  if let Some(step) = grid {
    let frames = seconds / step.as_seconds();
    let nearest = frames.round();
    // An extremely long film may have several frame starts in one
    // coordinate. Never turn this correction into whole-frame snapping.
    let error = (length * f64::from(f32::EPSILON)).min(step.as_seconds() / 1024.);
    if (seconds - nearest * step.as_seconds()).abs() <= error
      && let Ok(t) = step.times(nearest as u64)
      && t < duration
    {
      return t;
    }
  }
  Time::new((seconds * 1_000_000.).round() as u64, 1_000_000).unwrap_or_default()
}

impl Review {
  pub(super) fn start_scrub(
    &mut self,
    x: Pixels,
    left: f32,
    width: f32,
    w: &mut Window,
    c: &mut Context<Self>,
  ) {
    self.drag = Some(Drag::Scrub {
      left,
      width,
      resume: self.transport.playing(),
      last: None,
    });
    self.transport.stop();
    self.scrub_to(x, w, c);
  }

  fn scrub_to(&mut self, x: Pixels, w: &mut Window, c: &mut Context<Self>) {
    let Some(Drag::Scrub {
      left, width, last, ..
    }) = &mut self.drag
    else {
      return;
    };
    let m = &self.model;
    let grid = if m.source.is_some() {
      m.cadence
    } else {
      crate::timeline::sequence_grid(m, m.reference_only())
    };
    let at = at_x(x, *left, *width, m.duration(), grid);
    if *last != Some(at) {
      *last = Some(at);
      self.apply(
        Action::Seek {
          at,
          scrubbing: true,
        },
        w,
        c,
      );
    }
  }

  pub(crate) fn cancel_scrub(&mut self) {
    if matches!(self.drag, Some(Drag::Scrub { .. })) {
      self.drag = None;
    }
  }

  pub(crate) fn cancel_pan(&mut self) {
    if matches!(self.drag, Some(Drag::Pan(_) | Drag::Look { .. })) {
      self.drag = None;
    }
  }

  fn move_drag(&mut self, position: Point<Pixels>, w: &mut Window, c: &mut Context<Self>) {
    match self.drag {
      None => {}
      Some(Drag::Scrub { .. }) => self.scrub_to(position.x, w, c),
      Some(Drag::Grade(ref mut drag)) => {
        if drag.move_to(f32::from(position.x)) {
          c.notify();
        }
      }
      Some(Drag::Look {
        start,
        center,
        mapping,
        ref view,
        ref mut pick,
        ref mut turning,
        width,
      }) => {
        // Do not steer a new shot if playback cut away before mouse-up.
        if self
          .preview
          .shown_panorama(&self.model)
          .is_none_or(|shown| !view.matches(shown.placement.as_ref(), &shown.shot))
        {
          self.drag = None;
          return;
        }
        let dx = f32::from(position.x - start.x);
        let dy = f32::from(position.y - start.y);
        if !*turning && dx.hypot(dy) < 4. {
          return;
        }
        *turning = true;
        *pick = None;
        let offset = |p: Point<Pixels>| {
          [
            f32::from(p.x - center.x) / width,
            f32::from(p.y - center.y) / width,
          ]
        };
        let camera = view.dragged(mapping, offset(start), offset(position));
        self.apply(
          Action::LookAround {
            camera: Some(camera),
          },
          w,
          c,
        );
      }
      Some(Drag::Pan(pan)) => {
        let release = self.model.point_scale().is_some();
        if release {
          // A click and the first press of a double-click leave the
          // moving center in place. A drag takes over from that pane.
          if !pan.dragged(position) {
            return;
          }
          self.model.stop_following();
        }
        let next = pan.moved(position);
        if release || next != self.image_zoom {
          self.image_zoom = next;
          c.notify();
        }
      }
      Some(Drag::Orbit {
        start,
        yaw,
        pitch,
        ref mut pick,
      }) => {
        let dx = f64::from(f32::from(position.x - start.x));
        let dy = f64::from(f32::from(position.y - start.y));
        if pick.is_some() {
          if dx * dx + dy * dy < 9. {
            return;
          }
          // Crossing the threshold owns the whole gesture, even on a
          // return to the initial coordinate before mouse-up.
          *pick = None;
        }
        let yaw = if dx == 0. {
          yaw
        } else {
          (yaw - dx * 0.2 + 180.).rem_euclid(360.) - 180.
        };
        let pitch = (pitch + dy * 0.18).clamp(-90., 90.);
        self.apply(
          Action::Orbit {
            yaw,
            pitch,
            zoom: self.model.pose().zoom,
          },
          w,
          c,
        );
      }
    }
  }

  fn finish_drag(&mut self, c: &mut Context<Self>) {
    if self.cancel_grade_drag() {
      c.notify();
      return;
    }
    if let Some(Drag::Scrub { resume, .. }) = self.drag.take() {
      if resume {
        self.play();
      }
      self
        .preview
        .end_scrub(&self.model, self.transport.playing());
      c.notify();
    }
  }

  pub(super) fn drag_pointer(&mut self, e: &MouseMoveEvent, w: &mut Window, c: &mut Context<Self>) {
    if e.dragging() {
      self.move_drag(e.position, w, c);
    } else {
      // The button may have been released outside the application.
      // The new hover position does not belong to the old gesture.
      self.finish_drag(c);
    }
  }

  pub(super) fn release_pointer(
    &mut self,
    e: &MouseUpEvent,
    w: &mut Window,
    c: &mut Context<Self>,
  ) {
    self.move_drag(e.position, w, c);
    if self.grade_drag().is_some() {
      self.commit_grade_drag(c);
      return;
    }
    if let Some(Drag::Look {
      view,
      pick: Some(id),
      ..
    }) = &self.drag
    {
      let camera = view.follow_preview(review_core::PanoramaFollow::Person(*id), &self.model);
      self.apply(
        Action::LookAround {
          camera: Some(camera),
        },
        w,
        c,
      );
    }
    if let Some(Drag::Orbit { pick, .. }) = &mut self.drag
      && let Some(request) = pick.take()
    {
      self.select_at(*request, w, c);
    }
    self.finish_drag(c);
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::px;

  #[test]
  fn a_grid_tick_keeps_its_frame_without_rounding_both_neighbors() {
    for (step, count, frame) in [
      (Time::new(1, 30).unwrap(), 1806, 1236),
      (Time::new(1001, 30000).unwrap(), 6123, 4157),
      (Time::new(1, 24).unwrap(), 216, 60),
    ] {
      let total = step.times(count).unwrap();
      let tick = step.times(frame).unwrap();
      for zoom in [1., 18., 201.] {
        let fraction = (tick.as_seconds() / total.as_seconds()) as f32;
        let offset = (fraction - 0.6 / zoom).max(0.);
        let span = 1265. * zoom;
        let left = 120. - offset * span;
        let x = 120. + (fraction - offset) * span;
        let delta = (0.25 * span / count as f32).min(0.25);
        let sample = |dx| at_x(px(x + dx), left, span, total, Some(step));
        assert_eq!(sample(0.), tick);
        assert!(sample(-delta) < tick && sample(delta) > tick);
        assert_eq!(sample(-delta).index_of(step).unwrap(), frame - 1);
        assert_eq!(sample(delta).index_of(step).unwrap(), frame);
      }
    }
  }

  #[test]
  fn preserve_an_unindexed_scrub_and_both_limits() {
    let at = |x| at_x(px(x), 14., 832., Time::seconds(9), None);
    assert_eq!(at(-1.), Time::ZERO);
    assert_eq!(at(430.), Time::millis(4500));
    assert_eq!(at(900.), Time::seconds(9));
  }
}
