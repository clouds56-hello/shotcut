//! The source filmstrip and timeline use the same scroll direction,
//! trackpad sensitivity and pointer anchor. Their transport rules differ.
use super::*;
use gpui::{PinchEvent, ScrollEvent};

#[derive(Clone, Copy)]
pub(in crate::review) enum Ruler {
  Tape,
  Recording,
}

type Geometry = Rc<Cell<Option<Bounds<Pixels>>>>;

impl Review {
  // GPUI suppresses hover after a keystroke until the mouse moves. A pinch
  // can start without pointer motion. Use the same hit test as a wheel so
  // the picture or ruler under the pointer still responds after a shortcut.
  pub(in crate::review) fn pinch_target(
    listener: impl Fn(&PinchEvent, &mut Window, &mut App) + 'static,
  ) -> impl IntoElement {
    canvas(
      |bounds, w, _| w.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
      move |_, hitbox, w, _| {
        w.on_mouse_event(move |event: &PinchEvent, phase, w, cx| {
          if phase == gpui::DispatchPhase::Bubble && hitbox.should_handle_scroll(w) {
            listener(event, w, cx);
          }
        });
      },
    )
    .absolute()
    .inset_0()
    .size_full()
  }

  pub(in crate::review) fn ruler_gestures(
    strip: Stateful<Div>,
    bounds: Geometry,
    ruler: Ruler,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let wheel = bounds.clone();
    strip
      .on_scroll(cx.listener(move |v, event: &ScrollEvent, _, cx| {
        if let Some(bounds) = wheel.get() {
          let delta = event.delta.pixel_delta(px(24.));
          let distance = if delta.x.abs() > delta.y.abs() {
            delta.x
          } else {
            delta.y
          };
          let factor = event
            .modifiers
            .alt
            .then(|| 2.0f64.powf(f64::from(f32::from(distance)) / 120.));
          v.browse_ruler(ruler, bounds, event.position.x, factor, distance, cx);
        }
      }))
      .child(Self::pinch_target(cx.listener(
        move |v, event: &PinchEvent, _, cx| {
          if let Some(bounds) = bounds.get() {
            v.browse_ruler(
              ruler,
              bounds,
              event.position.x,
              Some(1. + f64::from(event.delta)),
              px(0.),
              cx,
            );
          }
        },
      )))
  }

  fn browse_ruler(
    &mut self,
    ruler: Ruler,
    bounds: Bounds<Pixels>,
    x: Pixels,
    factor: Option<f64>,
    distance: Pixels,
    cx: &mut Context<Self>,
  ) {
    if self.scrub.is_some() || self.tape.dragging() && self.tape.wheel_seek.is_none() {
      return;
    }
    let width = bounds.size.width.max(px(1.));
    let anchor = f64::from(((x - bounds.left()) / width).clamp(0., 1.));
    let pan = -f64::from(distance / width);
    match ruler {
      Ruler::Recording if self.files.active() => self.browse_file(anchor, factor, pan, cx),
      Ruler::Tape if self.tape.enabled || self.files.file_tape_enabled() => {
        self.browse_tape(anchor, factor, pan, cx)
      }
      _ => return,
    }
    cx.stop_propagation();
  }
}
