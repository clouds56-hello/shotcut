//! The synchronized output floats in the monitor. Its position is relative
//! to the room left after accounting for the observer controls and its size.
use super::*;
use gpui::{
  AvailableSpace, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Point, Size, point, rgba, size,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

pub(super) struct Drag {
  origin: Point<Pixels>,
  anchor: [f32; 2],
  travel: Size<Pixels>,
  moved: bool,
}

const MARGIN: f32 = 10.;

fn width_limit(width: Pixels) -> Pixels {
  (width * 0.235).clamp(px(98.), px(260.))
}

/// Reserve a safe bottom corner for the legend even when the Camera
/// picture is parked in the middle. Height can only make the inset smaller.
pub(super) fn guide_room(width: Pixels, position: Option<[f32; 2]>) -> (bool, Pixels) {
  let inner = width - px(2. * MARGIN);
  let Some([x, _]) = position else {
    return (false, inner);
  };
  let travel = (inner - width_limit(width)).max(px(0.));
  (x < 0.5, (travel * x.max(1. - x) - px(6.)).max(px(0.)))
}

fn layout(
  stage: Bounds<Pixels>,
  position: [f32; 2],
  canvas: bool,
) -> (Bounds<Pixels>, Size<Pixels>) {
  let Size { width, height } = stage.size;
  let aspect = 16. / 9.;
  let margin = px(MARGIN);
  let top = px(51.).min(height * 0.45);
  let mut w = width_limit(width)
    .min(width - margin * 2.)
    .min((height - top - margin) * aspect)
    .max(px(1.));
  if canvas {
    // Use the margin under the default frame if the inset still has enough
    // detail to be useful. Its size stays constant while zooming or panning.
    let frame_height = height.min(width / aspect) * 0.73;
    let room = ((height - frame_height) * 0.5 - margin - px(4.)) * aspect;
    if room >= w * 0.74 {
      w = w.min(room);
    }
  }
  let h = w / aspect;
  let travel = size(
    (width - w - margin * 2.).max(px(0.)),
    (height - h - top - margin).max(px(0.)),
  );
  let offset = point(
    margin + travel.width * position[0],
    top + travel.height * position[1],
  );
  (Bounds::new(stage.origin + offset, size(w, h)), travel)
}

impl Review {
  fn move_camera_inset(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
    let Some(d) = self.studio.navigation.inset.as_mut() else {
      return;
    };
    let delta = p - d.origin;
    if !d.moved && delta.x.abs() + delta.y.abs() < px(3.) {
      return;
    }
    d.moved = true;
    let fraction = |start: f32, by: Pixels, span: Pixels| {
      if span <= px(0.) {
        start
      } else {
        (start + by / span).clamp(0., 1.)
      }
    };
    let position = [
      fraction(d.anchor[0], delta.x, d.travel.width),
      fraction(d.anchor[1], delta.y, d.travel.height),
    ];
    self.adjust_observer(
      Change {
        inset_position: Some(position),
        ..Default::default()
      },
      cx,
    );
  }

  pub(super) fn camera_inset(
    &self,
    image: Arc<gpui::RenderImage>,
    settings: Settings,
    cx: &Context<Self>,
  ) -> impl IntoElement + use<> {
    let travel = Rc::new(Cell::new(Size::default()));
    let measured = travel.clone();
    let position = settings.inset_position();
    let dragging = self.studio.navigation.inset.is_some();
    let release = |v: &mut Self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>| {
      v.move_camera_inset(e.position, cx);
      let Some(drag) = v.studio.navigation.inset.take() else {
        return;
      };
      if !drag.moved {
        v.apply_review_settings(
          Settings {
            perspective: Perspective::Camera,
            ..v.review_settings()
          },
          true,
          cx,
        );
      }
      v.focus_player(w, cx);
      cx.stop_propagation();
      cx.notify();
    };
    let inset = div()
      .id("observer-camera")
      .relative()
      .size_full()
      .rounded(px(4.))
      .border_1()
      .border_color(rgb(0x73d6ce))
      .overflow_hidden()
      .role(gpui::Role::Button)
      .aria_label("Return to Camera")
      .aria_description("Drag to move the Camera picture.")
      .tooltip(hint("Return to Camera  ·  Drag to move"))
      .when_else(dragging, |d| d.cursor_grabbing(), |d| d.cursor_grab())
      .occlude()
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
          v.cancel_observer_drag();
          v.select_pane(source_viewer::Pane::Timeline, cx);
          v.focus_player(w, cx);
          v.studio.navigation.inset = Some(Drag {
            origin: e.position,
            anchor: position,
            travel: travel.get(),
            moved: false,
          });
          cx.stop_propagation();
          cx.notify();
        }),
      )
      .on_mouse_up(MouseButton::Left, cx.listener(release))
      .on_mouse_up_out(MouseButton::Left, cx.listener(release))
      .child(still_image(image))
      .child(
        div()
          .absolute()
          .left(px(4.))
          .top(px(4.))
          .rounded(px(2.))
          .px(px(5.))
          .bg(rgba(0x0b1015d8))
          .text_color(rgb(ACCENT))
          .text_size(px(10.))
          .child("Camera"),
      );
    #[cfg(feature = "visual-tests")]
    let inset = inset.child(self.measure_monitor("observer-camera"));
    let mut inset = inset.into_any_element();
    let motion = cx.listener(|v, e: &MouseMoveEvent, _, cx| {
      if e.pressed_button == Some(MouseButton::Left) {
        v.move_camera_inset(e.position, cx);
        cx.stop_propagation();
      } else {
        v.studio.navigation.inset = None;
        cx.notify();
      }
    });
    canvas(
      move |bounds, w, cx| {
        let (rect, room) = layout(
          bounds,
          position,
          settings.perspective == Perspective::Canvas,
        );
        measured.set(room);
        inset.prepaint_as_root(rect.origin, rect.size.map(AvailableSpace::Definite), w, cx);
        inset
      },
      move |_, mut inset, w, cx| {
        // Keep following a fast drag beyond the old inset's hitbox.
        if dragging {
          w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
            if phase == gpui::DispatchPhase::Capture {
              motion(e, w, cx)
            }
          });
        }
        inset.paint(w, cx)
      },
    )
    .absolute()
    .inset_0()
    .size_full()
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn corners_stay_in_the_monitor_and_clear_its_controls_after_resizing() {
    for (w, h) in [
      (320., 124.),
      (520., 165.),
      (760., 490.),
      (1910., 162.),
      (1630., 920.),
    ] {
      let bounds = Bounds::new(point(px(61.), px(37.)), size(px(w), px(h)));
      for canvas in [true, false] {
        for pos in [[0., 0.], [0.29, 0.38], [0.5, 1.], [0.65, 1.], [1., 1.]] {
          let (r, _) = layout(bounds, pos, canvas);
          let (right, room) = guide_room(bounds.size.width, Some(pos));
          if right {
            assert!(bounds.right() - px(MARGIN) - room > r.right());
          } else {
            assert!(bounds.left() + px(MARGIN) + room < r.left());
          }
          assert!(r.left() >= bounds.left() && r.right() <= bounds.right());
          assert!(r.top() >= bounds.top() + px(50.) && r.bottom() <= bounds.bottom());
          assert!((r.size.width / r.size.height - 16. / 9.).abs() < 0.001);
        }
      }
    }
  }
}
