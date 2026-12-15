use super::*;
use crate::review::{tape::Zoom, timeline::Span, viewport::Viewport};

impl Review {
  // AVFoundation tracks can start after time zero. Only the viewport is
  // relative to the video track. Agent, ruler and marks use source time.
  pub(super) fn recording_view(&self) -> Viewport {
    let range = self.file_range();
    let mut view = self
      .files
      .view
      .viewport
      .resized(range.end.saturating_sub(range.start));
    let at = self.file_time();
    if self.dragged_mark().is_none()
      && view.zoomed()
      && (self.files.view.detached_at != Some(at) || self.transport_rate() != 0.)
    {
      view.follow(at.saturating_sub(range.start), self.transport_rate());
    }
    view
  }

  pub(in crate::review) fn follow_file_view(&mut self) {
    if !self.snapshot.ready || self.dragged_mark().is_some() {
      return;
    }
    self.files.view.viewport = self.recording_view();
    if self
      .files
      .view
      .selected_marker
      .is_some_and(|m| m.source_ms != self.file_time())
      && !matches!(self.snapshot.audition, Some(Audition::Around(_)))
    {
      self.files.view.selected_marker = None;
    }
    if self.files.view.detached_at != Some(self.file_time()) || self.transport_rate() != 0. {
      self.files.view.detached_at = None;
    }
  }

  pub(in crate::review) fn file_view_span(&self) -> Span {
    let view = self.recording_view();
    let origin = self.snapshot.start_ms;
    Span {
      start: origin + view.start(),
      end: origin + view.end(),
    }
  }

  fn file_focus_range(&self) -> Option<Range<u64>> {
    self
      .selection()
      .or_else(|| self.matched_shot_at_playhead())
      .or_else(|| {
        let clip = &self.library.clips[self.active_file_clip()?];
        let range = self.file_range();
        Some(clip.start_ms.max(range.start)..clip.end_ms.min(range.end))
      })
  }

  pub(in crate::review) fn recording_zoom_return(&self) -> Option<Viewport> {
    let position = self.file_time().saturating_sub(self.snapshot.start_ms);
    self
      .files
      .view
      .zoom_memory
      .target(self.recording_view(), Some(position))
  }

  pub(in crate::review) fn zoom_file(
    &mut self,
    zoom: Zoom,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.files.active() || self.scrub.is_some() || !self.snapshot.ready {
      return;
    }
    let origin = self.snapshot.start_ms;
    let position = self.file_time().saturating_sub(origin);
    let mut view = self.recording_view();
    let focus = self
      .file_focus_range()
      .map(|span| span.start - origin..span.end - origin);
    zoom.apply(&mut view, position, focus, self.files.view.zoom_memory);
    self.set_file_view(view, cx);
    self.focus_player(window, cx);
  }

  // Keep a paused frame in the viewer while inspecting a different part
  // of the file. The next transport movement brings it back onto the ruler.
  pub(in crate::review) fn set_file_view(&mut self, view: Viewport, cx: &mut Context<Self>) {
    let at = self.file_time();
    let before = self.recording_view();
    self.files.view.zoom_memory.observe(
      before,
      view,
      Some(at.saturating_sub(self.snapshot.start_ms)),
    );
    self.files.view.viewport = view;
    self.files.view.detached_at =
      (!view.contains(at.saturating_sub(self.snapshot.start_ms))).then_some(at);
    cx.notify();
  }

  pub(in crate::review) fn browse_file(
    &mut self,
    anchor: f64,
    factor: Option<f64>,
    pan: f64,
    cx: &mut Context<Self>,
  ) {
    if !self.snapshot.ready {
      return;
    }
    let mut view = self.recording_view();
    let previous = view;
    if let Some(factor) = factor {
      view.zoom(factor, anchor);
    } else {
      view.pan(pan);
    }
    if previous != view {
      self.set_file_view(view, cx);
    }
  }

  pub(in crate::review) fn file_window_from(
    &self,
    start: u64,
    span: Option<u64>,
  ) -> Result<Viewport, String> {
    if !self.files.active() || !self.file_range().contains(&start) {
      return Err("Choose a viewport start inside the open recording.".into());
    }
    let mut view = self.recording_view();
    view.window_from(start - self.snapshot.start_ms, span.unwrap_or(view.span()));
    Ok(view)
  }

  pub(in crate::review) fn file_zoom_controls(&self, width: Pixels, cx: &Context<Self>) -> Div {
    let view = self.recording_view();
    let zoomed = view.zoomed();
    let at = self.file_time().saturating_sub(self.snapshot.start_ms);
    let control = |id: &'static str, icon, action, active, tip: &'static str| {
      icon_button(id, icon, active, tip)
        .w(px(27.))
        .on_click(cx.listener(move |v, _, w, cx| v.zoom_file(action, w, cx)))
    };
    let wide = width >= px(755.);
    let compact = width < px(570.);
    div()
      .flex()
      .items_center()
      .gap(px(2.))
      .flex_none()
      .when(!view.contains(at), |d| {
        d.child(control(
          "show-file-time",
          if at < view.start() {
            Icon::PlayheadLeft
          } else {
            Icon::PlayheadRight
          },
          Zoom::Center,
          true,
          "Show playhead",
        ))
      })
      .when(!compact, |d| {
        d.child(control(
          "file-zoom-out",
          Icon::ZoomOut,
          Zoom::Out,
          false,
          "Zoom out    −",
        ))
      })
      .child(
        button("focus-file-range", view.scale_label(), false)
          .flex_none()
          .w(px(46.))
          .px_1()
          .tooltip(hint(
            "Frame marks, matched shot or current clip    Z   ·   Pinch or ⌥ scroll on the ruler to zoom",
          ))
          .on_click(cx.listener(|v, _, w, cx| v.zoom_file(Zoom::Clip, w, cx))),
      )
      .when(!compact, |d| {
        d.child(control(
          "file-zoom-in",
          Icon::ZoomIn,
          Zoom::In,
          false,
          "Zoom in    +",
        ))
      })
      .when(wide, |d| {
        d.child(control(
          "file-frames",
          Icon::ZoomFrames,
          Zoom::Frames,
          view.span() == Viewport::MIN_SPAN && zoomed,
          "Show one second around the playhead    ⌥Z",
        ))
      })
      .child(self.fit_zoom_button("fit-file", view, self.recording_zoom_return(), "Show the full recording", "    ⇧Z")
        .w(px(27.))
        .on_click(cx.listener(|v, _, w, cx| v.zoom_file(Zoom::ToggleFit, w, cx))))
  }
}
