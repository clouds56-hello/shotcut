//! Magnification lives in the monitor, downstream of playback and effects.
mod geometry;
mod guides;
mod markers;
use guides::Guides;
pub(super) use guides::{Aspect, GuideChange};
mod tools;

use super::*;
use geometry::Frame;
use gpui::{
  AvailableSpace, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, Point, ScrollEvent,
};
use std::{cell::Cell, rc::Rc};

pub(super) const MAX_ZOOM: f32 = 8.;
pub(super) const TOOLS_HEIGHT: f32 = 32.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Settings {
  pub zoom: f32,
  pub center: [f32; 2],
  pub tools: bool,
  pub guides: Guides,
  pub markers: bool,
}

impl Default for Settings {
  fn default() -> Self {
    Self {
      zoom: 1.,
      center: [0.5; 2],
      tools: false,
      guides: Guides::default(),
      markers: false,
    }
  }
}

impl Settings {
  pub fn updated(
    self,
    zoom: Option<f32>,
    center: Option<[f32; 2]>,
    tools: Option<bool>,
  ) -> Result<Self, String> {
    let zoom = zoom.unwrap_or(self.zoom);
    let center = center.unwrap_or(self.center);
    if !(1. ..=MAX_ZOOM).contains(&zoom) {
      return Err(format!("Use viewer_zoom between 1 and {MAX_ZOOM}."));
    }
    if !center.iter().all(|v| (0. ..=1.).contains(v)) {
      return Err("Use normalized x and y coordinates for viewer_center.".into());
    }
    Ok(Self {
      zoom,
      center: if zoom == 1. { [0.5; 2] } else { center },
      tools: tools.unwrap_or(self.tools),
      ..self
    })
  }
}

#[derive(Clone, Copy)]
struct Drag {
  start: Point<Pixels>,
  button: MouseButton,
  frame: Frame,
  original: Settings,
  moved: bool,
}

#[derive(Default)]
pub(super) struct Interaction {
  frame: Rc<Cell<Option<Frame>>>,
  drag: Option<Drag>,
}

impl Interaction {
  pub fn dragging(&self) -> bool {
    self.drag.is_some()
  }

  pub fn clear_frame(&self) {
    self.frame.set(None);
  }

  pub fn region(&self) -> Option<[f32; 4]> {
    self.frame.get().map(Frame::region)
  }

  pub fn visible_picture(&self) -> Option<gpui::Bounds<Pixels>> {
    let frame = self.frame.get()?;
    Some(frame.stage.intersect(&frame.picture))
  }

  // Place controls on the visible image after projected_picture has
  // established the stage. This keeps handles off the letterbox bars.
  pub fn picture_overlay<F>(&self, build: F) -> impl IntoElement + use<F>
  where
    F: FnOnce(gpui::Bounds<Pixels>) -> Div + 'static,
  {
    let frame = self.frame.clone();
    canvas(
      move |_, window, cx| {
        let frame = frame.get()?;
        let visible = frame.stage.intersect(&frame.picture);
        let mut overlay = build(visible).into_any_element();
        overlay.prepaint_as_root(
          visible.origin,
          visible.size.map(AvailableSpace::Definite),
          window,
          cx,
        );
        Some(overlay)
      },
      |_, overlay, window, cx| {
        if let Some(mut overlay) = overlay {
          overlay.paint(window, cx);
        }
      },
    )
    .absolute()
    .inset_0()
    .size_full()
  }
}

impl Review {
  // Framing already has a rotating grid drawn by the compositor.
  fn composition_guides(&self) -> Option<Guides> {
    let guides = self.active_panels().viewer.guides;
    (guides.enabled && !self.monitor_view().is_framing()).then_some(guides)
  }

  pub(super) fn guide_region(&self) -> Option<[f32; 4]> {
    Some(self.composition_guides()?.region(self.viewer.frame.get()?))
  }

  /// Lay out the native player and rendered frames in the same coordinate space.
  /// Only the outer stage clips, so magnification never changes the renderer.
  pub(super) fn viewer_picture(
    &self,
    surface: impl IntoElement,
    aspect: f32,
    cx: &Context<Self>,
  ) -> Div {
    let stage = div().absolute().inset_0().overflow_hidden();
    let input = self.timeline_input(
      div().id("player-surface").absolute().inset_0().occlude(),
      cx,
    );
    let play = |input: Stateful<Div>| {
      input
        .cursor_pointer()
        .on_click(cx.listener(|v, _, window, cx| v.toggle_playback(window, cx)))
    };
    if self.comparison.active() || self.viewer_skim().is_some() {
      return stage.child(surface).child(play(input));
    }

    let settings = self.active_panels().viewer;
    let input = input
      .on_scroll(cx.listener(|v, e: &ScrollEvent, _, cx| {
        let dy = f32::from(e.delta.pixel_delta(px(24.)).y);
        v.zoom_viewer(2_f32.powf(dy / 160.), Some(e.position), cx);
        cx.stop_propagation();
      }))
      .on_pinch(cx.listener(|v, e: &PinchEvent, _, cx| {
        v.zoom_viewer(1. + e.delta, Some(e.position), cx);
        cx.stop_propagation();
      }));
    let input = if settings.zoom > 1. {
      input
        .cursor_grab()
        .on_mouse_down(MouseButton::Left, cx.listener(Self::start_view_pan))
        .on_mouse_down(MouseButton::Middle, cx.listener(Self::start_view_pan))
    } else {
      play(input)
    };
    stage
      .child(self.projected_picture(surface, aspect, true))
      .children(self.viewer_marker().map(|m| m.overlay()))
      .child(input)
  }

  // Both comparison panes use the same guides and magnification. Only the
  // active pane owns the pointer coordinate system for zoom and pan.
  pub(super) fn projected_picture<T: IntoElement>(
    &self,
    surface: T,
    aspect: f32,
    active: bool,
  ) -> impl IntoElement + use<T> {
    let settings = self.active_panels().viewer;
    let frame = self.viewer.frame.clone();
    let guides = self.composition_guides();
    let mut surface = div()
      .size_full()
      .relative()
      .child(surface)
      .into_any_element();
    canvas(
      move |bounds, window, cx| {
        let projection = Frame::new(bounds, aspect, settings);
        if active {
          frame.set(Some(projection));
        }
        surface.prepaint_as_root(
          projection.picture.origin,
          projection.picture.size.map(AvailableSpace::Definite),
          window,
          cx,
        );
        (surface, projection.picture)
      },
      move |_, (mut surface, picture), window, cx| {
        surface.paint(window, cx);
        if let Some(guides) = guides {
          guides.paint(picture, window);
        }
      },
    )
    .size_full()
  }

  fn zoom_viewer(&mut self, factor: f32, anchor: Option<Point<Pixels>>, cx: &mut Context<Self>) {
    if self.viewer.dragging() {
      return;
    }
    let current = self.active_panels().viewer;
    let zoom = (current.zoom * factor).clamp(1., MAX_ZOOM);
    if zoom == current.zoom || !zoom.is_finite() {
      return;
    }
    let center = self
      .viewer
      .frame
      .get()
      .map(|frame| frame.projected(current))
      .map(|frame| frame.magnify(anchor.unwrap_or(frame.stage.center()), zoom / current.zoom));
    if let Ok(next) = current.updated(Some(zoom), center, None) {
      self.active_panels_mut().viewer = next;
      cx.notify();
    }
  }

  fn start_view_pan(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    let Some(frame) = self.viewer.frame.get() else {
      return;
    };
    self.focus_player(window, cx);
    self.viewer.drag = Some(Drag {
      start: e.position,
      button: e.button,
      frame,
      original: self.active_panels().viewer,
      moved: false,
    });
    cx.stop_propagation();
    cx.notify();
  }

  fn pan_viewer(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
    let Some(drag) = &mut self.viewer.drag else {
      return;
    };
    let delta = position - drag.start;
    drag.moved |= delta.x.abs().max(delta.y.abs()) >= px(3.);
    if drag.moved {
      let center = drag.frame.pan(delta);
      self.active_panels_mut().viewer.center = center;
      cx.notify();
    }
  }

  pub(super) fn finish_view_pan(
    &mut self,
    e: &MouseUpEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.viewer.drag.is_some_and(|drag| drag.button == e.button) {
      return;
    }
    self.pan_viewer(e.position, cx);
    if let Some(drag) = self.viewer.drag.take()
      && !drag.moved
      && e.button == MouseButton::Left
      && drag.frame.stage.contains(&e.position)
    {
      self.toggle_playback(window, cx);
    }
    cx.stop_propagation();
    cx.notify();
  }

  pub(super) fn cancel_view_pan(&mut self, cx: &mut Context<Self>) {
    if let Some(drag) = self.viewer.drag.take() {
      self.active_panels_mut().viewer = drag.original;
      cx.notify();
    }
  }

  pub(super) fn pan_layer(&self, cx: &Context<Self>) -> Stateful<Div> {
    div()
      .id("viewer-pan")
      .absolute()
      .inset_0()
      .occlude()
      .cursor_grabbing()
      .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
        if v
          .viewer
          .drag
          .is_some_and(|d| e.pressed_button == Some(d.button))
        {
          v.pan_viewer(e.position, cx);
        } else {
          v.viewer.drag = None;
          cx.notify();
        }
        cx.stop_propagation();
      }))
  }
}
