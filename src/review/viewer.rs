//! Magnification lives in the monitor, downstream of playback and effects.
mod geometry;
mod guides;
mod markers;
use guides::Guides;
pub(super) use guides::{Aspect, GuideChange};
pub(super) use markers::ViewerMarker;
mod tools;

use super::*;
use geometry::Frame;
use gpui::{
  AvailableSpace, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, Point, ScrollEvent,
};
use source_viewer::Pane;
use std::{cell::Cell, rc::Rc};

pub(super) const MAX_ZOOM: f32 = 8.;
pub(super) const TOOLS_HEIGHT: f32 = 32.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Settings {
  pub zoom: f32,
  pub center: [f32; 2],
  pub guides: Guides,
  pub markers: bool,
}

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Change {
  pub zoom: Option<f32>,
  pub center: Option<[f32; 2]>,
  pub guides: Option<GuideChange>,
  pub markers: Option<bool>,
}

impl Default for Settings {
  fn default() -> Self {
    Self {
      zoom: 1.,
      center: [0.5; 2],
      guides: Guides::default(),
      markers: false,
    }
  }
}

impl Settings {
  pub fn updated(self, change: Change) -> Result<Self, String> {
    let zoom = change.zoom.unwrap_or(self.zoom);
    let center = change.center.unwrap_or(self.center);
    if !(1. ..=MAX_ZOOM).contains(&zoom) {
      return Err(format!("Use a viewer zoom between 1 and {MAX_ZOOM}."));
    }
    if !center.iter().all(|v| (0. ..=1.).contains(v)) {
      return Err("Use normalized x and y coordinates for the viewer center.".into());
    }
    Ok(Self {
      zoom,
      center: if zoom == 1. { [0.5; 2] } else { center },
      guides: change
        .guides
        .map_or(self.guides, |g| self.guides.updated(g)),
      markers: change.markers.unwrap_or(self.markers),
    })
  }
}

#[derive(Clone, Copy)]
struct Drag {
  pane: Pane,
  reference: bool,
  start: Point<Pixels>,
  button: MouseButton,
  frame: Frame,
  original: Settings,
  moved: bool,
}

#[derive(Default)]
pub(super) struct Interaction {
  frame: Rc<Cell<Option<Frame>>>,
  source_frame: Rc<Cell<Option<Frame>>>,
  reference_frame: Rc<Cell<Option<Frame>>>,
  pub(super) source: Settings,
  drag: Option<Drag>,
  pub(super) slide: Option<scene::Slide>,
}

impl Interaction {
  pub fn dragging(&self) -> bool {
    self.drag.is_some()
  }

  pub fn clear_frame(&self) {
    self.frame.set(None);
    self.source_frame.set(None);
    self.reference_frame.set(None);
  }

  fn frame_for(&self, pane: Pane) -> &Rc<Cell<Option<Frame>>> {
    match pane {
      Pane::Timeline => &self.frame,
      Pane::Source => &self.source_frame,
    }
  }

  fn input_frame(&self, pane: Pane, reference: bool) -> &Rc<Cell<Option<Frame>>> {
    if reference {
      &self.reference_frame
    } else {
      self.frame_for(pane)
    }
  }

  pub fn region(&self) -> Option<[f32; 4]> {
    self.frame.get().map(Frame::region)
  }

  #[cfg(feature = "visual-tests")]
  pub(super) fn readback_extent(&self, pane: Pane) -> u32 {
    self.frame_for(pane).get().map_or(960, |frame| {
      let size = frame.picture.size;
      f32::from(size.width.max(size.height)).ceil() as u32
    })
  }

  #[cfg(feature = "visual-tests")]
  pub fn motion_margin(&self) -> Option<Point<Pixels>> {
    let Frame { stage, picture, .. } = self.frame.get()?;
    let gap = picture.left() - stage.left();
    if gap > px(4.) {
      Some(gpui::point(stage.left() + gap * 0.5, stage.center().y))
    } else {
      let gap = picture.top() - stage.top();
      (gap > px(4.)).then_some(gpui::point(stage.center().x, stage.top() + gap * 0.5))
    }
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
  pub(super) fn tool_pane(&self) -> Pane {
    if self.source_has_keys() {
      Pane::Source
    } else {
      Pane::Timeline
    }
  }

  pub(super) fn show_viewer_tools(&self) -> bool {
    self.active_panels().viewer_tools
      && self.viewer_skim().is_none()
      && !(self.source_has_keys() && self.source_viewer_skim().is_some())
      && !self.comparison.active()
  }

  fn picture_settings(&self, pane: Pane) -> Settings {
    match pane {
      Pane::Timeline => self
        .mesh
        .as_ref()
        .map_or(self.active_panels().viewer, |p| p.viewport),
      Pane::Source => self.viewer.source,
    }
  }

  fn picture_settings_mut(&mut self, pane: Pane) -> &mut Settings {
    match pane {
      Pane::Timeline => {
        if let Some(ref mut p) = self.mesh {
          p.release_follow();
          &mut p.viewport
        } else {
          &mut self.active_panels_mut().viewer
        }
      }
      Pane::Source => &mut self.viewer.source,
    }
  }

  // Only the compositor's framing view supplies a rotating grid. The
  // independent source player always shows the original recording.
  fn guides_available(&self, pane: Pane) -> bool {
    pane == Pane::Source || !self.monitor_view().is_framing()
  }

  fn composition_guides(&self, pane: Pane) -> Option<Guides> {
    let guides = self.picture_settings(pane).guides;
    (guides.enabled && self.guides_available(pane)).then_some(guides)
  }

  pub(super) fn guide_region(&self) -> Option<[f32; 4]> {
    Some(
      self
        .composition_guides(Pane::Timeline)?
        .region(self.viewer.frame.get()?),
    )
  }

  pub(super) fn source_monitor_state(&self) -> serde_json::Value {
    if self.source_viewer.is_none() {
      return serde_json::Value::Null;
    }
    let settings = self.viewer.source;
    let frame = self
      .viewer
      .source_frame
      .get()
      .filter(|_| self.source_viewer_visible() && self.source_viewer_skim().is_none());
    let guide = frame.and_then(|f| self.composition_guides(Pane::Source).map(|g| g.region(f)));
    serde_json::json!({
      "zoom":settings.zoom, "center":settings.center, "region":frame.map(Frame::region),
      "guides":settings.guides, "guide_region":guide,
      "markers":settings.markers, "marker":self.source_viewer_marker()
    })
  }

  pub(super) fn viewer_picture(
    &self,
    surface: impl IntoElement,
    aspect: f32,
    cx: &Context<Self>,
  ) -> Div {
    self.pane_picture(Pane::Timeline, surface, aspect, cx)
  }

  fn picture_click(
    &mut self,
    pane: Pane,
    reference: bool,
    position: Point<Pixels>,
    option: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.mesh.is_some() {
      if option || self.picking_part() {
        if !reference
          && let Some(frame) = self.viewer.frame.get()
          && frame.stage.contains(&position)
          && frame.picture.contains(&position)
        {
          self.pick_motion_part(frame.normalized(position), window, cx);
        }
      } else {
        self.toggle_motion_picture(window, cx);
      }
      return;
    }
    if pane == Pane::Timeline && (self.picking_layer() || option && self.can_pick_layer()) {
      if let Some(frame) = self.viewer.frame.get()
        && frame.stage.contains(&position)
        && frame.picture.contains(&position)
      {
        self.pick_layer(frame.normalized(position), window, cx)
      }
      return;
    }
    match pane {
      Pane::Source => self.toggle_source_playback(window, cx),
      Pane::Timeline => self.toggle_playback(window, cx),
    }
  }

  /// Lay out the native player and rendered frames in the same coordinate space.
  /// Only the outer stage clips, so magnification never changes the renderer.
  pub(super) fn pane_picture(
    &self,
    pane: Pane,
    surface: impl IntoElement,
    aspect: f32,
    cx: &Context<Self>,
  ) -> Div {
    self.interactive_picture(pane, surface, aspect, false, cx)
  }

  pub(super) fn layer_picture(
    &self,
    surface: impl IntoElement,
    active: bool,
    cx: &Context<Self>,
  ) -> Div {
    self.interactive_picture(Pane::Timeline, surface, 16. / 9., !active, cx)
  }

  // The two sides of a layer comparison share a zoom and a center, but
  // each side needs its own origin for pointer zoom and drag gestures.
  pub(super) fn interactive_picture(
    &self,
    pane: Pane,
    surface: impl IntoElement,
    aspect: f32,
    reference: bool,
    cx: &Context<Self>,
  ) -> Div {
    let stage = div().absolute().inset_0().overflow_hidden();
    let input = |id| div().id(id).absolute().inset_0().occlude();
    let input = match pane {
      Pane::Timeline if reference => input("reference-picture")
        .role(gpui::Role::Button)
        .aria_label("Play or pause both pictures"),
      Pane::Timeline if self.mesh.is_some() => input("motion-picture")
        .role(gpui::Role::Button)
        .aria_label(if self.picking_part() {
          "Pick an animation part"
        } else {
          "Play or pause motion preview"
        })
        .aria_description(
          "Option-click the motion picture to find a part. Click again for the next part.",
        ),
      Pane::Timeline => self.timeline_input(input("player-surface"), cx),
      Pane::Source => input("source-picture")
        .role(gpui::Role::Button)
        .aria_label("Play or pause source")
        .tooltip(hint("Play or pause source    Space in Source"))
        .capture_any_mouse_down(cx.listener(|v, _, _, cx| v.select_pane(Pane::Source, cx))),
    };
    #[cfg(feature = "visual-tests")]
    let input = input.child(self.measure_monitor(match pane {
      Pane::Timeline if reference => "reference-picture",
      Pane::Timeline => "primary-picture",
      Pane::Source => "source-picture",
    }));
    let play = |input: Stateful<Div>| {
      input
        .cursor_pointer()
        .on_click(cx.listener(move |v, e: &gpui::ClickEvent, w, cx| {
          v.picture_click(pane, reference, e.position(), e.modifiers().alt, w, cx)
        }))
    };
    if self.mesh.is_none() && (self.comparison.active() || self.viewer_skim().is_some()) {
      return stage.child(surface).child(play(input));
    }
    let input = input
      .on_scroll(cx.listener(move |v, e: &ScrollEvent, _, cx| {
        let dy = f32::from(e.delta.pixel_delta(px(24.)).y);
        v.zoom_viewer(
          pane,
          2_f32.powf(dy / 160.),
          Some((e.position, reference)),
          cx,
        );
        cx.stop_propagation();
      }))
      .child(Self::pinch_target(cx.listener(
        move |v, e: &PinchEvent, _, cx| {
          v.zoom_viewer(pane, 1. + e.delta, Some((e.position, reference)), cx);
          cx.stop_propagation();
        },
      )));
    let move_tool = pane == Pane::Timeline && !reference && self.moving_layer();
    let input = input.when(move_tool, |d| {
      d.role(gpui::Role::Button)
        .aria_label("Move the selected layer in Program")
        .aria_description("Drag inside the outline. Release to apply. Esc cancels.")
    });
    let input = if self.picture_settings(pane).zoom > 1. || move_tool {
      let pan = move |v: &mut Self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>| {
        v.start_view_pan(pane, reference, e, w, cx);
      };
      input
        .cursor_grab()
        .on_mouse_down(MouseButton::Left, cx.listener(pan))
        .on_mouse_down(MouseButton::Middle, cx.listener(pan))
    } else {
      play(input)
    };
    let input = input.when(
      pane == Pane::Timeline && !reference && (self.picking_layer() || self.picking_part()),
      |d| d.cursor(gpui::CursorStyle::Crosshair),
    );
    let marker = match pane {
      Pane::Timeline if reference || self.mesh.is_some() => None,
      Pane::Timeline => self.viewer_marker(),
      Pane::Source => self.source_viewer_marker(),
    };
    stage
      .child(self.project_surface(surface, aspect, pane, !reference))
      .children(marker.map(|m| m.overlay()))
      .child(input)
  }

  // Saved versions stay linked in A/B. Only the active pane owns the
  // pointer coordinate system, even if the reference paints last.
  pub(super) fn projected_picture<T: IntoElement>(
    &self,
    surface: T,
    aspect: f32,
    active: bool,
  ) -> impl IntoElement + use<T> {
    self.project_surface(surface, aspect, Pane::Timeline, active)
  }

  fn project_surface<T: IntoElement>(
    &self,
    surface: T,
    aspect: f32,
    pane: Pane,
    active: bool,
  ) -> impl IntoElement + use<T> {
    let settings = self.picture_settings(pane);
    let frame = self.viewer.input_frame(pane, !active).clone();
    let guides = self.composition_guides(pane);
    let outline = if pane == Pane::Timeline && active {
      self.pick_outline()
    } else {
      None
    };
    let part = (pane == Pane::Timeline && active)
      .then(|| self.part_marker())
      .flatten();
    let marker = (pane == Pane::Timeline && active && self.mesh.is_none())
      .then(|| self.note_marker())
      .flatten();
    // Inspection can keep the temporary reveal after the note panel closes.
    // Don't draw its marker over a move preview or store a pan in the project.
    let reveal = if active
      && self.mesh.is_none()
      && pane == Pane::Timeline
      && self
        .tape
        .layers
        .note_zoom
        .is_some_and(|v| v.zoom == settings.zoom && v.center == settings.center)
      && settings.zoom > 1.
    {
      marker.or_else(|| self.inspected_note_point())
    } else {
      None
    };
    let badge = outline.as_ref().and_then(|o| o.badge());
    let mut surface = div()
      .size_full()
      .relative()
      .child(surface)
      .into_any_element();
    let surface = canvas(
      move |bounds, window, cx| {
        let mut projection = Frame::new(bounds, aspect, settings);
        if let Some(point) = reveal {
          projection = projection.show_point(point.point);
        }
        frame.set(Some(projection));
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
        if let Some(outline) = outline {
          outline.paint(picture, window);
        }
        if let Some(marker) = marker {
          marker.paint(picture, window);
        }
        if let Some(part) = part {
          part.paint(picture, window);
        }
      },
    )
    .size_full();
    div().relative().size_full().child(surface).children(badge)
  }

  fn zoom_viewer(
    &mut self,
    pane: Pane,
    factor: f32,
    anchor: Option<(Point<Pixels>, bool)>,
    cx: &mut Context<Self>,
  ) {
    if self.viewer.dragging() {
      return;
    }
    let current = self.picture_settings(pane);
    let zoom = (current.zoom * factor).clamp(1., MAX_ZOOM);
    if zoom == current.zoom || !zoom.is_finite() {
      return;
    }
    let center = self
      .viewer
      .input_frame(pane, anchor.is_some_and(|(_, reference)| reference))
      .get()
      .map(|frame| frame.projected(current))
      .map(|frame| {
        frame.magnify(
          anchor.map_or(frame.stage.center(), |(p, _)| p),
          zoom / current.zoom,
        )
      });
    if let Ok(next) = current.updated(Change {
      zoom: Some(zoom),
      center,
      ..Default::default()
    }) {
      if self.mesh.is_none() {
        self.select_pane(pane, cx);
      }
      *self.picture_settings_mut(pane) = next;
      cx.notify();
    }
  }

  fn start_view_pan(
    &mut self,
    pane: Pane,
    reference: bool,
    e: &MouseDownEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Some(frame) = self.viewer.input_frame(pane, reference).get() else {
      return;
    };
    if self.mesh.is_none() {
      self.select_pane(pane, cx);
    }
    self.focus_player(window, cx);
    if self.viewer.dragging() {
      return;
    }
    if pane == Pane::Timeline && !reference && e.button == MouseButton::Left && self.moving_layer()
    {
      cx.stop_propagation();
      if !frame.stage.contains(&e.position)
        || !frame.picture.contains(&e.position)
        || !self.begin_scene_move(frame.normalized(e.position), cx)
      {
        return;
      }
    }
    self.viewer.drag = Some(Drag {
      pane,
      reference,
      start: e.position,
      button: e.button,
      frame,
      original: self.picture_settings(pane),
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
      if self.viewer.slide.is_some() {
        let to = drag.frame.normalized(position);
        self.drag_scene_move(to, cx);
        return;
      }
      let center = drag.frame.pan(delta);
      let pane = drag.pane;
      self.picture_settings_mut(pane).center = center;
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
    if self.viewer.slide.is_some() {
      self.viewer.drag = None;
      self.finish_scene_move(cx);
      cx.stop_propagation();
      return;
    }
    if let Some(drag) = self.viewer.drag.take()
      && !drag.moved
      && e.button == MouseButton::Left
      && drag.frame.stage.contains(&e.position)
    {
      self.picture_click(
        drag.pane,
        drag.reference,
        e.position,
        e.modifiers.alt,
        window,
        cx,
      );
    }
    cx.stop_propagation();
    cx.notify();
  }

  pub(super) fn cancel_view_pan(&mut self, cx: &mut Context<Self>) {
    if self.viewer.slide.take().is_some() {
      self.tape.layers.move_id = None;
      self.tape.layers.error = None;
    }
    if let Some(drag) = self.viewer.drag.take() {
      *self.picture_settings_mut(drag.pane) = drag.original;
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
        } else if v.viewer.slide.is_some() {
          v.cancel_view_pan(cx);
        } else {
          v.viewer.drag = None;
          cx.notify();
        }
        cx.stop_propagation();
      }))
  }
}
