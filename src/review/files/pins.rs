//! Recording bookmarks occupy the space between the timecodes and the
//! trim grips. Timeline-use brackets and the waveform remain unobstructed.
use super::*;
use crate::review::{
  marker_pins::{Pin, SIZE},
  timeline::Span,
};

impl Review {
  pub(in crate::review) fn file_marker_toggle(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    let count = self.files.selected()?.markers.len();
    if count == 0 {
      return None;
    }
    let shown = !self.files.hide_markers;
    let action = if shown { "Hide" } else { "Show" };
    let tip = format!("{action} clip markers on the recording ruler · {count}");
    let button = icon_button("recording-markers", Icon::Marker, shown, tip).on_click(cx.listener(
      move |v, _, w, cx| {
        v.files.hide_markers = shown;
        v.focus_player(w, cx);
        cx.notify();
      },
    ));
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| {
      b.child(self.measure_file_button(control::FileButton::ToggleMarkers, 0))
    });
    Some(button)
  }

  pub(super) fn add_file_pins(
    &self,
    track: Stateful<Div>,
    file: &SourceFile,
    span: Span,
    width: f32,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    if width < SIZE {
      return track;
    }
    let from = file.marker_ranges.partition_point(|r| r.end <= span.start);
    let bands = file.marker_ranges[from..]
      .iter()
      .take_while(|r| r.start < span.end)
      .map(|r| {
        div()
          .absolute()
          .left(relative(span.fraction(r.start)))
          .right(relative(1. - span.fraction(r.end)))
          .top(px(24.))
          .h(px(3.))
          .bg(rgb(TRANSITION))
      });
    let markers = &file.markers;
    let first = markers.partition_point(|m| m.source_ms < span.start);
    let positions = markers
      .iter()
      .enumerate()
      .skip(first)
      .take_while(|(_, m)| m.source_ms <= span.end && m.source_ms < self.snapshot.end_ms)
      .map(|(i, m)| (i, (span.fraction(m.source_ms) * width).round()));
    let current = self.current_file_marker();
    let generation = self.media_generation;
    let buttons = Pin::group(width, positions).into_iter().map(|pin| {
      let active = current.filter(|i| pin.indices.contains(i));
      let i = pin.target(active.filter(|&i| self.files.view.selected_marker == Some(markers[i])));
      let marker = markers[i];
      let clip = &self.library.clips[marker.clip];
      let point = &clip.time_points[marker.point];
      let mut tip = format!(
        "{:02}  ·  {}  ·  {}\n{}",
        i + 1,
        format_time(marker.source_ms),
        clip.segment_id,
        point.description
      );
      let count = pin.indices.len();
      if count > 1 {
        tip.push_str(&format!("\nCycle {count} markers"));
      }
      if !self.files.has_form() {
        tip.push_str("\nShift-click to show in File Inspector");
      }
      let color = if active.is_some() { ACCENT } else { TRANSITION };
      let button = pin
        .button("recording-marker", 15., color, tip, false)
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(move |v, event: &gpui::MouseDownEvent, w, cx| {
            cx.stop_propagation();
            if generation != v.media_generation
              || v.files.selected().and_then(|f| f.markers.get(i)) != Some(&marker)
            {
              return;
            }
            let result = v.seek_file_marker(i, false, cx);
            if result.is_ok() && event.modifiers.shift && !v.files.has_form() {
              if v.file_marker_rows(cx).position(i).is_none() {
                v.set_file_marker_query(String::new(), cx);
              }
              v.set_panels(None, Some(true));
              v.select_file_inspector(Inspector::Markers, cx);
            }
            v.finish_navigation(result, w, cx);
          }),
        );
      #[cfg(feature = "visual-tests")]
      let button = button.when(self.offscreen, |b| {
        b.child(self.measure_file_button(control::FileButton::MarkerPin, pin.indices.start))
      });
      button
    });
    track.children(bands).children(buttons)
  }
}
