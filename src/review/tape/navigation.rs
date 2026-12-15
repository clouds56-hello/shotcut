use super::*;
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent, fill, point};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Zoom {
  In,
  Out,
  Clip,
  Recording,
  Fit,
  ToggleFit,
  Center,
  Frames,
  #[serde(skip)]
  Span(u64),
}

impl Zoom {
  pub(in crate::review) fn apply(
    self,
    viewport: &mut Viewport,
    position: u64,
    focus: Option<std::ops::Range<u64>>,
    memory: viewport::ZoomMemory,
  ) {
    match self {
      Zoom::Fit => *viewport = Viewport::fit(viewport.duration()),
      Zoom::ToggleFit => {
        *viewport = memory
          .target(*viewport, Some(position))
          .unwrap_or_else(|| Viewport::fit(viewport.duration()));
      }
      Zoom::Center => viewport.center(position),
      Zoom::Clip | Zoom::Recording => match focus {
        Some(range) => viewport.focus(range.start, range.end),
        None => viewport.frame_window(Viewport::MIN_SPAN, position),
      },
      Zoom::Frames => viewport.frame_window(Viewport::MIN_SPAN, position),
      Zoom::Span(span) => viewport.frame_window(span, position),
      Zoom::In | Zoom::Out => {
        if !viewport.contains(position) {
          viewport.center(position)
        }
        let factor = if matches!(self, Zoom::In) { 2. } else { 0.5 };
        viewport.zoom(factor, viewport.fraction(position));
      }
    }
  }
}

impl Review {
  pub(in crate::review) fn tape_position(&self) -> u64 {
    if let Some(drag) = &self.tape.drag {
      return drag.time_ms;
    }
    if let Some((time, _)) = self.tape.wheel_seek {
      return time;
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

  pub(in crate::review) fn fixed_playhead(&self) -> bool {
    self.preview.is_some() && self.studio.fixed_playhead
  }

  pub(in crate::review) fn set_fixed_playhead(&mut self, enabled: bool) {
    if self.preview.is_none() || self.scrub.is_some() || self.tape.dragging() {
      return;
    }
    self.studio.fixed_playhead = enabled;
    self.tape.resume_follow();
    self.tape.hover = None;
    self.follow_tape_view();
  }

  // Both the renderer and synchronous agent replies project the current clock.
  // A drag of a shot or the free navigator owns its viewport until release.
  fn overview_position(&self) -> Option<u64> {
    if self.files.active() {
      self.file_tape_position()
    } else {
      Some(self.tape_position())
    }
  }

  pub(in crate::review) fn projected_viewport(&self) -> Viewport {
    let mut view = self.tape.viewport;
    if !(self.tape.enabled || self.files.file_tape_enabled())
      || self.tape.moving_shot()
      || self.tape.thumb_grab.is_some()
    {
      return view;
    }
    let Some(position) = self.overview_position() else {
      return view;
    };
    view.set_pin(self.fixed_playhead().then_some(position));
    if !view.pinned()
      && view.zoomed()
      && self.tape.drag.is_none()
      && (!self.tape.detached || view.contains(position))
      && !self.comparison.playing()
    {
      view.follow(position, self.transport_rate());
    }
    view
  }

  pub(in crate::review) fn viewport_state(&self) -> (std::ops::Range<u64>, u64) {
    let view = self.projected_viewport();
    (view.start()..view.end(), view.span())
  }

  pub(in crate::review) fn tape_zoom_return(&self) -> Option<Viewport> {
    if !(self.tape.enabled || self.files.file_tape_enabled()) {
      return None;
    }
    self
      .tape
      .zoom_memory
      .target(self.projected_viewport(), self.overview_position())
  }

  pub(in crate::review) fn follow_tape_view(&mut self) {
    let view = self.projected_viewport();
    if self.tape.detached
      && self.tape.thumb_grab.is_none()
      && self.overview_position().is_some_and(|t| view.contains(t))
    {
      self.tape.resume_follow();
    }
    if self.tape.viewport != view {
      self.tape.viewport = view;
      self.tape.hover = None;
    }
  }

  // A trackpad can produce several events within a display frame. Accumulate
  // their distance, then decode only the latest position at each scrub tick.
  pub(in crate::review) fn poll_wheel_seek(&mut self, cx: &mut Context<Self>) {
    if let Some((time, since)) = self.tape.wheel_seek
      && since.elapsed() >= Duration::from_millis(45)
    {
      self.tape.wheel_seek = None;
      if self.fixed_playhead() && !self.comparison.active() {
        self.seek_tape(time, 0., cx);
      }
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
    self.follow_tape_view();
    let Some(row) = self.current_row() else {
      return;
    };
    let map = &self.tape.map;
    let focus = if matches!(zoom, Zoom::Recording) {
      map.recording_section(row).map(|s| map.recording_range(&s))
    } else {
      map.entry(row).map(|entry| entry.start_ms..entry.end_ms)
    };
    let position = self.tape_position();
    let before = self.tape.viewport;
    zoom.apply(
      &mut self.tape.viewport,
      position,
      focus,
      self.tape.zoom_memory,
    );
    let after = self.tape.viewport;
    self.tape.zoom_memory.observe(before, after, Some(position));
    if self.preview.is_some() && matches!(zoom, Zoom::Fit | Zoom::ToggleFit) {
      self.studio.fixed_playhead = after.pinned();
    }
    self.tape.hover = None;
    self.tape.detached = matches!(zoom, Zoom::ToggleFit) && !after.contains(position);
    self.follow_tape_view();
    self.focus_player(window, cx);
    cx.notify();
  }

  pub(in crate::review) fn fit_zoom_button(
    &self,
    id: &'static str,
    view: Viewport,
    target: Option<Viewport>,
    title: &str,
    shortcut: &str,
  ) -> Stateful<Div> {
    let (icon, tip) = if let Some(previous) = target {
      let pin = if previous.pinned() {
        " with fixed playhead"
      } else {
        ""
      };
      (
        Icon::RestoreZoom,
        format!("Restore {} zoom{pin}{shortcut}", previous.scale_label()),
      )
    } else {
      (Icon::Fit, format!("{title}{shortcut}"))
    };
    let button = icon_button(id, icon, view.fitted(), tip);
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
    button
  }

  pub(super) fn zoom_controls(&self, position: u64, width: Pixels, cx: &mut Context<Self>) -> Div {
    let viewport = self.tape.viewport;
    let show_slider = width >= px(if self.preview.is_some() { 1050. } else { 940. })
      && viewport.duration() > Viewport::MIN_SPAN;
    let label = viewport.scale_label();
    let control = |id: &'static str, action: Zoom, tip: &'static str| {
      let item = match action {
        Zoom::In => icon_button(id, Icon::ZoomIn, false, tip),
        Zoom::Out => icon_button(id, Icon::ZoomOut, false, tip),
        Zoom::ToggleFit => {
          let button = self.fit_zoom_button(id, viewport, self.tape_zoom_return(), tip, "    ⇧Z");
          #[cfg(feature = "visual-tests")]
          let button = button.when(self.offscreen && self.preview.is_none(), |b| {
            b.child(self.measure_file_button(control::FileButton::FitTape, 0))
          });
          button
        }
        Zoom::Frames => icon_button(
          id,
          Icon::ZoomFrames,
          viewport.span() == Viewport::MIN_SPAN && viewport.zoomed(),
          tip,
        ),
        Zoom::Center => icon_button(
          id,
          if position < viewport.start() {
            Icon::PlayheadLeft
          } else {
            Icon::PlayheadRight
          },
          true,
          tip,
        ),
        Zoom::Fit | Zoom::Span(_) | Zoom::Recording => unreachable!("No matching zoom bar control"),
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
      .when(show_slider, |bar| {
        bar.child(control("focus-clip", Zoom::Clip, "Zoom to this clip    Z"))
      })
      .child(control("zoom-out", Zoom::Out, "Zoom out    −"))
      .when(show_slider, |bar| bar.child(self.zoom_slider(&label, cx)))
      .when(!show_slider, |bar| {
        bar.child(control("focus-clip", Zoom::Clip, "Zoom to this clip    Z"))
      })
      .child(control("zoom-in", Zoom::In, "Zoom in    +"))
      .child(control(
        "zoom-frames",
        Zoom::Frames,
        "Show one second around the playhead    ⌥Z",
      ))
      .child(control(
        "fit-tape",
        Zoom::ToggleFit,
        if viewport.pinned() {
          "Show the entire timeline and release the playhead"
        } else if self.preview.is_some() {
          "Show the entire timeline"
        } else {
          "Show the entire source tape"
        },
      ))
  }

  // Free scrolling only pans. With the playhead fixed, rolling the tape
  // underneath it scrubs the sequence. Leave a pending comparison intact.
  pub(in crate::review) fn browse_tape(
    &mut self,
    anchor: f64,
    factor: Option<f64>,
    pan: f64,
    cx: &mut Context<Self>,
  ) {
    let previous = self.tape.viewport;
    if let Some(factor) = factor {
      self.tape.viewport.zoom(factor, anchor);
    } else {
      if previous.pinned() && self.comparison.active() {
        return;
      }
      self.tape.viewport.pan(pan);
      if previous.pinned() && self.tape.viewport != previous {
        let since = self
          .tape
          .wheel_seek
          .map(|(_, since)| since)
          .unwrap_or_else(std::time::Instant::now);
        self.tape.wheel_seek = Some((self.tape.viewport.time(0.5), since));
      }
    }
    if self.tape.viewport != previous {
      let at = self.overview_position();
      self
        .tape
        .zoom_memory
        .observe(previous, self.tape.viewport, at);
      self.tape.detached = at.is_none_or(|t| !self.tape.viewport.contains(t));
      self.tape.hover = self.tape.viewport.hit(anchor).map(Hover::Time);
      if self.skim.on_file_tape()
        && let Some(Hover::Time(time)) = self.tape.hover
      {
        let _ = self.skim_file_tape(
          time.min(self.tape.viewport.duration().saturating_sub(1)),
          false,
          cx,
        );
      }
      cx.notify();
    }
  }

  // File Tape and Clips share the upper navigator. The lower recording
  // ruler keeps its own viewport and always uses source milliseconds.
  pub(in crate::review) fn reset_file_tape_viewport(
    &mut self,
    viewport: Viewport,
    cx: &mut Context<Self>,
  ) {
    self.set_file_tape_viewport(viewport, cx);
    self.tape.zoom_memory = Default::default();
  }

  pub(in crate::review) fn set_file_tape_viewport(
    &mut self,
    viewport: Viewport,
    cx: &mut Context<Self>,
  ) {
    let at = self.file_tape_position();
    self
      .tape
      .zoom_memory
      .observe(self.tape.viewport, viewport, at);
    self.tape.viewport = viewport;
    self.tape.detached = at.is_none_or(|at| !viewport.contains(at));
    if self.skim.on_file_tape() && !self.skim.pinned() {
      self.clear_skim(cx);
    }
    cx.notify();
  }

  fn move_navigator(&mut self, bounds: Bounds<Pixels>, x: Pixels, cx: &mut Context<Self>) {
    let Some(grab) = self.tape.thumb_grab else {
      return;
    };
    self.tape.viewport.move_thumb(
      f32::from(x - bounds.left()) - grab,
      f32::from(bounds.size.width),
    );
    self.tape.detached = self
      .overview_position()
      .is_none_or(|t| !self.tape.viewport.contains(t));
    self.tape.hover = None;
    cx.stop_propagation();
    cx.notify();
  }

  pub(in crate::review) fn tape_navigator(&self, cx: &Context<Self>) -> Div {
    let position = self.overview_position();
    let viewport = self.tape.viewport;
    let full = Viewport::fit(viewport.duration());
    let geometry = Rc::new(Cell::new(None));
    let down = geometry.clone();
    let drag = geometry.clone();
    let finish = geometry.clone();
    let release =
      move |view: &mut Self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>| {
        if view.tape.drag.is_some()
          && let Some(bounds) = finish.get()
        {
          view.move_tape_drag(bounds, event.position, true, cx);
        }
        if view.tape.thumb_grab.take().is_some() {
          view.tape.detached = view
            .overview_position()
            .is_none_or(|t| !view.tape.viewport.contains(t));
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
            let edge = size.min(2.);
            bar(left, edge, 4., ACCENT);
            bar(left + size - edge, edge, 4., ACCENT);
            if let Some(position) = position {
              bar(
                (width - 2.) * full.fraction(position) as f32,
                2.,
                2.,
                PLAYHEAD,
              );
            }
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
            if viewport.pinned() {
              view.begin_tape_drag(bounds, event.position, full, DragTarget::Tape, window, cx);
              return;
            }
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
          if view.tape.drag.is_some() {
            view.move_tape_drag(bounds, event.position, false, cx);
          } else {
            view.move_navigator(bounds, event.position.x, cx);
          }
        }
      }))
      .on_mouse_up(MouseButton::Left, cx.listener(release.clone()))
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
