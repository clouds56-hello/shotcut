use super::*;
use crate::review::{tape::Zoom, timeline::Span, viewport::Viewport};

impl Review {
  // AVFoundation tracks can start after time zero. Only the viewport is
  // relative to the video track. Agent, ruler and marks use source time.
  fn recording_view(&self) -> Viewport {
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
      .or_else(|| {
        self
          .matched_span()
          .filter(|s| s.contains(&self.file_time()))
      })
      .or_else(|| {
        let clip = &self.library.clips[self.active_file_clip()?];
        let range = self.file_range();
        Some(clip.start_ms.max(range.start)..clip.end_ms.min(range.end))
      })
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
    zoom.apply(&mut view, position, focus);
    self.files.view.viewport = view;
    // Let the user inspect an earlier range without seeking away from
    // the paused frame. Follow resumes as soon as the transport moves.
    self.files.view.detached_at = (!view.contains(position)).then(|| self.file_time());
    self.focus_player(window, cx);
    cx.notify();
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
        button("focus-file-range", format!("{:.0}×", view.scale()), false)
          .flex_none()
          .w(px(46.))
          .px_1()
          .tooltip(hint("Zoom to marked range or current clip    Z"))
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
      .child(control(
        "fit-file",
        Icon::Fit,
        Zoom::Fit,
        !zoomed,
        "Show the full recording    ⇧Z",
      ))
  }
}
