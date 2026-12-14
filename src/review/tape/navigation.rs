use super::*;
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent, fill, point};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Zoom {
  In,
  Out,
  Clip,
  Fit,
  Center,
}

impl Review {
  pub(in crate::review) fn tape_position(&self) -> u64 {
    if let Some(drag) = &self.tape.drag {
      return drag.time_ms;
    }
    if let Some(t) = self.monitor_position() {
      return t;
    }
    let (Some(row), Some(clip)) = (self.current_row(), self.current()) else {
      return 0;
    };
    self
      .tape
      .map
      .position(row, self.review_position(clip))
      .unwrap_or_default()
  }

  pub(in crate::review) fn follow_tape_view(&mut self) {
    if !self.tape.enabled || !self.tape.viewport.zoomed() || self.tape.dragging() {
      return;
    }
    let position = self.tape_position();
    let previous = self.tape.viewport;
    if self.tape.detached && !previous.contains(position) {
      return;
    }
    self.tape.resume_follow();
    self.tape.viewport.follow(position, self.transport_rate());
    if self.tape.viewport != previous {
      self.tape.hover_ms = None;
    }
  }

  pub(in crate::review) fn zoom_tape(
    &mut self,
    zoom: Zoom,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.scrub.is_some() || self.tape.dragging() {
      return;
    }
    let Some(entry) = self.current_row().and_then(|row| self.tape.map.entry(row)) else {
      return;
    };
    let position = self.tape_position();
    let viewport = &mut self.tape.viewport;
    match zoom {
      Zoom::Fit => *viewport = Viewport::fit(self.tape.map.duration_ms()),
      Zoom::Center => viewport.center(position),
      Zoom::Clip => viewport.focus(entry.start_ms, entry.end_ms),
      Zoom::In | Zoom::Out => {
        if !viewport.contains(position) {
          viewport.center(position);
        }
        let factor = if matches!(zoom, Zoom::In) { 2. } else { 0.5 };
        viewport.zoom(factor, viewport.fraction(position));
      }
    }
    self.tape.hover_ms = None;
    self.tape.resume_follow();
    self.focus_player(window, cx);
    cx.notify();
  }

  pub(super) fn zoom_controls(&self, position: u64, cx: &mut Context<Self>) -> Div {
    let viewport = self.tape.viewport;
    let scale = (viewport.scale() * 10.).round() / 10.;
    let label = if scale.fract() == 0. || scale >= 100. {
      format!("{scale:.0}×")
    } else {
      format!("{scale:.1}×")
    };
    let control = |id: &'static str, action: Zoom, tip: &'static str| {
      let item = match action {
        Zoom::In => icon_button(id, Icon::ZoomIn, false, tip),
        Zoom::Out => icon_button(id, Icon::ZoomOut, false, tip),
        Zoom::Fit => icon_button(id, Icon::Fit, !viewport.zoomed(), tip),
        Zoom::Center => {
          let direction = if position < viewport.start() {
            "‹ Playhead"
          } else {
            "Playhead ›"
          };
          button(id, direction, true)
            .flex_none()
            .px_1()
            .w(px(78.))
            .tooltip(hint(tip))
        }
        Zoom::Clip => button(id, label.clone(), false)
          .flex_none()
          .px_1()
          .w(px(50.))
          .tooltip(hint(tip)),
      };
      item.on_click(cx.listener(move |view, _, window, cx| view.zoom_tape(action, window, cx)))
    };
    div()
      .flex()
      .items_center()
      .gap(px(3.))
      .flex_none()
      .when(!viewport.contains(position), |controls| {
        controls.child(control("playhead", Zoom::Center, "Show the playhead"))
      })
      .child(control("zoom-out", Zoom::Out, "Zoom out    −"))
      .child(control("focus-clip", Zoom::Clip, "Zoom to this clip    Z"))
      .child(control("zoom-in", Zoom::In, "Zoom in    +"))
      .child(control("fit-tape", Zoom::Fit, "Show the entire tape    ⇧Z"))
  }

  // Moving the viewport never seeks, pauses, or cancels a pending cut.
  pub(super) fn browse_tape(
    &mut self,
    bounds: Bounds<Pixels>,
    x: Pixels,
    factor: Option<f64>,
    delta: Pixels,
    cx: &mut Context<Self>,
  ) {
    if self.scrub.is_some() || self.tape.dragging() {
      return;
    }
    let width = bounds.size.width.max(px(1.));
    let anchor = f64::from(((x - bounds.left()) / width).clamp(0., 1.));
    let previous = self.tape.viewport;
    if let Some(factor) = factor {
      self.tape.viewport.zoom(factor, anchor);
    } else {
      self.tape.viewport.pan(-f64::from(delta / width));
    }
    if self.tape.viewport != previous {
      self.tape.detached = !self.tape.viewport.contains(self.tape_position());
      self.tape.hover_ms = Some(self.tape.viewport.time(anchor));
      cx.notify();
    }
    cx.stop_propagation();
  }

  fn move_navigator(&mut self, bounds: Bounds<Pixels>, x: Pixels, cx: &mut Context<Self>) {
    let Some(grab) = self.tape.thumb_grab else {
      return;
    };
    self.tape.viewport.move_thumb(
      f32::from(x - bounds.left()) - grab,
      f32::from(bounds.size.width),
    );
    self.tape.detached = !self.tape.viewport.contains(self.tape_position());
    self.tape.hover_ms = None;
    cx.stop_propagation();
    cx.notify();
  }

  pub(super) fn tape_navigator(&self, position: u64, cx: &mut Context<Self>) -> Div {
    let viewport = self.tape.viewport;
    let full = Viewport::fit(self.tape.map.duration_ms());
    let geometry = Rc::new(Cell::new(None));
    let down = geometry.clone();
    let drag = geometry.clone();
    let release = |view: &mut Self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>| {
      if view.tape.thumb_grab.take().is_some() {
        view.tape.detached = !view.tape.viewport.contains(view.tape_position());
        cx.notify();
      }
    };
    let rail = div()
      .id("tape-navigator")
      .flex_1()
      .min_w(px(0.))
      .h_full()
      .cursor_pointer()
      .child(
        canvas(
          move |bounds, _, _| geometry.set(Some(bounds)),
          move |bounds, (), window, _| {
            let width = f32::from(bounds.size.width);
            let (left, size) = viewport.thumb(width);
            let mut bar = |x: f32, w: f32, inset: f32, color| {
              window.paint_quad(fill(
                Bounds::from_corners(
                  point(bounds.left() + px(x), bounds.top() + px(inset)),
                  point(bounds.left() + px(x + w), bounds.bottom() - px(inset)),
                ),
                rgb(color),
              ));
            };
            bar(0., width, 6., BORDER);
            bar(left, size, 4., 0x477d7a);
            bar(left, 2., 4., ACCENT);
            bar(left + size - 2., 2., 4., ACCENT);
            bar(
              (width - 2.) * full.fraction(position) as f32,
              2.,
              2.,
              PLAYHEAD,
            );
          },
        )
        .size_full(),
      )
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |view, event: &MouseDownEvent, window, cx| {
          if view.scrub.is_some() || view.tape.dragging() {
            return;
          }
          if let Some(bounds) = down.get() {
            view.focus_player(window, cx);
            let x = f32::from(event.position.x - bounds.left());
            let (left, size) = view.tape.viewport.thumb(f32::from(bounds.size.width));
            view.tape.thumb_grab = Some(if (left..=left + size).contains(&x) {
              x - left
            } else {
              size / 2.
            });
            view.move_navigator(bounds, event.position.x, cx);
          }
        }),
      )
      .on_mouse_move(cx.listener(move |view, event: &MouseMoveEvent, _, cx| {
        if let Some(bounds) = drag.get() {
          view.move_navigator(bounds, event.position.x, cx);
        }
      }))
      .on_mouse_up(MouseButton::Left, cx.listener(release))
      .on_mouse_up_out(MouseButton::Left, cx.listener(release));
    let clock = |ms| {
      timecode(format_time(ms))
        .text_size(px(10.))
        .text_color(rgb(MUTED))
    };
    div()
      .flex()
      .h(px(18.))
      .items_center()
      .gap_2()
      .child(clock(viewport.start()))
      .child(rail)
      .child(clock(viewport.end()))
  }
}
