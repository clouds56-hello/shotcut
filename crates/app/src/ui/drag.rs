//! One primary-button gesture owns the pointer across the whole window.
//! GPUI can deliver a final coordinate only on mouse-up.
use super::{Action, Context, Pixels, Review, Time, Window};
use crate::magnify::Pan;
use gpui::{MouseMoveEvent, MouseUpEvent, Point};

#[derive(Clone, Copy)]
pub(crate) enum Drag {
  Orbit {
    start: Point<Pixels>,
    yaw: f64,
    pitch: f64,
  },
  Pan(Pan),
  Scrub {
    left: f32,
    width: f32,
    resume: bool,
    last: Option<Time>,
  },
}

fn at_x(x: Pixels, start: f32, width: f32, duration: Time) -> Time {
  let fraction = ((f32::from(x) - start) / width).clamp(0., 1.);
  Time::new(
    (f64::from(fraction) * duration.as_seconds() * 1_000_000.) as u64,
    1_000_000,
  )
  .unwrap_or_default()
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
    let at = at_x(x, *left, *width, self.model.duration());
    if *last != Some(at) {
      *last = Some(at);
      self.apply(Action::Scrub { at }, w, c);
    }
  }

  pub(crate) fn cancel_scrub(&mut self) {
    if matches!(self.drag, Some(Drag::Scrub { .. })) {
      self.drag = None;
    }
  }

  pub(crate) fn cancel_pan(&mut self) {
    if matches!(self.drag, Some(Drag::Pan(_))) {
      self.drag = None;
    }
  }

  fn move_drag(&mut self, position: Point<Pixels>, w: &mut Window, c: &mut Context<Self>) {
    match self.drag {
      None => {}
      Some(Drag::Scrub { .. }) => self.scrub_to(position.x, w, c),
      Some(Drag::Pan(pan)) => {
        let next = pan.moved(position);
        if next != self.image_zoom {
          self.image_zoom = next;
          c.notify();
        }
      }
      Some(Drag::Orbit { start, yaw, pitch }) => {
        let dx = f64::from(f32::from(position.x - start.x));
        let dy = f64::from(f32::from(position.y - start.y));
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
    self.finish_drag(c);
  }
}
