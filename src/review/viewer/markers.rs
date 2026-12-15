//! A monitor-only readout. Keep it below the viewer input layer so a click,
//! wheel or drag on the text behaves exactly like one on the picture.
use super::*;
use serde::Serialize;

#[derive(Serialize)]
pub(in crate::review) struct ViewerMarker<'a> {
  marker: usize,
  index_marker: Option<usize>,
  file_marker: Option<usize>,
  shot_id: Option<&'a str>,
  clip_id: &'a str,
  source_ms: u64,
  tape_ms: Option<u64>,
  description: &'a str,
}

impl<'a> ViewerMarker<'a> {
  pub(in crate::review) fn source(
    clip: &'a Clip,
    index: usize,
    file_marker: Option<usize>,
  ) -> Self {
    let point = &clip.time_points[index];
    Self {
      marker: index + 1,
      index_marker: None,
      file_marker,
      shot_id: None,
      clip_id: &clip.segment_id,
      source_ms: point.time_ms,
      tape_ms: None,
      description: &point.description,
    }
  }

  pub(super) fn overlay(&self) -> impl IntoElement + use<> {
    let clock = self
      .tape_ms
      .map_or_else(|| format_time(self.source_ms), playhead::format);
    let number = self
      .index_marker
      .or(self.file_marker)
      .unwrap_or(self.marker);
    let color = if self.file_marker.is_some() {
      TRANSITION
    } else {
      SPEED
    };
    let header = div()
      .flex()
      .items_center()
      .gap_1()
      .text_size(px(11.))
      .text_color(rgb(color))
      .child(Icon::Marker.glyph(color).size(px(13.)))
      .child(format!("{number:02}"))
      .child(timecode(clock).text_size(px(11.)).flex_none())
      .child(
        div()
          .min_w(px(0.))
          .truncate()
          .child(self.shot_id.unwrap_or(self.clip_id).to_owned()),
      );
    let description = self.description.to_owned();
    // A tall timeline can leave very little actual picture height even
    // on a wide screen. Measure the monitor after laying out the panels.
    canvas(
      move |bounds, window, cx| {
        let compact = bounds.size.height < px(270.);
        let short = bounds.size.height < px(230.);
        let gap = if compact { px(5.) } else { px(10.) };
        let card = div()
          .absolute()
          .left(gap)
          .top(gap)
          .max_w((bounds.size.width - gap * 2.).min(px(if compact { 610. } else { 328. })))
          .px_2()
          .py_1()
          .bg(gpui::rgba(0x0c1119e6))
          .rounded(px(3.))
          .border_l_2()
          .border_color(rgb(color))
          .text_size(px(if compact { 11. } else { 12. }))
          .text_color(rgb(TEXT))
          .overflow_hidden()
          .when(!compact, |d| d.child(header))
          .child(
            div()
              .when_else(
                short,
                |line| line.truncate(),
                |line| line.line_clamp(if compact { 2 } else { 3 }).text_ellipsis(),
              )
              .child(description),
          );
        let mut overlay = div().relative().size_full().child(card).into_any_element();
        overlay.prepaint_as_root(
          bounds.origin,
          bounds.size.map(AvailableSpace::Definite),
          window,
          cx,
        );
        overlay
      },
      |_, mut overlay, window, cx| overlay.paint(window, cx),
    )
    .absolute()
    .inset_0()
    .size_full()
  }
}

impl Review {
  pub(super) fn toggle_viewer_markers(&mut self, cx: &mut Context<Self>) {
    let viewer = self.picture_settings_mut(self.tool_pane());
    viewer.markers = !viewer.markers;
    cx.notify();
  }

  pub(super) fn viewer_marker_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let shown = self.picture_settings(self.tool_pane()).markers;
    let tip = if shown {
      "Hide marker overlays    ⌥M"
    } else {
      "Show marker overlays when paused    ⌥M"
    };
    let button = icon_button("viewer-markers", Icon::Marker, shown, tip)
      .on_click(cx.listener(|v, _, _, cx| v.toggle_viewer_markers(cx)));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("viewer-markers"));
    button
  }

  pub(in crate::review) fn viewer_marker(&self) -> Option<ViewerMarker<'_>> {
    if !self.active_panels().viewer.markers
      || self.transport_rate() != 0.
      || self.comparison.active()
      || self.viewer_skim().is_some()
      || !self.snapshot.ready
      || self.snapshot.seeking
      || self.snapshot.error.is_some()
      || self.scrub.is_some()
      || self.tape.dragging()
    {
      return None;
    }
    if self.preview.is_some() {
      let clip = self.current()?;
      let index = self.current_index_marker()?;
      let marker = self.tape.clip_markers()[index];
      if Some(marker.row) != self.current_row() {
        return None;
      }
      return Some(ViewerMarker {
        marker: marker.point + 1,
        index_marker: Some(index + 1),
        file_marker: None,
        shot_id: Some(self.shot_id(self.tape.shot_key(marker.row))),
        clip_id: &clip.segment_id,
        source_ms: marker.source_ms,
        tape_ms: Some(marker.tape_ms),
        description: &clip.time_points[marker.point].description,
      });
    }
    let (clip, index, file_marker) = if self.files.active() {
      let file = self.files.selected()?;
      let i = self.current_file_marker()?;
      let marker = file.markers[i];
      (&self.library.clips[marker.clip], marker.point, Some(i + 1))
    } else {
      let clip = self.current()?;
      (
        clip,
        self.source_marker_at(clip, self.source_position(clip), self.point_index)?,
        None,
      )
    };
    Some(ViewerMarker::source(clip, index, file_marker))
  }

  // A variable-rate recording has its own frame clock. Avoid a native
  // sample lookup on each playback tick or while a seek is pending.
  pub(in crate::review) fn source_marker_at(
    &self,
    clip: &Clip,
    time: u64,
    selected: Option<usize>,
  ) -> Option<usize> {
    let sample = if self.transport_rate() == 0. && !self.snapshot.seeking && self.scrub.is_none() {
      self
        .player
        .as_ref()
        .ok()?
        .frame_bounds()
        .filter(|r| r.contains(&time))
    } else {
      None
    };
    Self::marker_on_frame(clip, time, selected, sample)
  }

  pub(in crate::review) fn marker_on_frame(
    clip: &Clip,
    time: u64,
    selected: Option<usize>,
    sample: Option<std::ops::Range<u64>>,
  ) -> Option<usize> {
    clip
      .time_points
      .iter()
      .enumerate()
      .filter(|(_, p)| match p.end_ms {
        Some(end) => (p.time_ms..end).contains(&time),
        None => p.time_ms == time || sample.as_ref().is_some_and(|r| r.contains(&p.time_ms)),
      })
      .min_by_key(|(i, p)| (p.time_ms.abs_diff(time), Some(*i) != selected))
      .map(|(index, _)| index)
  }
}
