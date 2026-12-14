//! Exercise the actual hit targets and dispatch path in a hidden GPUI
//! scene. These events stay in this window and never enter the OS queue.
use super::*;
use gpui::{
  KeyDownEvent, Keystroke, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Point,
};
use std::{cell::Cell, rc::Rc};

pub(super) type Center = Rc<Cell<Option<Point<Pixels>>>>;

impl Review {
  pub(in crate::review) fn measure_mark(&self, edge: marks::Mark) -> impl IntoElement + use<> {
    let center = self.control.mark_centers[edge as usize].clone();
    canvas(
      move |bounds, _, _| center.set(Some(bounds.center())),
      |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full()
  }

  fn require_test_scene(&self, window: &Window) -> Result<(), String> {
    if !self.offscreen
      || window.is_visible()
      || window.is_window_active()
      || !self.agent_settled(true)
    {
      return Err("Wait for a settled offscreen viewer.".into());
    }
    Ok(())
  }

  pub(in crate::review) fn test_file_ruler(
    &self,
    anchor: f32,
    pixels: Option<i16>,
    alt: bool,
    pinch: Option<f32>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    use gpui::{Modifiers, PinchEvent, ScrollDelta, ScrollEvent, point};
    self.require_test_scene(window)?;
    if !(0.0..=1.).contains(&anchor) {
      return Err("Use a ruler fraction between zero and one.".into());
    }
    let bounds = self
      .control
      .file_ruler
      .get()
      .ok_or("Wait for the recording ruler.")?;
    let position = point(
      bounds.left() + bounds.size.width * anchor,
      bounds.center().y,
    );
    let event = match (pixels, pinch) {
      (Some(px_delta), None) => PlatformInput::Scroll(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(f32::from(px_delta)), px(0.))),
        modifiers: Modifiers {
          alt,
          ..Default::default()
        },
        ..Default::default()
      }),
      (None, Some(delta)) if !alt && delta.is_finite() => PlatformInput::Pinch(PinchEvent {
        position,
        delta,
        ..Default::default()
      }),
      _ => return Err("Use a scroll distance or a pinch delta.".into()),
    };
    window.defer(cx, move |window, cx| {
      if !window.is_visible() && !window.is_window_active() {
        window.dispatch_event(event, cx);
      }
    });
    Ok(())
  }

  pub(super) fn test_mark_drag(
    &self,
    edge: marks::Mark,
    delta_px: i16,
    cancel: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_test_scene(window)?;
    let mut position = self.control.mark_centers[edge as usize]
      .get()
      .ok_or("The handle is outside this view.")?;
    window.defer(cx, move |window, cx| {
      if window.is_visible() || window.is_window_active() {
        return;
      }
      let button = MouseButton::Left;
      window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
          position,
          button,
          click_count: 1,
          ..Default::default()
        }),
        cx,
      );
      draw_offscreen(window, cx);
      position.x += px(f32::from(delta_px));
      window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
          position,
          pressed_button: Some(button),
          ..Default::default()
        }),
        cx,
      );
      draw_offscreen(window, cx);
      if cancel {
        window.dispatch_event(
          PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke::parse("escape").unwrap(),
            is_held: false,
            prefer_character_input: false,
          }),
          cx,
        );
        draw_offscreen(window, cx);
      }
      window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
          position,
          button,
          click_count: 1,
          ..Default::default()
        }),
        cx,
      );
    });
    Ok(())
  }
}
