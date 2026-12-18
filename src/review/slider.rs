//! Shared pointer controls for timeline layout, zoom and thumbnail size.
use super::*;
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent};
use std::{cell::Cell, rc::Rc};
use tape::{Track, Zoom};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Slider {
  Height(Track),
  Zoom,
  Mesh(Option<usize>),
  Grid(grid::Pool, u8),
}

impl Review {
  pub(super) fn slider(
    &self,
    slider: Slider,
    id: impl Into<gpui::ElementId>,
    fraction: f32,
    label: String,
    tip: String,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let bounds = Rc::new(Cell::new(Option::<Bounds<Pixels>>::None));
    #[cfg(feature = "visual-tests")]
    let bounds = if self.offscreen && matches!(slider, Slider::Grid(..)) {
      self.control.grid_slider.clone()
    } else {
      bounds
    };
    let down = bounds.clone();
    let drag = bounds.clone();
    let release = move |v: &mut Self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>| {
      if v.slider_drag == Some(slider) {
        v.slider_drag = None;
        cx.notify();
      }
    };
    let bar = div()
      .id(id)
      .role(gpui::Role::Slider)
      .aria_label(label)
      .tooltip(hint(tip))
      .cursor_pointer()
      .relative()
      .flex_1()
      .min_w(px(50.))
      .h(px(24.))
      .child(
        canvas(move |b, _, _| bounds.set(Some(b)), |_, (), _, _| {})
          .absolute()
          .size_full(),
      )
      .child(
        div()
          .absolute()
          .top(px(11.))
          .h(px(3.))
          .w_full()
          .bg(rgb(BORDER))
          .child(div().h_full().w(relative(fraction)).bg(rgb(ACCENT))),
      )
      .child(
        div()
          .absolute()
          .top(px(7.))
          .size(px(11.))
          .rounded_full()
          .left(relative(fraction))
          .ml(px(-5.5))
          .bg(rgb(if self.slider_drag == Some(slider) {
            ACCENT
          } else {
            TEXT
          })),
      )
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
          let Some(b) = down.get() else { return };
          v.focus_player(w, cx);
          let reset = e.click_count == 2;
          v.slider_drag = (!reset).then_some(slider);
          v.adjust_slider(slider, (!reset).then_some((b, e.position.x)), w, cx);
        }),
      )
      .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, w, cx| {
        if v.slider_drag == Some(slider)
          && e.pressed_button == Some(MouseButton::Left)
          && let Some(b) = drag.get()
        {
          v.adjust_slider(slider, Some((b, e.position.x)), w, cx);
        }
      }))
      .on_mouse_up(MouseButton::Left, cx.listener(release))
      .on_mouse_up_out(MouseButton::Left, cx.listener(release));
    #[cfg(feature = "visual-tests")]
    let bar = match slider {
      Slider::Mesh(Some(i)) if self.selected_motion_parameter() == Some(i) => {
        bar.child(self.measure_monitor("mesh-gain"))
      }
      Slider::Mesh(None) => bar.child(self.measure_monitor("mesh-position")),
      _ => bar,
    };
    bar
  }

  fn adjust_slider(
    &mut self,
    slider: Slider,
    drag: Option<(Bounds<Pixels>, Pixels)>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let position = drag.map(|(b, x)| (x - b.left()) / b.size.width.max(px(1.)));
    match slider {
      Slider::Mesh(index) => self.mesh_slider(index, position, cx),
      Slider::Grid(pool, max) => {
        self.set_grid_columns(pool, grid::Columns::from_slider(max, position), cx);
        cx.notify();
      }
      Slider::Height(track) => {
        let value = position.map_or(0, |fraction| track.at(fraction));
        match track {
          Track::Video => self.studio.tracks.video_height = value,
          Track::Audio => self.studio.tracks.audio_height = value,
        }
        cx.notify();
      }
      Slider::Zoom => {
        let zoom = position.map_or(Zoom::Fit, |fraction| {
          Zoom::Span(self.projected_viewport().span_at(fraction))
        });
        self.zoom_tape(zoom, window, cx);
      }
    }
    cx.stop_propagation();
  }
}
