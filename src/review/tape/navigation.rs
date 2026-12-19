use super::*;

/// A location outside the current interval. Leave the central part of the
/// row free for scrubbing and keep the timestamp inside the track.
pub(in crate::review) fn time_link(
  id: impl Into<gpui::ElementId>,
  forward: bool,
  width: f32,
  stamp: String,
  tip: String,
) -> Stateful<Div> {
  let icon = if forward { Icon::Next } else { Icon::Previous };
  div()
    .id(id)
    .role(gpui::Role::Button)
    .aria_label(tip.clone())
    .tooltip(hint(tip))
    .h_full()
    .flex()
    .items_center()
    .justify_center()
    .gap(px(2.))
    .px_1()
    .cursor_pointer()
    .hover(|b| b.bg(rgb(RAISED)).text_color(rgb(TEXT)))
    .when(forward, |b| b.flex_row_reverse())
    .child(icon.glyph(MUTED).size(px(14.)))
    .when(width >= 216., |b| b.child(stamp))
}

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
  pub(super) fn overview_position(&self) -> Option<u64> {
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
      || self.tape.music_drag.is_some()
      || self.tape.transition_drag.is_some()
      || self.tape.video_drag.is_some()
      || self.tape.gain_drag.is_some()
      || self.tape.mixer_drag.is_some()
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
    if matches!(zoom, Zoom::Clip)
      && !self.comparison.active()
      && let Some(range) = self.timeline_play_range()
    {
      self.zoom_to_marks(range, cx);
      self.focus_player(window, cx);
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
    let compact = self.preview.is_some() && width < px(940.);
    let focus_tip = if self.tape.marked_range().is_some() && !self.comparison.active() {
      "Zoom to marked range    Z"
    } else {
      "Zoom to this clip    Z"
    };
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
        Zoom::Fit | Zoom::Center | Zoom::Span(_) | Zoom::Recording => {
          unreachable!("No matching zoom bar control")
        }
        Zoom::Clip => button(id, label.clone(), false)
          .flex_none()
          .px_1()
          .w(px(50.))
          .tooltip(hint(tip)),
      };
      item
        .when(compact && !matches!(action, Zoom::Clip), |d| d.w(px(24.)))
        .on_click(cx.listener(move |view, _, window, cx| view.zoom_tape(action, window, cx)))
    };
    div()
      .flex()
      .items_center()
      .gap(px(if compact { 1. } else { 3. }))
      .flex_none()
      .when(viewport.duration() > Viewport::MIN_SPAN, |controls| {
        controls.child(self.playhead_locator(
          "playhead",
          viewport,
          Some(position),
          |v, w, cx| v.zoom_tape(Zoom::Center, w, cx),
          cx,
        ))
      })
      .when(show_slider, |bar| {
        bar.child(control("focus-clip", Zoom::Clip, focus_tip))
      })
      .child(control("zoom-out", Zoom::Out, "Zoom out    −"))
      .when(show_slider, |bar| bar.child(self.zoom_slider(&label, cx)))
      .when(!show_slider, |bar| {
        bar.child(control("focus-clip", Zoom::Clip, focus_tip))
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
    self.set_tape_window(viewport, cx);
    self.tape.zoom_memory = Default::default();
  }

  pub(in crate::review) fn set_tape_window(&mut self, viewport: Viewport, cx: &mut Context<Self>) {
    let at = self.overview_position();
    self
      .tape
      .zoom_memory
      .observe(self.tape.viewport, viewport, at);
    self.tape.viewport = viewport;
    self.tape.hover = None;
    self.tape.detached = at.is_none_or(|at| !viewport.contains(at));
    if self.skim.on_file_tape() && !self.skim.pinned() {
      self.clear_skim(cx);
    }
    cx.notify();
  }
}
