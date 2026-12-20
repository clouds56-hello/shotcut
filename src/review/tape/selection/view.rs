use super::*;
use std::{cell::Cell, rc::Rc};

pub(in crate::review) const GRIP: f32 = 12.;

// Stay inside the ruler and keep both targets clickable even when only a
// single output frame is selected at the very beginning or end of a tape.
pub(in crate::review) fn grips(left: f32, right: f32, width: f32) -> [f32; 2] {
  let last = (width - GRIP).max(GRIP);
  let start = (left - GRIP).clamp(0., last - GRIP);
  [start, right.clamp(start + GRIP, last)]
}

/// Use one layout for the clickable grips, selection shading and text exclusions.
pub(in crate::review::tape) struct RulerMarks {
  range: Range<u64>,
  left: f32,
  right: f32,
  width: f32,
  handles: [Option<f32>; 2],
}

impl RulerMarks {
  pub(in crate::review::tape) fn new(view: Viewport, width: f32, range: Range<u64>) -> Self {
    let pixel = |at| (view.fraction(at) as f32 * width).round();
    let (left, right) = (pixel(range.start), pixel(range.end));
    let [a, b] = grips(left, right, width);
    let handles = [
      view.contains(range.start).then_some(a),
      view.contains(range.end).then_some(b),
    ];
    Self {
      range,
      left,
      right,
      width,
      handles,
    }
  }

  pub(in crate::review::tape) fn clear(&self, left: f32, right: f32) -> bool {
    self
      .handles
      .iter()
      .flatten()
      .all(|x| right < x - 2. || left > x + GRIP + 2.)
  }
}

impl Review {
  pub(in crate::review::tape) fn timeline_selection(
    &self,
    marks: &RulerMarks,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    cx: &Context<Self>,
  ) -> Div {
    let (left, right, width) = (marks.left, marks.right, marks.width);
    let shade = || {
      div()
        .absolute()
        .top_0()
        .bottom_0()
        .bg(gpui::rgba(0x080a0d88))
    };
    let mut layer = div()
      .absolute()
      .inset_0()
      .child(shade().left_0().w(px(left)))
      .child(shade().right_0().w(px((width - right).max(0.))));
    if left == right && marks.handles == [None, None] {
      return layer;
    }
    layer = layer.child(
      div()
        .absolute()
        .top_0()
        .h(px(lanes::RULER))
        .left(px(left))
        .w(px((right - left).max(1.)))
        .bg(gpui::rgba(0xffbe6324))
        .border_b_2()
        .border_color(rgb(MARK_COLOR)),
    );
    for (edge, at, x, label) in [
      (Mark::In, marks.range.start, left, "In"),
      (Mark::Out, marks.range.end, right, "Out"),
    ] {
      let Some(handle_x) = marks.handles[edge as usize] else {
        continue;
      };
      if let Some(mark) = self
        .visible_mark(source_viewer::Pane::Timeline)
        .filter(|m| m.edge == edge)
      {
        layer = layer.child(
          self
            .preview_grip(mark, "preview-ruler", self.tape.viewport, width, cx)
            .left(px(handle_x))
            .top(px(2.))
            .bottom_auto()
            .h(px(lanes::RULER - 4.)),
        );
        continue;
      }
      let bounds = bounds.clone();
      let title = format!("Adjust timeline {label}   {}", format_time(at));
      let line = || div().w(px(1.)).h(px(8.)).bg(rgb(BASE));
      let handle = div()
        .id(("timeline-mark-handle", edge as usize))
        .role(gpui::Role::Slider)
        .aria_label(title.clone())
        .tooltip(hint(format!("{title}    Drag to adjust, Esc to cancel")))
        .absolute()
        .occlude()
        .cursor_col_resize()
        .left(px(handle_x))
        .w(px(GRIP))
        .top(px(2.))
        .h(px(lanes::RULER - 4.))
        .rounded(px(2.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(2.))
        .bg(rgb(if self.timeline_drag_edge() == Some(edge) {
          TEXT
        } else {
          MARK_COLOR
        }))
        .hover(|d| d.bg(rgb(TEXT)))
        .child(line())
        .child(line())
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(move |v, e: &gpui::MouseDownEvent, w, cx| {
            cx.stop_propagation();
            if let Some(rect) = bounds.get() {
              v.select_timeline(cx);
              v.begin_timeline_mark(edge, rect, e.position, v.tape.viewport, w, cx);
            }
          }),
        );
      #[cfg(feature = "visual-tests")]
      let handle = handle.child(self.measure_mark(edge));
      layer = layer
        .child(
          div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(x.min(width - 1.)))
            .w(px(1.))
            .bg(rgb(MARK_COLOR)),
        )
        .child(handle);
    }
    layer
  }

  pub(in crate::review::tape) fn timeline_marks_bar(
    &self,
    width: Pixels,
    cx: &Context<Self>,
  ) -> (Div, Option<Div>) {
    use TimelineMarks::*;
    let range = self.timeline_play_range();
    let (start, end) = self.tape.mark_edges();
    let compact = width < px(1000.);
    let control = |id: &'static str, icon, selected, title: &'static str, action| {
      let button = icon_button(id, icon, selected, title)
        .w(px(if compact { 24. } else { 28. }))
        .h(px(24.))
        .on_click(cx.listener(move |v, e: &gpui::ClickEvent, w, cx| {
          let m = e.modifiers();
          let action = match action {
            In {} if m.alt => ClearIn {},
            Out {} if m.alt => ClearOut {},
            In {} if m.shift => GoIn {},
            Out {} if m.shift => GoOut {},
            other => other,
          };
          v.timeline_mark_action(action, w, cx);
        }));
      #[cfg(feature = "visual-tests")]
      let button = button.child(self.measure_monitor(id));
      button
    };
    let bar = div()
      .flex()
      .flex_none()
      .items_center()
      .gap(px(2.))
      .child(control(
        "timeline-in",
        Icon::MarkIn,
        start.is_some(),
        "Mark In    I     Go to In    ⇧I     Clear In    ⌥I",
        In {},
      ))
      .child(control(
        "timeline-shot",
        Icon::MarkRange,
        false,
        "Mark current shot    X",
        Shot {},
      ))
      .child(control(
        "timeline-out",
        Icon::MarkOut,
        end.is_some(),
        "Mark Out    O     Go to Out    ⇧O     Clear Out    ⌥O",
        Out {},
      ));
    let Some(range) = range else {
      return (bar, None);
    };
    let frames = self.tape.frame_grid().preview(range.clone()).count();
    let duration = format_time(range.end - range.start);
    let tip = format!(
      "Zoom to marked range    Z     {} – {}    {duration}    {frames} frames",
      format_time(range.start),
      format_time(range.end)
    );
    let zoom = timecode(duration)
      .id("timeline-range-zoom")
      .role(gpui::Role::Button)
      .aria_label("Zoom to marked range")
      .text_color(rgb(MARK_COLOR))
      .cursor_pointer()
      .hover(|d| d.text_color(rgb(TEXT)))
      .px_1()
      .text_size(px(11.))
      .tooltip(hint(tip))
      .on_click(cx.listener(|v, _, w, cx| v.timeline_mark_action(Zoom {}, w, cx)));
    #[cfg(feature = "visual-tests")]
    let zoom = zoom.child(self.measure_monitor("timeline-range-zoom"));
    let active = self.marked_playback();
    let looping = active == Some(Audition::Loop);
    let actions = div()
      .flex()
      .flex_none()
      .items_center()
      .gap(px(2.))
      .child(zoom)
      .child(control(
        "timeline-play",
        Icon::PlayRange,
        active == Some(Audition::Once),
        "Play marked range once    /",
        Play {},
      ))
      .child(control(
        "timeline-loop",
        Icon::Loop,
        looping,
        if looping {
          "Stop looping marked range    ⌘L"
        } else {
          "Loop marked range    ⌘L"
        },
        Loop {},
      ))
      .child(control(
        "timeline-clear",
        Icon::Close,
        false,
        "Clear timeline marks    ⌥X",
        Clear {},
      ));
    if width >= px(725.) {
      return (bar.child(actions), None);
    }
    // Don't displace the timeline ruler or narrow the navigator when
    // marking a selection in a small window.
    let details = div()
      .flex()
      .items_center()
      .h(px(27.))
      .gap_2()
      .px_2()
      .text_size(px(11.))
      .bg(rgb(0x29251e))
      .text_color(rgb(MARK_COLOR))
      .child("Marked range")
      .child(timecode(format!(
        "{} – {}",
        format_time(range.start),
        format_time(range.end)
      )))
      .child(format!("{frames} frames"))
      .child(div().flex_1())
      .child(actions);
    (bar, Some(details))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn narrow_ranges_leave_room_for_both_handles() {
    assert_eq!(grips(0., 1., 600.), [0., 12.]);
    assert_eq!(grips(599., 600., 600.), [576., 588.]);
    assert_eq!(grips(220., 220., 600.), [208., 220.]);
  }
}
