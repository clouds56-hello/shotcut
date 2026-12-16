//! Transition bounds stay on the output clock. Only the button has a minimum
//! width, so a short dissolve remains findable at fit zoom.
mod alignment;
mod curve;
mod editor;
mod inspector;
mod resize;
mod trim;
pub(in crate::review) use editor::duration_from_frames;
pub(in crate::review) use inspector::Entry;
pub(in crate::review) use resize::Drag;
pub(in crate::review) use trim::TransitionTrim;

use super::*;
use crate::timing::{
  Alignment, EditPoint, Transition, TransitionCurve, TransitionKind, TransitionPosition,
};
use gpui::{MouseDownEvent, PathBuilder, point, rgba};
use serde_json::{Value, json};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Overlays {
  pub(super) bands: Vec<Div>,
  pub(super) anchors: Vec<Div>,
  pub(super) buttons: Vec<Stateful<Div>>,
  pub(super) slots: Vec<Range<f32>>,
  pub(super) pins: Vec<(Range<f32>, f32)>,
}

impl Overlays {
  // A handle may share a column with a marker or transition, but not its hit target.
  pub(super) fn grip_top(&self, area: Range<f32>, height: f32) -> Option<f32> {
    let mut top: f32 = 0.;
    let i = self.slots.partition_point(|s| s.end <= area.start);
    if self.slots.get(i).is_some_and(|s| s.start < area.end) {
      top = 19.;
    }
    let first = self.pins.partition_point(|(s, _)| s.end <= area.start);
    for (_, bottom) in self.pins[first..]
      .iter()
      .take_while(|(s, _)| s.start < area.end)
    {
      top = top.max(*bottom);
    }
    (top + 12. <= height).then_some(top)
  }

  // Leave the transition diagonals clear when an image fits beside them.
  // A zoomed viewport can contain only overlap. Keep the image visible there
  // while avoiding any opaque buttons.
  pub(super) fn poster_span(&self, cell: Range<f32>, solo: Range<f32>) -> Range<f32> {
    let free = self.label_span(cell.start.max(solo.start)..cell.end.min(solo.end));
    if free.end - free.start >= crate::review::filmstrip::MIN_PAIR_WIDTH {
      free
    } else {
      self.label_span(cell)
    }
  }

  // On the labels-only track, duration text shares a line with the buttons.
  // Prefer the widest available interval if the viewport clips a button.
  pub(super) fn label_span(&self, cell: Range<f32>) -> Range<f32> {
    let first = self.slots.partition_point(|s| s.end <= cell.start);
    let mut start = cell.start;
    let mut best = start..start;
    for s in &self.slots[first..] {
      if s.start >= cell.end {
        break;
      }
      if s.start - start > best.end - best.start {
        best = start..s.start;
      }
      start = s.end;
    }
    if cell.end - start > best.end - best.start {
      start..cell.end
    } else {
      best
    }
  }
}

fn band(view: Viewport, range: Range<u64>, curve: TransitionCurve, width: f32, height: f32) -> Div {
  let left = view.fraction(range.start) as f32;
  let right = view.fraction(range.end) as f32;
  div()
    .absolute()
    .top_0()
    .h(px(height))
    .left(relative(left))
    .right(relative(1. - right))
    .bg(rgba(0xeab36730))
    .border_t_2()
    .border_color(rgb(TRANSITION))
    .when((right - left) * width >= 14., |d| {
      // Zooming or panning across one edge clips the existing diagonals.
      // Their crossing must not migrate to the middle of the viewport.
      let progress = |t: u64| {
        (t.clamp(range.start, range.end) - range.start) as f32 / (range.end - range.start) as f32
      };
      let a = progress(view.start());
      let b = progress(view.end());
      d.bg(rgba(0x281e136c)).child(
        canvas(
          |_, _, _| {},
          move |bounds, (), window, _| {
            let y = |f| bounds.top() + bounds.size.height * f;
            let mut path = PathBuilder::stroke(px(1.4));
            let steps = if curve.is_linear() { 1 } else { 32 };
            for incoming in [true, false] {
              let p = |x| {
                let mix = curve.at(f64::from(a + (b - a) * x)) as f32;
                point(
                  bounds.left() + bounds.size.width * x,
                  y(if incoming { 1. - mix } else { mix }),
                )
              };
              path.move_to(p(0.));
              for i in 1..=steps {
                path.line_to(p(i as f32 / steps as f32));
              }
            }
            if let Ok(lines) = path.build() {
              window.paint_path(lines, rgb(TRANSITION));
            }
          },
        )
        .size_full(),
      )
    })
}

fn button_bounds(center: f32, span: f32, width: f32) -> Range<f32> {
  let size = if span >= 142. {
    138.
  } else if span >= 80. {
    76.
  } else {
    22.
  };
  let size = f32::min(size, width);
  let left = (center - size * 0.5).clamp(0., width - size);
  left..left + size
}

impl Review {
  pub(super) fn transition_overlays(
    &self,
    width: f32,
    height: f32,
    top: f32,
    cx: &Context<Self>,
  ) -> Overlays {
    let mut result = Overlays::default();
    let events = self.tape.events();
    if self.preview.is_none() || events.len() == self.tape.keys().len() {
      return result;
    }
    let view = self.tape.viewport;
    let timing = self.tape.timing();
    let preview = self.proposed_transition();
    let first = self.tape.event_at(view.start()).unwrap_or(0);
    let last = self.tape.event_at(view.end()).unwrap_or(first);
    let active = self.tape.event_at(self.tape_position());
    let bounds = |event: EditEvent| {
      let mid = event.seek_ms(timing);
      let center = view.fraction(mid) as f32 * width;
      let (start, end) = (event.first_ms, timing.end_ms(event.row));
      let span = (view.fraction(end) - view.fraction(start)) as f32 * width;
      view
        .contains(mid)
        .then(|| button_bounds(center, span, width))
    };
    let reserved = active
      .and_then(|i| events.get(i))
      .filter(|e| e.transition.is_some())
      .and_then(|e| bounds(*e));
    // A dense overview keeps the current button and skips colliding neighbors.
    // Their true spans remain visible and all events are in the Edit Index.
    let mut prior = -2.;
    for (index, &event) in events.iter().enumerate().take(last + 1).skip(first) {
      let Some(kind) = event.transition else {
        continue;
      };
      if preview.is_some_and(|p| p.row == event.row) {
        // Only the proposed interval should occupy this edit during a gesture.
        continue;
      }
      let record = event.record(timing);
      if record.end <= view.start() || record.start >= view.end() {
        continue;
      }
      let duration = record.end - record.start;
      let curve = timing.outgoing(event.row).curve;
      result.bands.push(band(view, record, curve, width, height));
      if let Some(point) = timing.edit_point(event.row)
        && let Some(pin) = alignment::cut_line(view, point, width, height)
      {
        result.anchors.push(pin);
      }
      if self.comparison.active() || self.tape.moving_shot() {
        continue;
      }
      let Some(slot) = bounds(event) else { continue };
      let selected = active == Some(index);
      if !selected
        && (slot.start < prior + 2.
          || reserved
            .as_ref()
            .is_some_and(|r| slot.end + 2. > r.start && slot.start < r.end + 2.))
      {
        continue;
      }
      prior = slot.end;
      let size = slot.end - slot.start;
      let tip = format!(
        "Inspect {kind:?}    {} → {} · {duration} ms · {}",
        self.shot_id(self.tape.shot_key(event.row)),
        self.shot_id(self.tape.shot_key(event.row + 1)),
        curve.description()
      );
      let shade = if selected { BASE } else { TRANSITION };
      let item = div()
        .id(("inspect-transition", index))
        .role(gpui::Role::Button)
        .aria_label(tip.clone())
        .absolute()
        .left(px(slot.start))
        .top(px(top + 1.))
        .w(px(size))
        .h(px((height - 2.).min(18.)))
        .flex()
        .items_center()
        .justify_center()
        .gap_1()
        .rounded(px(2.))
        .overflow_hidden()
        .border_1()
        .border_color(rgb(if selected { BASE } else { TRANSITION }))
        .bg(rgb(if selected { TRANSITION } else { 0x2c241c }))
        .text_color(rgb(shade))
        .text_size(px(10.))
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(TEXT)))
        .child(Icon::Transition.glyph(shade).size(px(14.)))
        .when(size >= 76., |b| {
          b.child(if size >= 138. {
            format!("{kind:?} · {duration} ms")
          } else {
            format!("{duration} ms")
          })
        })
        .tooltip(hint(tip))
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(move |v, _: &MouseDownEvent, w, cx| {
            cx.stop_propagation();
            if v.tape.events().get(index) == Some(&event) && v.seek_event(event, true, cx).is_ok() {
              v.focus_player(w, cx);
            }
          }),
        );
      result.buttons.push(item);
      result.slots.push(slot);
    }
    result
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn video_fades_reserve_hit_targets_for_markers_and_joins() {
    let overlays = Overlays {
      slots: vec![0.0..22., 80.0..102.],
      pins: vec![(18.0..30., 25.)],
      ..Default::default()
    };
    assert_eq!(overlays.grip_top(20.0..32., 32.), None);
    assert_eq!(overlays.grip_top(20.0..32., 40.), Some(25.));
    assert_eq!(overlays.grip_top(77.0..89., 32.), Some(19.));
    assert_eq!(overlays.grip_top(30.0..42., 16.), Some(0.));
  }

  #[test]
  fn duration_labels_avoid_clipped_and_adjacent_buttons() {
    let overlays = Overlays {
      slots: vec![0.0..22., 60.0..82.],
      ..Default::default()
    };
    assert_eq!(overlays.label_span(0.0..65.), 22.0..60.);
    assert_eq!(overlays.label_span(70.0..130.), 82.0..130.);
    assert_eq!(overlays.label_span(150.0..200.), 150.0..200.);
    assert!(overlays.label_span(5.0..18.).is_empty());
  }

  #[test]
  fn edge_posters_avoid_the_entire_transition_where_space_permits() {
    let overlays = Overlays {
      slots: vec![260.0..340.],
      ..Default::default()
    };
    assert_eq!(overlays.poster_span(0.0..300., 0.0..210.), 0.0..210.);
    assert_eq!(overlays.poster_span(300.0..700., 390.0..700.), 390.0..700.);
    assert_eq!(overlays.poster_span(300.0..410., 410.0..410.), 340.0..410.);
    assert!(overlays.poster_span(280.0..300., 280.0..280.).is_empty());
  }

  #[test]
  fn short_transitions_keep_a_target_at_either_edge_and_gain_labels_at_high_zoom() {
    assert_eq!(button_bounds(1., 2., 600.), 0.0..22.);
    assert_eq!(button_bounds(599., 2., 600.), 578.0..600.);
    assert_eq!(button_bounds(225., 100., 600.), 187.0..263.);
    assert_eq!(button_bounds(380., 280., 600.), 311.0..449.);
  }
}
