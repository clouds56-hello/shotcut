use super::editor::frames;
use super::*;
use crate::render::clock::frame_start;
use gpui::{MouseMoveEvent, MouseUpEvent};

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Handle {
  Start,
  End,
  Slider,
  CurveStart,
  CurveEnd,
}

impl Handle {
  fn position(self) -> Option<TransitionPosition> {
    match self {
      Self::CurveStart => Some(TransitionPosition::FirstThird),
      Self::CurveEnd => Some(TransitionPosition::LastThird),
      _ => None,
    }
  }

  fn coordinate(self, p: gpui::Point<Pixels>) -> Pixels {
    if self.position().is_some() { p.y } else { p.x }
  }

  pub(super) fn control(self) -> &'static str {
    match self {
      Self::Start => "transition-start",
      Self::End => "transition-end",
      Self::Slider => "transition-duration",
      Self::CurveStart => "transition-curve-start",
      Self::CurveEnd => "transition-curve-end",
    }
  }
}

#[derive(Clone, Copy)]
pub(in crate::review) struct Drag {
  pub(super) original: EditPoint,
  pub(super) preview: EditPoint,
  pub(super) handle: Handle,
  origin: Pixels,
  last: Pixels,
  units_per_px: f64,
}

impl Drag {
  #[cfg(feature = "visual-tests")]
  pub(in crate::review) fn control(self) -> &'static str {
    self.handle.control()
  }

  pub(super) fn curve_position(self) -> Option<TransitionPosition> {
    self.handle.position()
  }

  fn update(&mut self, coordinate: Pixels, free: bool) {
    self.last = coordinate;
    let distance = f64::from(f32::from(coordinate - self.origin));
    let distance = if self.original.transition.alignment == Alignment::Center
      && matches!(self.handle, Handle::Start | Handle::End)
    {
      2. * distance
    } else {
      distance
    };
    let ms = self.original.transition.duration_ms;
    let limit = self.original.max_duration_ms();
    let raw = match self.handle {
      Handle::CurveStart | Handle::CurveEnd => {
        let start = self.handle == Handle::CurveStart;
        let curve = self.original.transition.curve;
        let change = if start { -distance } else { distance };
        let slope = (f64::from(curve.slope(start)) + change * self.units_per_px).round();
        self.preview.transition.curve = curve.with_slope(start, slope as u16);
        return;
      }
      Handle::Slider => distance * self.units_per_px,
      _ if distance.abs() < 1. => {
        self.preview = self.original;
        return;
      }
      Handle::Start => ms as f64 - distance * self.units_per_px,
      Handle::End => ms as f64 + distance * self.units_per_px,
    }
    .round()
    .clamp(0., limit as f64) as u64;
    let duration = if free || raw == 0 || raw == limit || raw == ms {
      raw
    } else {
      frame_start(frames(raw).max(1)).min(limit)
    };
    let duration = if self.original.transition.alignment == Alignment::Center && duration == 1 {
      2
    } else {
      duration
    };
    self.preview = self.original.resized(duration);
  }
}

impl Review {
  pub(in crate::review) fn transition_drag_state(&self) -> Value {
    let Some(drag) = self.tape.transition_drag else {
      return Value::Null;
    };
    let mut info = self.edit_view(None).transition_info(drag.preview);
    info["preview_ms"] = json!(self.transition_preview_time(drag.preview));
    info["handle"] = json!(drag.handle);
    info
  }

  pub(super) fn start_transition_drag(
    &mut self,
    point: EditPoint,
    handle: Handle,
    scale: (Pixels, f64),
    e: &MouseDownEvent,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.can_edit_transition() || self.tape.timing().edit_point(point.row) != Some(point) {
      return;
    }
    self.focus_player(w, cx);
    self.select_timeline(cx);
    self.pause_for_input(cx);
    self.clear_skim(cx);
    self.tape.hover = None;
    let mut drag = Drag {
      original: point,
      preview: point,
      origin: scale.0,
      units_per_px: scale.1,
      last: handle.coordinate(e.position),
      handle,
    };
    drag.update(drag.handle.coordinate(e.position), e.modifiers.alt);
    self.tape.transition_drag = Some(drag);
    cx.notify();
  }

  pub(in crate::review) fn transition_drag_layer(&self, cx: &Context<Self>) -> Stateful<Div> {
    div()
      .id("transition-drag")
      .absolute()
      .inset_0()
      .occlude()
      .when_else(
        self.preview_curve_position().is_some(),
        |d| d.cursor_row_resize(),
        |d| d.cursor_col_resize(),
      )
      .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
        if e.pressed_button == Some(MouseButton::Left) {
          if let Some(drag) = v.tape.transition_drag.as_mut() {
            drag.update(drag.handle.coordinate(e.position), e.modifiers.alt);
          }
        } else {
          v.tape.transition_drag = None;
        }
        cx.notify();
        cx.stop_propagation();
      }))
  }

  pub(in crate::review) fn finish_transition_drag(
    &mut self,
    e: &MouseUpEvent,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if e.button != MouseButton::Left {
      return;
    }
    let Some(mut drag) = self.tape.transition_drag.take() else {
      return;
    };
    if drag.last != drag.handle.coordinate(e.position) {
      drag.update(drag.handle.coordinate(e.position), e.modifiers.alt);
    }
    if let Some(at) = drag.curve_position() {
      self.commit_transition_curve(drag.original, drag.preview.transition.curve, Some(at), cx);
    } else if drag.original != drag.preview {
      self.commit_transition(drag.original, drag.preview.transition, cx);
    } else if drag.handle != Handle::Slider {
      self.focus_player(w, cx);
      self.focus_transition(drag.original, cx);
    }
    cx.stop_propagation();
    cx.notify();
  }

  pub(in crate::review::tape) fn transition_guide(
    &self,
    width: f32,
    top: f32,
    height: f32,
    bottom: f32,
  ) -> Option<Div> {
    let next = self.proposed_transition()?;
    let old = self.tape.timing().edit_point(next.row)?;
    let ms = next.transition.duration_ms;
    let delta = i128::from(old.transition.ripple_ms()) - i128::from(next.transition.ripple_ms());
    let curve_at = self.preview_curve_position();
    let label = if let Some(at) = curve_at {
      let progress = next.video_progress(next.time_at(at));
      format!(
        "{}   ·   Video {:.0}%",
        next.transition.curve.label(),
        progress * 100.
      )
    } else if let Some(plan) = self.transition_trim_plan() {
      format!("{ms} ms   ·   Timeline {:+} ms", plan.timeline_delta_ms)
    } else if !old.transition.alignment.is_overlap() {
      format!("{ms} ms   ·   Cut {}", format_time(next.anchor()))
    } else if ms == 0 {
      format!("Cut   ·   Timeline {delta:+} ms")
    } else {
      format!("{ms} ms   ·   Timeline {delta:+} ms")
    };
    // While dragging the right edge, hold the left edge in place on the old
    // ruler. The entire downstream section ripples only on release.
    let right = self
      .tape
      .transition_drag
      .is_some_and(|d| d.handle == Handle::End);
    let range = if right && old.transition.alignment.is_overlap() {
      old.start()..old.start().saturating_add(ms)
    } else {
      next.start()..next.end_ms
    };
    let anchor = if let Some(at) = curve_at {
      next.time_at(at)
    } else if right {
      range.end
    } else {
      range.start
    };
    let view = self.tape.viewport;
    let x = view.fraction(anchor) as f32 * width;
    Some(
      div()
        .absolute()
        .inset_0()
        .when(ms > 0, |d| {
          d.child(
            band(view, range, next.transition.curve, width, height)
              .top(px(top))
              .border_2()
              .border_color(rgb(TRANSITION)),
          )
        })
        .when_some(
          super::alignment::cut_line(view, next, width, height),
          |d, pin| d.child(pin.top(px(top))),
        )
        .child(waveforms::drag_guide(label, x, width, bottom, TRANSITION)),
    )
  }
}

// The upper strip belongs to V1 fades, transition labels and marker pins.
// Put edit handles in the lower part of the image, above the name bar.
impl Review {
  pub(in crate::review::tape) fn add_edit_handles(
    &self,
    overlays: &mut Overlays,
    rows: Range<usize>,
    width: f32,
    height: f32,
    top: f32,
    cx: &Context<Self>,
  ) {
    if height < 33. || width < 24. || !self.can_edit_transition() {
      return;
    }
    let timing = self.tape.timing();
    let view = self.tape.viewport;
    let scale = view.span() as f64 / f64::from(width);
    let selected = self.current_edit();
    let preview = self.proposed_transition();
    let y = height - 14.;
    let mut last = -2.;
    let pixel = |time| view.fraction(time) as f32 * width;
    for row in rows {
      let Some(point) = timing.edit_point(row) else {
        continue;
      };
      if preview.is_some_and(|p| p.row == row) {
        continue;
      }
      let current = selected == Some(point);
      let active = current && self.studio.section == studio::Section::Transition;
      let cut = point.transition.kind == TransitionKind::Cut;
      if cut {
        let before = pixel(point.end_ms) - pixel(timing.cut_ms(row));
        let after = pixel(timing.placement_range(row + 1).end) - pixel(point.end_ms);
        if before.min(after) < 16. {
          continue;
        }
      }
      for edge in [Handle::Start, Handle::End] {
        if cut && edge == Handle::End
          || matches!(
            (point.transition.alignment, edge),
            (Alignment::Start, Handle::Start) | (Alignment::End, Handle::End)
          )
        {
          continue;
        }
        let time = if edge == Handle::Start {
          point.start()
        } else {
          point.end_ms
        };
        if !view.contains(time) {
          continue;
        }
        let w = if cut { 20. } else { 10. };
        let x = (pixel(time) - w * 0.5).clamp(0., width - w);
        // Suppress both edges of very short overlaps instead of hiding
        // the intersection. The center button and Inspector remain usable.
        if !cut && pixel(point.end_ms) - pixel(point.start()) < 15.
          || x < last + 2.
          || overlays
            .grip_top(x..x + w, height)
            .is_none_or(|offset| offset + 12. > y)
        {
          continue;
        }

        last = x + w;
        let id = if cut {
          "transition-select"
        } else {
          edge.control()
        };
        let label = if cut {
          format!(
            "Inspect cut    {} → {} · Double-click for a dissolve · ⌘T",
            self.shot_id(self.tape.shot_key(row)),
            self.shot_id(self.tape.shot_key(row + 1))
          )
        } else {
          format!(
            "Resize {:?}    {} ms · Hold ⌥ for milliseconds",
            point.transition.kind, point.transition.duration_ms
          )
        };
        let button = div()
          .id((id, row))
          .absolute()
          .top(px(top + y))
          .left(px(x))
          .w(px(w))
          .h(px(13.))
          .rounded(px(2.))
          .flex()
          .items_center()
          .justify_center()
          .aria_label(label.clone())
          .tooltip(hint(label))
          .role(if cut {
            gpui::Role::Button
          } else {
            gpui::Role::Slider
          })
          .bg(rgba(0x1c1510e6))
          .when(!active && cut, |d| d.opacity(0.))
          .hover(|s| s.opacity(1.).bg(rgb(0x61411c)));
        #[cfg(feature = "visual-tests")]
        let button = button.when(current && self.offscreen, |d| {
          d.child(self.measure_monitor(id))
        });
        let button = if cut {
          button
            .cursor_pointer()
            .child(Icon::Transition.glyph(TRANSITION).size(px(14.)))
            .on_mouse_down(
              MouseButton::Left,
              cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                if v.can_edit_transition() && v.tape.timing().edit_point(row) == Some(point) {
                  v.focus_player(w, cx);
                  if e.click_count == 2 && point.max_duration_ms() > 0 {
                    v.commit_transition(point, point.standard(), cx);
                  } else {
                    v.focus_transition(point, cx);
                  }
                }
              }),
            )
        } else {
          button
            .cursor_col_resize()
            .child(
              div()
                .w(px(3.))
                .h(px(9.))
                .rounded(px(1.))
                .bg(rgb(TRANSITION)),
            )
            .on_mouse_down(
              MouseButton::Left,
              cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                v.start_transition_drag(point, edge, (e.position.x, scale), e, w, cx);
              }),
            )
        };
        overlays.buttons.push(button);
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn transition_edits_follow_either_edge_and_fit_the_timeline() {
    let original = EditPoint {
      row: 2,
      transition: Transition {
        kind: TransitionKind::Blur,
        duration_ms: 425,
        ..Default::default()
      },
      end_ms: 1700,
      handles: crate::timing::Handles::default(),
      limits: crate::timing::Limits {
        overlap: 610,
        start: 410,
        end: 300,
        center: 600,
      },
    };
    for (handle, dir) in [(Handle::Start, -1.), (Handle::End, 1.)] {
      let mut d = Drag {
        original,
        preview: original,
        origin: px(60.),
        units_per_px: 5.,
        last: px(60.),
        handle,
      };
      d.update(px(60.), false);
      assert_eq!(d.preview, original);
      d.update(px(60. + 14. * dir), false);
      assert_eq!(d.preview.transition.duration_ms, 500);
      d.update(px(60. + 14. * dir), true);
      assert_eq!(d.preview.transition.duration_ms, 495);
      d.update(px(60. + 100. * dir), false);
      assert_eq!(d.preview.transition.duration_ms, 610);
      d.update(px(60. - 100. * dir), false);
      assert_eq!(d.preview.transition, Transition::default());
      d.update(px(60. - 5. * dir), false);
      assert_eq!(d.preview.transition.kind, TransitionKind::Blur);
    }
  }
}
