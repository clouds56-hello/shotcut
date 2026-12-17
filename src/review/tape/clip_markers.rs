//! Clip annotations on V1 use the same placement numbers as the Edit Index.
//! Only their hit targets cluster. Never turn a pixel coordinate back into a seek.
use super::*;
use crate::review::marker_pins::{Pin, SIZE};
use gpui::{MouseDownEvent, MouseMoveEvent};
use std::ops::Range;
use transitions::Overlays;

const BLUE: u32 = 0x76b5ff;

impl Pin {
  fn visible(markers: &[ClipMarker], view: Viewport, width: f32) -> Vec<Self> {
    let first = markers.partition_point(|m| m.tape_ms < view.start());
    let positions = markers
      .iter()
      .enumerate()
      .skip(first)
      .take_while(|(_, m)| m.tape_ms <= view.end())
      .map(|(index, m)| (index, (view.fraction(m.tape_ms) as f32 * width).round()));
    Self::group(width, positions)
  }

  // Stack below the transition button when there is room. Leave both the
  // transition and the bottom reorder handle reachable on very short tracks.
  fn offset(&self, transitions: &[Range<f32>], height: f32) -> Option<f32> {
    let first = transitions.partition_point(|slot| slot.end <= self.left);
    let below = transitions
      .get(first)
      .is_some_and(|slot| slot.start < self.slot().end);
    let y = if below { 20. } else { 1. };
    (height >= y + SIZE).then_some(y)
  }
}

impl Review {
  pub(super) fn clip_marker_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let shown = !self.studio.tracks.hide_clip_markers;
    let tip = if shown {
      "Hide clip markers on V1"
    } else {
      "Show clip markers on V1"
    };
    let button = icon_button("timeline-markers", Icon::Marker, shown, tip)
      .size(px(21.))
      .mr(px(2.))
      .on_click(cx.listener(move |v, _, w, cx| {
        v.studio.tracks.hide_clip_markers = shown;
        v.focus_player(w, cx);
        cx.notify();
      }));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("timeline-markers"));
    button
  }

  pub(super) fn add_clip_markers(
    &self,
    overlays: &mut Overlays,
    width: f32,
    height: f32,
    cx: &Context<Self>,
  ) {
    let markers = self.tape.clip_markers();
    if markers.is_empty() || width < SIZE {
      return;
    }
    let view = self.tape.viewport;
    let current = self.current_index_marker();
    // A long marker may begin before the visible section of the shot.
    let rows = self.tape.map.visible_entries(view.start(), view.end());
    if rows.is_empty() {
      return;
    }
    let start = self.tape.timing().start_ms(rows.start);
    let first = markers.partition_point(|m| m.tape_ms < start);
    let mut ranges: Vec<Range<f32>> = Vec::new();
    for marker in markers[first..]
      .iter()
      .take_while(|m| m.tape_ms < view.end())
    {
      let Some(end) = marker.tape_end_ms.filter(|&t| t > view.start()) else {
        continue;
      };
      let x = view.fraction(marker.tape_ms) as f32 * width;
      let right = view.fraction(end) as f32 * width;
      if let Some(previous) = ranges.last_mut()
        && previous.end >= x
      {
        previous.end = previous.end.max(right);
      } else {
        ranges.push(x..right);
      }
    }
    let offset = if self.studio.tracks.hide_reuse || self.reuses().items.is_empty() {
      2.
    } else if self.reuses().stacked {
      10.
    } else {
      6.
    };
    overlays.bands.extend(ranges.into_iter().map(|span| {
      div()
        .absolute()
        .left(px(span.start))
        .w(px(span.end - span.start))
        .top(px(offset))
        .h(px(4.))
        .bg(rgb(BLUE))
        .border_y_1()
        .border_color(rgb(BASE))
    }));
    let mut slots = Vec::new();
    let pins = Pin::visible(markers, view, width);
    let compact = self.studio.tracks.thumbnails != crate::session::TimelineThumbnails::None
      && (height < SIZE * 1.5 || pins.len() as f32 * SIZE > width * 0.4);
    for pin in pins {
      let Some(offset) = pin.offset(&overlays.slots, height) else {
        continue;
      };
      // A pin can sit on the image. Only reserve its width on the text
      // track so a marker in the middle cannot displace both edge frames.
      if offset < SIZE && self.studio.tracks.thumbnails == crate::session::TimelineThumbnails::None
      {
        slots.push(pin.slot());
      }
      overlays.pins.push((pin.slot(), offset + SIZE));
      let hot = current.filter(|i| pin.indices.contains(i));
      let index = pin.target(hot.filter(|&i| {
        self.point_index == Some(markers[i].point) && self.tape_position() == markers[i].tape_ms
      }));
      let marker = markers[index];
      let key = self.tape.shot_key(marker.row);
      let point = &self.clip_at(key).time_points[marker.point];
      let count = pin.indices.len();
      let mut tip = format!(
        "{}   ·   {}\n{}",
        self.shot_id(key),
        playhead::format(marker.tape_ms),
        point.description
      );
      if count > 1 {
        tip.push_str(&format!("\nCycle {count} markers"));
      }
      tip.push_str("\nShift-click to show in Edit Index");
      let color = if hot.is_some() { ACCENT } else { BLUE };
      let button = pin
        .button("v1-marker", lanes::RULER + offset, color, tip, compact)
        .on_mouse_move(cx.listener(move |v, _: &MouseMoveEvent, _, cx| {
          if !v.tape.dragging() {
            cx.stop_propagation();
            let hover = Some(Hover::Time(marker.tape_ms));
            if v.tape.hover != hover {
              v.tape.hover = hover;
              cx.notify();
            }
          }
        }))
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(move |v, event: &MouseDownEvent, w, cx| {
            cx.stop_propagation();
            if v.tape.clip_markers().get(index) == Some(&marker)
              && v.tape.shot_key(marker.row) == key
              && v
                .seek_index_marker(index, event.modifiers.shift, cx)
                .is_ok()
            {
              v.focus_player(w, cx);
            }
          }),
        );
      #[cfg(feature = "visual-tests")]
      let button = button.when(pin.indices.start == 0, |b| {
        b.child(self.measure_monitor("v1-marker-first"))
      });
      overlays.buttons.push(button);
    }
    // Keep the label collision search ordered by both edges.
    if !slots.is_empty() {
      overlays.slots.extend(slots);
      overlays
        .slots
        .sort_unstable_by(|a, b| a.start.total_cmp(&b.start));
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn marker_groups_clip_to_the_viewport_and_retain_all_original_indices() {
    let markers = [100, 1500, 1500, 1512, 1800, 2499, 2500, 2700].map(|tape_ms| ClipMarker {
      tape_ms,
      row: 0,
      point: 0,
      source_ms: tape_ms,
      tape_end_ms: None,
      source_end_ms: None,
    });
    let mut view = Viewport::fit(4000);
    view.frame_window(1000, 2000);
    let pins = Pin::visible(&markers, view, 400.);
    assert_eq!(pins.len(), 3);
    assert_eq!(pins[0].left, 0.);
    assert_eq!(pins[0].indices, 1..4);
    assert_eq!(pins[0].target(Some(2)), 3);
    assert_eq!(pins[0].target(Some(3)), 1);
    assert_eq!(pins[1].indices, 4..5);
    assert_eq!(pins[2].indices, 5..7);
    assert_eq!(pins[2].slot().end, 400.);
    view.set_pin(Some(0));
    let pins = Pin::visible(&markers, view, 400.);
    assert_eq!(pins.len(), 1);
    assert_eq!(pins[0].slot(), 233.0..247.0);
  }

  #[test]
  fn transition_controls_and_reorder_handles_remain_reachable() {
    let pin = Pin {
      left: 42.,
      indices: 0..1,
    };
    let buttons = [0.0..22., 50.0..72.];
    assert_eq!(pin.offset(&buttons, 40.), Some(20.));
    assert_eq!(pin.offset(&buttons, 15.), None);
    assert_eq!(pin.offset(&buttons[..1], 15.), Some(1.));
  }
}
