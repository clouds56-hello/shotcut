//! Only the observer sees these gestures. No Program move or pick event
//! receives a point from the observer's coordinate system.
use super::*;
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, Point, ScrollEvent};
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
pub(in crate::review::studio) struct Navigation {
  pub(super) picture: Rc<Cell<Option<Bounds<Pixels>>>>,
  pub(super) inset: Option<inset::Drag>,
  drag: Option<Drag>,
}

#[derive(Clone, Copy)]
struct Drag {
  lens: Lens,
  orbit: bool,
  origin: Point<Pixels>,
  button: MouseButton,
  moved: bool,
}

fn fraction(r: Bounds<Pixels>, p: Point<Pixels>) -> [f32; 2] {
  let delta = p - r.origin;
  [
    delta.x / r.size.width.max(px(1.)),
    delta.y / r.size.height.max(px(1.)),
  ]
}

pub(super) fn zoomed(lens: Lens, scale: f32, anchor: [f32; 2]) -> Change {
  let zoom = (lens.zoom * scale).clamp(0.15, 10.);
  let pan = std::array::from_fn(|i| {
    let delta = anchor[i] - 0.5;
    (delta - (delta - lens.pan[i]) * zoom / lens.zoom).clamp(-4., 4.)
  });
  Change {
    zoom: Some(zoom),
    pan: Some(pan),
    ..Change::default()
  }
}

impl Review {
  pub(in crate::review) fn cancel_observer_drag(&mut self) {
    self.studio.navigation.drag = None;
    self.studio.navigation.inset = None;
  }

  pub(super) fn adjust_observer(&mut self, change: Change, cx: &mut Context<Self>) {
    if self.external_lens().is_some()
      && let Ok(Some(next)) = self.next_review_settings(None, Some(change), None)
    {
      self.apply_review_settings(next, false, cx);
    }
  }

  fn zoom_observer(&mut self, scale: f32, p: Point<Pixels>, cx: &mut Context<Self>) {
    if let Some(lens) = self.external_lens()
      && let Some(rect) = self.studio.navigation.picture.get()
    {
      self.adjust_observer(zoomed(lens, scale, fraction(rect, p)), cx);
    }
  }

  fn drag_observer(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
    let Some(rect) = self.studio.navigation.picture.get() else {
      return;
    };
    let Some(d) = self.studio.navigation.drag.as_mut() else {
      return;
    };
    if e.pressed_button != Some(d.button) {
      self.studio.navigation.drag = None;
      cx.notify();
      return;
    }
    let delta = e.position - d.origin;
    if !d.moved && delta.x.abs() + delta.y.abs() < px(3.) {
      return;
    }
    d.moved = true;
    let lens = d.lens;
    let x = delta.x / rect.size.width.max(px(1.));
    let y = delta.y / rect.size.height.max(px(1.));
    let change = if d.orbit {
      Change {
        yaw_deg: Some(lens.yaw_deg - x * 220.),
        pitch_deg: Some((lens.pitch_deg - y * 140.).clamp(-89., 89.)),
        ..Change::default()
      }
    } else {
      Change {
        pan: Some([
          (lens.pan[0] + x).clamp(-4., 4.),
          (lens.pan[1] + y).clamp(-4., 4.),
        ]),
        ..Change::default()
      }
    };
    self.adjust_observer(change, cx);
    cx.stop_propagation();
  }

  pub(super) fn observer_track(&self, at: u64) -> Option<usize> {
    let id = self.scene_target()?;
    if id == "primary" {
      return Some(1);
    }
    let tracks = &self.tape.recipe.scene.as_deref()?.tracks;
    tracks
      .iter()
      .position(|t| t.at(at).is_some_and(|p| p.id == id))
      .map(|n| n + 2)
  }

  fn inspect_projected_plane(
    &mut self,
    point: [f32; 2],
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Some(d) = self
      .studio
      .monitor
      .as_ref()
      .and_then(|m| m.drawing.as_deref())
    else {
      return;
    };
    if d.at_ms != self.scene_time() {
      return;
    }
    let hits: Vec<_> = d.hit(point).collect();
    let next = self
      .observer_track(d.at_ms)
      .and_then(|n| hits.iter().position(|&h| h == n))
      .and_then(|idx| hits.get(idx + 1))
      .or_else(|| hits.first());
    let Some(&slot) = next else { return };
    if let Some(id) = self.active_observer_layer(slot) {
      self.select_layer(id, window, cx);
    }
  }

  pub(super) fn observer_input(&self, cx: &Context<Self>) -> Stateful<Div> {
    let down = |v: &mut Self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>| {
      let Some(lens) = v.external_lens() else {
        return;
      };
      v.focus_player(w, cx);
      v.select_pane(source_viewer::Pane::Timeline, cx);
      v.studio.navigation.drag = Some(Drag {
        lens,
        button: e.button,
        origin: e.position,
        moved: false,
        orbit: lens.perspective == Perspective::Scene
          && !e.modifiers.shift
          && e.button == MouseButton::Left,
      });
      cx.stop_propagation();
      cx.notify();
    };
    let up = |v: &mut Self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>| {
      let Some(d) = v.studio.navigation.drag.take() else {
        return;
      };
      if !d.moved
        && e.button == MouseButton::Left
        && let Some(rect) = v.studio.navigation.picture.get()
        && rect.contains(&e.position)
      {
        if e.modifiers.alt {
          v.inspect_projected_plane(fraction(rect, e.position), w, cx)
        } else {
          v.toggle_playback(w, cx)
        }
      }
      cx.stop_propagation();
      cx.notify();
    };
    let out = |v: &mut Self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>| {
      if v.studio.navigation.drag.take().is_some() {
        cx.notify()
      }
    };
    let help = "Drag to orbit in Scene or pan in Canvas. Shift-drag to pan. \
      Scroll to zoom. Option-click to inspect a plane.";
    let input = div()
      .id("observer-picture")
      .absolute()
      .inset_0()
      .occlude()
      .role(gpui::Role::Button)
      .aria_label("Play or pause the sequence")
      .aria_description(help)
      .cursor_grab()
      .when(self.studio.navigation.drag.is_some(), |d| {
        d.cursor_grabbing()
      })
      .on_mouse_down(MouseButton::Left, cx.listener(down))
      .on_mouse_down(MouseButton::Middle, cx.listener(down))
      .on_mouse_up(MouseButton::Left, cx.listener(up))
      .on_mouse_up(MouseButton::Middle, cx.listener(up))
      .on_mouse_up_out(MouseButton::Left, cx.listener(out))
      .on_mouse_up_out(MouseButton::Middle, cx.listener(out))
      .on_mouse_move(cx.listener(|v, e, _, cx| v.drag_observer(e, cx)))
      .on_scroll(cx.listener(|v, e: &ScrollEvent, _, cx| {
        v.zoom_observer(
          2_f32.powf(f32::from(e.delta.pixel_delta(px(24.)).y) / 160.),
          e.position,
          cx,
        );
        cx.stop_propagation();
      }))
      .child(Self::pinch_target(cx.listener(
        |v, e: &PinchEvent, _, cx| {
          v.zoom_observer(1. + e.delta, e.position, cx);
          cx.stop_propagation();
        },
      )));
    #[cfg(feature = "visual-tests")]
    let input = input.child(self.measure_monitor("observer-picture"));
    input
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn zoom_preserves_the_pixel_under_an_off_center_pointer() {
    let lens = Lens {
      zoom: 1.5,
      pan: [-0.2, 0.26],
      ..Default::default()
    };
    let anchor = [0.39, 0.15];
    for factor in [0.01, 0.6, 1.12, 2.5, 11.] {
      let change = zoomed(lens, factor, anchor);
      let zoom = change.zoom.unwrap();
      assert!((0.15..=10.).contains(&zoom));
      for (i, &offset) in change.pan.unwrap().iter().enumerate() {
        let point = (anchor[i] - 0.5 - lens.pan[i]) / lens.zoom;
        assert!((0.5 + offset + point * zoom - anchor[i]).abs() < 1e-5);
      }
    }
  }
}
