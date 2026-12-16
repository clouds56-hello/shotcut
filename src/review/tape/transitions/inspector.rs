use super::editor::frames;
use super::resize::Handle;
use super::*;
use crate::render::clock::{frame_at, frame_start};
use gpui::KeyDownEvent;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Unit {
  Frames,
  Ms,
}

pub(in crate::review) struct Entry {
  point: EditPoint,
  unit: Unit,
  focus: FocusHandle,
  number: number::Number,
}

impl Unit {
  fn id(self) -> &'static str {
    if self == Self::Ms {
      "transition-ms"
    } else {
      "transition-frames"
    }
  }
  fn value(self, ms: u64) -> u64 {
    if self == Self::Ms { ms } else { frames(ms) }
  }
  fn limit(self, point: EditPoint) -> u64 {
    if self == Self::Ms {
      point.max_duration_ms()
    } else {
      frame_at(point.max_duration_ms())
    }
  }
}

impl Entry {
  fn shown(&self) -> String {
    if self.number.bad_paste {
      "—".into()
    } else if self.number.text.is_empty() {
      self
        .unit
        .value(self.point.transition.duration_ms)
        .to_string()
    } else {
      self.number.text.clone()
    }
  }

  pub(super) fn preview(&self) -> Option<EditPoint> {
    if self.number.bad_paste {
      return None;
    }
    if self.number.text.is_empty() {
      return Some(self.point);
    }
    let n = self.number.text.parse::<u64>().ok()?;
    if n > self.unit.limit(self.point) {
      return None;
    }
    let ms = if self.unit == Unit::Ms {
      n
    } else {
      frame_start(n)
    };
    let next = self.point.resized(ms);
    (next.transition.duration_ms == ms).then_some(next)
  }
}

impl EditPoint {
  pub(super) fn resized(self, ms: u64) -> Self {
    let duration_ms = ms.min(self.max_duration_ms());
    let kind = match (duration_ms, self.transition.kind) {
      (0, _) => TransitionKind::Cut,
      (_, TransitionKind::Cut) => TransitionKind::Dissolve,
      (_, kind) => kind,
    };
    let next = if kind == TransitionKind::Cut {
      Transition::default()
    } else {
      Transition {
        kind,
        duration_ms,
        ..self.transition
      }
    };
    self.with(next).unwrap_or(self)
  }
}

impl Review {
  pub(in crate::review) fn transition_input_state(&self) -> Value {
    let Some(input) = &self.transition_entry else {
      return Value::Null;
    };
    json!({"field":input.unit,"text":input.shown(),"valid":input.preview().is_some(),
      "from":self.shot_id(self.tape.shot_key(input.point.row)),
      "to":self.shot_id(self.tape.shot_key(input.point.row+1))})
  }

  pub(in crate::review) fn check_transition_entry(&mut self, w: &Window) {
    if self.transition_entry.as_ref().is_some_and(|e| {
      !e.focus.is_focused(w)
        || !self.offscreen && !w.is_window_active()
        || self.panel_layout(w.viewport_size().width).inspector == 0
        || self.studio.section != studio::Section::Transition
        || self.current_edit() != Some(e.point)
    }) {
      self.transition_entry = None;
    }
  }

  fn transition_entry_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
    let Some(e) = self.transition_entry.as_mut() else {
      return;
    };
    let point = e.point;
    let limit = e.unit.limit(point);
    let init = e.unit.value(point.transition.duration_ms);
    let step = |text: &str, up: bool, large: bool| {
      let n = text.parse::<u64>().unwrap_or(init);
      let d = if large { 10 } else { 1 };
      (if up {
        n.saturating_add(d)
      } else {
        n.saturating_sub(d)
      })
      .min(limit)
      .to_string()
    };
    match e.number.edit(event, e.shown(), step, cx) {
      number::Action::Edit => {}
      number::Action::Cancel => {
        self.transition_entry = None;
        self.focus_player(w, cx);
      }
      number::Action::Commit => {
        if let Some(next) = e.preview() {
          self.transition_entry = None;
          self.focus_player(w, cx);
          if self.current_edit() == Some(point) {
            self.commit_transition(point, next.transition, cx);
          }
        }
      }
    }
    cx.notify();
  }

  fn transition_number(
    &self,
    point: EditPoint,
    shown: EditPoint,
    unit: Unit,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let active = self.transition_entry.as_ref().filter(|e| e.unit == unit);
    let ms = shown.transition.duration_ms;
    let label = match unit {
      Unit::Frames if frame_start(frames(ms)) != ms => "Approximate duration in frames",
      Unit::Frames => "Duration in frames",
      Unit::Ms => "Duration in milliseconds",
    };
    let text = active.map_or_else(|| unit.value(ms).to_string(), Entry::shown);
    let enabled = self.can_edit_transition();
    let control = self
      .clip_number(
        unit.id(),
        label,
        format!("0 to {} · 0 restores a cut", unit.limit(point)),
        text,
        active.map(|e| e.preview().is_some()),
        enabled || self.tape.transition_drag.is_some(),
      )
      .w(px(if unit == Unit::Frames { 48. } else { 66. }));
    if !enabled {
      return control;
    }
    control
      .when_some(active, |b, e| {
        b.track_focus(&e.focus)
          .on_key_down(cx.listener(Self::transition_entry_key))
          .on_mouse_down_out(cx.listener(move |v, _, w, cx| {
            if v.transition_entry.as_ref().is_some_and(|e| e.unit == unit) {
              v.transition_entry = None;
              v.focus_player(w, cx);
              cx.notify();
            }
          }))
      })
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, _: &MouseDownEvent, w, cx| {
          cx.stop_propagation();
          if !v.can_edit_transition() || v.current_edit() != Some(point) {
            return;
          }
          if v.studio.looped_join().is_some() {
            v.focus_transition(point, cx);
          } else {
            v.pause_for_input(cx);
            v.clear_skim(cx);
          }
          let focus = cx.focus_handle();
          focus.focus(w, cx);
          v.transition_entry = Some(Entry {
            point,
            unit,
            focus,
            number: Default::default(),
          });
          cx.notify();
        }),
      )
  }

  fn transition_types(&self, point: EditPoint, shown: EditPoint, cx: &Context<Self>) -> Div {
    use TransitionKind::*;
    let choices = [
      (Cut, Icon::Cut, "transition-cut", "Hard cut"),
      (
        Dissolve,
        Icon::Transition,
        "transition-dissolve",
        "Cross dissolve",
      ),
      (
        Fade,
        Icon::FadeBlack,
        "transition-fade",
        "Fade through black",
      ),
      (Whip, Icon::Whip, "transition-whip", "Whip pan"),
      (Blur, Icon::Defocus, "transition-blur", "Blur dissolve"),
    ];
    div()
      .flex()
      .gap_1()
      .items_center()
      .h(px(26.))
      .children(choices.map(|(kind, icon, id, label)| {
        let selected = shown.transition.kind == kind;
        let duration_ms = if kind == Cut {
          0
        } else if point.transition.duration_ms == 0 {
          point.standard().duration_ms
        } else {
          point.transition.duration_ms
        };
        let tip = if kind == Cut {
          format!("{label}    Remove overlap")
        } else if duration_ms == 0 {
          "No room for an overlap".into()
        } else {
          format!(
            "{label}    {duration_ms} ms{}",
            if kind == Dissolve {
              " · Standard dissolve ⌘T"
            } else {
              ""
            }
          )
        };
        let button = icon_button(id, icon, selected, tip).h(px(23.)).flex_1();
        if !self.can_edit_transition() || (kind != Cut && duration_ms == 0) {
          return button
            .cursor_default()
            .opacity(if selected { 1. } else { 0.4 });
        }
        #[cfg(feature = "visual-tests")]
        let button = button.when(self.offscreen, |d| d.child(self.measure_monitor(id)));
        button.on_click(cx.listener(move |v, _, w, cx| {
          v.focus_player(w, cx);
          let next = if kind == Cut {
            Transition::default()
          } else {
            Transition {
              kind,
              duration_ms,
              ..point.transition
            }
          };
          v.commit_transition(point, next, cx);
        }))
      }))
      .child(div().w(px(1.)).h(px(17.)).bg(rgb(BORDER)))
      .child(self.curve_toggle(point, cx))
  }

  fn transition_slider(
    &self,
    point: EditPoint,
    shown: EditPoint,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let limit = point.max_duration_ms();
    let held = self.tape.transition_drag.is_some();
    let (track, bounds) = self.clip_slider(
      "transition-duration",
      format!("Transition duration  {} ms", shown.transition.duration_ms),
      shown.transition.duration_ms as f32 / limit.max(1) as f32,
      0.,
      held,
    );
    if !self.can_edit_transition() || limit == 0 {
      return track.when(!held, |d| d.opacity(0.5));
    }
    track
      .cursor_col_resize()
      .tooltip(hint(format!(
        "Duration    0–{limit} ms · Hold ⌥ for milliseconds"
      )))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
          let Some(b) = bounds.get() else { return };
          cx.stop_propagation();
          let scale = limit as f64 / f64::from(f32::from(b.size.width).max(1.));
          v.start_transition_drag(point, Handle::Slider, (b.left(), scale), e, w, cx);
        }),
      )
  }

  fn transition_pair(&self, point: EditPoint, cx: &Context<Self>) -> Div {
    let row = point.row;
    let arrow = |forward: bool| {
      let (id, icon, tip) = if forward {
        ("transition-next", Icon::Next, "Inspect next edit")
      } else {
        (
          "transition-previous",
          Icon::Previous,
          "Inspect previous edit",
        )
      };
      let button = icon_button(id, icon, false, tip).size(px(21.));
      let adjacent = if forward {
        Some(row + 1)
      } else {
        row.checked_sub(1)
      };
      let Some(other) = adjacent
        .and_then(|r| self.tape.timing().edit_point(r))
        .filter(|_| self.require_sequence_seek().is_ok())
      else {
        return button.cursor_default().opacity(0.35);
      };
      #[cfg(feature = "visual-tests")]
      let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
      button.on_click(cx.listener(move |v, _, w, cx| {
        if v.tape.timing().edit_point(other.row) == Some(other) && v.require_sequence_seek().is_ok()
        {
          v.focus_player(w, cx);
          v.focus_transition(other, cx);
        }
      }))
    };
    let name = |r| {
      div()
        .flex_1()
        .min_w(px(0.))
        .truncate()
        .text_ellipsis_middle()
        .child(self.shot_id(self.tape.shot_key(r)).to_owned())
    };
    div()
      .flex()
      .gap_1()
      .h(px(22.))
      .items_center()
      .child(arrow(false))
      .child(name(row).text_right())
      .child(div().text_color(rgb(TRANSITION)).child("→"))
      .child(name(row + 1))
      .child(arrow(true))
  }

  pub(super) fn transition_positions(
    &self,
    point: EditPoint,
    preview: bool,
    cx: &Context<Self>,
  ) -> Div {
    let cut = point.transition.kind == TransitionKind::Cut;
    let locations = [
      (
        "transition-go-start",
        if cut { "Cut" } else { "Start" },
        point.start(),
      ),
      ("transition-go-middle", "Middle", point.center()),
      ("transition-go-end", "End", point.end_ms),
    ];
    div().flex().gap_1().pt(px(2.)).children(
      locations
        .into_iter()
        .take(if cut { 1 } else { 3 })
        .zip([
          TransitionPosition::Start,
          TransitionPosition::Middle,
          TransitionPosition::End,
        ])
        .map(|((id, label, ms), position)| {
          let at = if preview {
            self.transition_preview_time(point)
          } else {
            self.tape_position()
          };
          let selected = at == ms;
          let tip = format!("Go to {}    {}", label.to_lowercase(), format_time(ms));
          let item = div()
            .id(id)
            .relative()
            .role(gpui::Role::Button)
            .aria_label(tip.clone())
            .tooltip(hint(tip))
            .h(px(32.))
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .rounded(px(3.))
            .bg(rgb(if selected { 0x45351f } else { BASE }))
            .text_color(rgb(if selected { TRANSITION } else { MUTED }))
            .text_size(px(10.))
            .child(label)
            .child(
              timecode(format_time(ms))
                .text_size(px(10.))
                .text_color(rgb(if selected { TRANSITION } else { TEXT })),
            );
          if let Some(trim) = &self.transition_trim {
            if !trim.valid {
              return item.opacity(0.45);
            }
            #[cfg(feature = "visual-tests")]
            let item = item.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
            return item
              .cursor_pointer()
              .hover(|s| s.bg(rgb(RAISED)))
              .on_click(cx.listener(move |v, _, _, cx| {
                if let Some(trim) = &mut v.transition_trim {
                  trim.at = position;
                  cx.notify();
                }
              }));
          }
          if preview || self.require_sequence_seek().is_err() {
            return item;
          }
          #[cfg(feature = "visual-tests")]
          let item = item.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
          item
            .cursor_pointer()
            .hover(|s| s.bg(rgb(RAISED)))
            .on_click(cx.listener(move |v, _, w, cx| {
              if v.tape.timing().edit_point(point.row) == Some(point)
                && v
                  .jump_to_key(point.row, studio::Section::Transition, ms, false, cx)
                  .is_ok()
              {
                v.focus_player(w, cx);
              }
            }))
        }),
    )
  }

  pub(in crate::review) fn transition_editor(&self, available: Pixels, cx: &Context<Self>) -> Div {
    let panel = div().px_2().py(px(2.)).text_size(px(11.)).bg(rgb(0x16191d));
    if let Some(trim) = &self.transition_trim {
      return panel.child(self.trim_panel(trim, cx));
    }
    let preview = self.proposed_transition();
    let Some(point) = preview
      .and_then(|p| self.tape.timing().edit_point(p.row))
      .or_else(|| self.current_edit())
    else {
      return panel.child(
        div()
          .text_color(rgb(MUTED))
          .child("Add a second shot to create a transition."),
      );
    };
    let shown = preview.unwrap_or(point);
    let ms = shown.transition.duration_ms;
    let delta = i128::from(point.transition.ripple_ms()) - i128::from(shown.transition.ripple_ms());
    let unavailable = point.max_duration_ms() == 0;
    let summary = if !shown.transition.alignment.is_overlap() && delta == 0 {
      format!("Cut {}", format_time(shown.anchor()))
    } else if unavailable {
      "No room for overlap".into()
    } else if delta == 0 {
      format!("Max {} ms", point.max_duration_ms())
    } else {
      format!("Timeline {delta:+} ms")
    };
    let play = icon_button(
      "transition-loop",
      Icon::Loop,
      self.studio.looped_join() == Some(point.row),
      if self.studio.looped_join().is_some() {
        "Stop looping and return to the middle"
      } else {
        "Loop this edit in Program"
      },
    )
    .size(px(21.));
    let play = if self.require_sequence_seek().is_ok() {
      #[cfg(feature = "visual-tests")]
      let play = play.when(self.offscreen, |d| {
        d.child(self.measure_monitor("transition-loop"))
      });
      play.on_click(cx.listener(move |v, _, w, cx| {
        v.focus_player(w, cx);
        v.loop_transition(point, cx);
      }))
    } else {
      play.cursor_default().opacity(0.35)
    };
    let panel = panel.child(self.transition_pair(point, cx));
    if self.show_transition_curve(point) {
      return panel
        .child(self.transition_curve_panel(point, shown, available, play, cx))
        .child(self.transition_positions(shown, preview.is_some(), cx));
    }
    let approximate = frame_start(frames(ms)) != ms;
    let total = self
      .tape_duration()
      .saturating_add(point.transition.ripple_ms())
      .saturating_sub(shown.transition.ripple_ms());
    panel
      .child(self.transition_types(point, shown, cx))
      .child(self.alignment_controls(point, shown, cx))
      .child(self.transition_handles(point, cx))
      .child(
        div()
          .flex()
          .items_center()
          .h(px(25.))
          .gap_1()
          .child(div().flex_1().text_color(rgb(MUTED)).child("Duration"))
          .child(self.transition_number(point, shown, Unit::Frames, cx))
          .child(
            div()
              .text_color(rgb(MUTED))
              .child(if approximate { "≈fr" } else { "fr" }),
          )
          .child(self.transition_number(point, shown, Unit::Ms, cx))
          .child(div().text_color(rgb(MUTED)).child("ms")),
      )
      .child(self.transition_slider(point, shown, cx))
      .child(
        div()
          .flex()
          .items_center()
          .h(px(23.))
          .gap_1()
          .child(
            div()
              .flex_1()
              .text_color(rgb(if delta != 0 { TRANSITION } else { MUTED }))
              .child(summary),
          )
          .child(div().text_color(rgb(MUTED)).child("Total"))
          .child(timecode(format_time(total)))
          .child(play),
      )
      .child(self.transition_positions(shown, preview.is_some(), cx))
  }
}
