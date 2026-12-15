use super::*;
use gpui::{ClickEvent, MouseMoveEvent, MouseUpEvent};
use std::{cell::Cell, rc::Rc};
use studio::Section;

#[derive(Clone, Copy)]
enum Action {
  Mute,
  Reset(Option<Field>),
}

impl Action {
  fn apply(self, mut audio: ClipAudio) -> ClipAudio {
    match self {
      Self::Mute => audio.muted = !audio.muted,
      Self::Reset(Some(field)) => field.set(&mut audio, 0.),
      Self::Reset(None) => return ClipAudio::default(),
    }
    audio
  }

  fn button(self, muted: bool) -> (&'static str, Icon, &'static str) {
    match self {
      Self::Mute if muted => ("audio-mute", Icon::Muted, "Unmute this clip"),
      Self::Mute => ("audio-mute", Icon::Volume, "Mute this clip"),
      Self::Reset(None) => ("audio-reset", Icon::Reset, "Reset all clip audio settings"),
      Self::Reset(Some(Field::GainDb)) => ("reset-audio-gain", Icon::Reset, "Reset volume to 0 dB"),
      Self::Reset(Some(Field::Balance)) => {
        ("reset-audio-balance", Icon::Reset, "Center stereo balance")
      }
    }
  }
}

impl Field {
  fn title(self) -> &'static str {
    match self {
      Self::GainDb => "Volume",
      Self::Balance => "Balance",
    }
  }
}

impl Review {
  pub(in crate::review) fn audio_tab(&self, cx: &Context<Self>) -> Stateful<Div> {
    let active = self.studio.section == Section::Audio;
    let tip = if active {
      "Return to video settings"
    } else {
      "Inspect clip audio"
    };
    let button = icon_button("inspect-audio", Icon::Waveform, active, tip)
      .relative()
      .w(px(25.))
      .h(px(24.));
    if self.tape.dragging() {
      return button.opacity(0.45).cursor_default();
    }
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |d| {
      d.child(self.measure_monitor("inspect-audio"))
    });
    button.on_click(cx.listener(move |v, _: &ClickEvent, w, cx| {
      v.studio.section = if active {
        Section::Overview
      } else {
        Section::Audio
      };
      v.focus_player(w, cx);
      cx.notify();
    }))
  }

  fn audio_status(&self, key: usize, audio: ClipAudio) -> Option<&'static str> {
    let mixer = self.tape.recipe.mixer;
    if self.clip_without_audio(key) {
      Some("No source audio")
    } else if self.comparing_versions() || self.comparison.active() {
      Some("Read only during comparison")
    } else if audio.muted {
      Some("Clip muted")
    } else if self.monitor_point().is_some_and(|(_, p)| p.frozen) {
      Some("Freeze frame · silent")
    } else if mixer.main.muted {
      Some("Main output muted")
    } else if mixer.a1.muted {
      Some("A1 track muted")
    } else if self.music.monitor_levels(self.tape.enabled, false).0 {
      Some("Music solo · A1 silent")
    } else {
      None
    }
  }

  pub(in crate::review) fn inspected_audio(&self) -> Value {
    let Some(key) = self.current_audio_key() else {
      return Value::Null;
    };
    let a = self.displayed_audio(key);
    json!({
      "shot_id":self.shot_id(key),"gain_db":a.gain_db,"muted":a.muted,
      "balance":a.balance,"stereo_gain":a.stereo(),"status":self.audio_status(key, a),
      "preview":self.preview_audio().is_some_and(|(k, _)| k == key),
      "read_only":!self.can_adjust_audio(key) && !self.tape.gain_drag.is_some_and(|d| d.key == key)
    })
  }

  pub(super) fn can_adjust_audio(&self, key: usize) -> bool {
    self.can_edit_clip_gain() && !self.clip_without_audio(key)
  }

  pub(in crate::review) fn clip_audio_inspector(&self, compact: bool, cx: &Context<Self>) -> Div {
    let panel = div().flex().flex_col().flex_none().text_size(px(12.));
    let Some(key) = self.current_audio_key() else {
      return panel.child(
        div()
          .p_3()
          .text_color(rgb(MUTED))
          .child("Still image · no source audio"),
      );
    };
    let a = self.displayed_audio(key);
    let mixer = self.tape.recipe.mixer;
    let (message, color) = if let Some(input) = &self.audio_entry {
      if input.preview().is_some() {
        ("Enter to apply · Esc to cancel".into(), ACCENT)
      } else {
        (input.field.range().to_owned(), PLAYHEAD)
      }
    } else if let Some(status) = self.audio_status(key, a) {
      (status.to_owned(), GOLD)
    } else {
      (
        format!(
          "A1   {}    →    Main   {}",
          db(mixer.a1.gain_db),
          db(mixer.main.gain_db)
        ),
        MUTED,
      )
    };
    let status = || {
      div()
        .text_size(px(11.))
        .text_color(rgb(color))
        .child(message.clone())
    };
    panel
      .child(
        div()
          .flex()
          .items_center()
          .h(px(33.))
          .px_2()
          .gap_1()
          .bg(rgb(RAISED))
          .child(
            div()
              .text_size(px(11.))
              .text_color(rgb(ACCENT))
              .bg(rgb(BASE))
              .rounded(px(2.))
              .px_1()
              .child("A1"),
          )
          .child(if compact {
            status().flex_1().truncate()
          } else {
            div()
              .flex_1()
              .font_weight(gpui::FontWeight::SEMIBOLD)
              .child("Clip audio")
          })
          .child(self.audio_button(key, Action::Mute, cx))
          .child(self.audio_button(key, Action::Reset(None), cx)),
      )
      .children([Field::GainDb, Field::Balance].map(|field| self.audio_field(key, field, a, cx)))
      .when(!compact, |d| d.child(status().px_3().py_2()))
  }

  fn audio_button(&self, key: usize, action: Action, cx: &Context<Self>) -> Stateful<Div> {
    // Base one-click actions on the committed values, even if clicking
    // outside a number field also dismisses a pending entry.
    let a = self.tape.recipe.audio(self.shot_id(key));
    let (id, icon, label) = action.button(a.muted);
    let button = icon_button(id, icon, a.muted && matches!(action, Action::Mute), label)
      .relative()
      .size(px(22.));
    if !self.can_adjust_audio(key) || action.apply(a) == a {
      return button.opacity(0.35).cursor_default();
    }
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
    button.on_click(cx.listener(move |v, _: &ClickEvent, w, cx| {
      v.focus_player(w, cx);
      if v.current_audio_key() == Some(key) && v.tape.recipe.audio(v.shot_id(key)) == a {
        v.commit_audio(key, action.apply(a), cx);
      }
    }))
  }

  fn audio_field(&self, key: usize, field: Field, a: ClipAudio, cx: &Context<Self>) -> Div {
    let (left, center, right) = match field {
      Field::GainDb => ("−60", "0", "+12"),
      Field::Balance => ("L 100", "C", "100 R"),
    };
    let neutral = field.position(ClipAudio::default());
    div()
      .flex()
      .flex_col()
      .px_2()
      .py_1()
      .border_b_1()
      .border_color(rgb(BASE))
      .child(
        div()
          .flex()
          .items_center()
          .h(px(26.))
          .gap_1()
          .child(div().pl_1().flex_1().child(field.title()))
          .when(field == Field::GainDb, |d| {
            d.child(div().text_size(px(11.)).text_color(rgb(MUTED)).child("dB"))
          })
          .child(self.audio_number(key, field, a, cx))
          .child(self.audio_button(key, Action::Reset(Some(field)), cx)),
      )
      .child(
        div()
          .px_1()
          .child(self.audio_slider(key, field, a, cx))
          .child(
            div()
              .relative()
              .flex()
              .justify_between()
              .h(px(16.))
              .text_color(rgb(MUTED))
              .text_size(px(10.))
              .child(left)
              .child(
                div()
                  .absolute()
                  .left(relative(neutral))
                  .ml(px(-3.))
                  .child(center),
              )
              .child(right),
          ),
      )
  }

  fn audio_number(
    &self,
    key: usize,
    field: Field,
    a: ClipAudio,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let input = self
      .audio_entry
      .as_ref()
      .filter(|e| e.key == key && e.field == field);
    let text = input.map_or_else(|| field.label(a), Entry::shown);
    let color = if input.is_some_and(|e| e.preview().is_none()) {
      PLAYHEAD
    } else {
      ACCENT
    };
    let tip = format!(
      "{}    {}\n↑ ↓ to adjust · Shift for larger steps",
      field.title(),
      field.range()
    );
    let number = div()
      .id(field.entry())
      .relative()
      .role(gpui::Role::TextInput)
      .aria_label(format!("{}  {text}", field.title()))
      .aria_description(tip.clone())
      .rounded(px(3.))
      .w(px(68.))
      .h(px(22.))
      .border_1()
      .px_1()
      .bg(rgb(if input.is_some() { SELECTED } else { BASE }))
      .border_color(rgb(if input.is_some() { color } else { BASE }))
      .text_color(rgb(color))
      .flex()
      .items_center()
      .justify_end()
      .child(
        timecode(text)
          .text_size(px(12.))
          .truncate()
          .text_ellipsis_start(),
      );
    if !self.can_adjust_audio(key) && self.tape.gain_drag.is_none() {
      return number.opacity(0.55);
    }
    #[cfg(feature = "visual-tests")]
    let number = number.when(self.offscreen, |b| {
      b.child(self.measure_monitor(field.entry()))
    });
    number
      .cursor_text()
      .hover(|s| s.border_color(rgb(color)))
      .tooltip(hint(tip))
      .when_some(input, |b, entry| {
        b.track_focus(&entry.focus)
          .on_key_down(cx.listener(Self::audio_entry_key))
          .on_mouse_down_out(cx.listener(move |v, _, w, cx| {
            if v.audio_entry.as_ref().is_some_and(|e| e.field == field) {
              v.audio_entry = None;
              v.focus_player(w, cx);
              cx.notify();
            }
          }))
      })
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, _, w, cx| {
          v.start_audio_entry(key, field, w, cx);
          cx.stop_propagation();
        }),
      )
  }

  fn audio_slider(
    &self,
    key: usize,
    field: Field,
    a: ClipAudio,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let down = bounds.clone();
    let at = field.position(a);
    let neutral = field.position(ClipAudio::default());
    let dragging = self.tape.gain_drag.is_some_and(|d| d.field == Some(field));
    let thumb = div()
      .absolute()
      .left(relative(at))
      .top(px(5.))
      .ml(px(-5.))
      .size(px(10.))
      .rounded_full()
      .bg(rgb(if dragging { GOLD } else { TEXT }));
    #[cfg(feature = "visual-tests")]
    let thumb = thumb.when(self.offscreen, |d| {
      d.child(self.measure_monitor(field.slider()))
    });
    let rail = div()
      .id(field.slider())
      .relative()
      .h(px(20.))
      .role(gpui::Role::Slider)
      .aria_label(format!("{}  {}", field.title(), field.label(a)))
      .child(
        canvas(move |b, _, _| bounds.set(Some(b)), |_, (), _, _| {})
          .absolute()
          .size_full(),
      )
      .child(
        div()
          .absolute()
          .w_full()
          .top(px(9.))
          .h(px(3.))
          .bg(rgb(BORDER))
          .child(
            div()
              .absolute()
              .left(relative(at.min(neutral)))
              .w(relative((at - neutral).abs()))
              .h_full()
              .bg(rgb(ACCENT)),
          ),
      )
      .child(
        div()
          .absolute()
          .left(relative(neutral))
          .top(px(5.))
          .h(px(11.))
          .w(px(1.))
          .bg(rgb(MUTED)),
      )
      .child(thumb);
    if !self.can_adjust_audio(key) {
      return rail.when(self.tape.gain_drag.is_none(), |d| d.opacity(0.55));
    }
    rail
      .cursor_col_resize()
      .tooltip(hint(format!(
        "{}    {}\nHold ⌥ to bypass snapping",
        field.title(),
        field.range()
      )))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
          let Some(b) = down.get() else {
            return;
          };
          if v.current_audio_key() != Some(key) || !v.can_adjust_audio(key) {
            return;
          }
          v.pause_for_input(cx);
          v.clear_skim(cx);
          v.focus_player(w, cx);
          let original = v.tape.recipe.audio(v.shot_id(key));
          let mut drag = Drag {
            key,
            field: Some(field),
            origin: b.left(),
            span: f32::from(b.size.width).max(1.),
            original,
            preview: original,
          };
          drag.update(e.position.x, e.modifiers.alt);
          v.tape.gain_drag = Some(drag);
          cx.stop_propagation();
          cx.notify();
        }),
      )
  }

  pub(in crate::review) fn inspector_audio_drag(&self) -> bool {
    self.tape.gain_drag.is_some_and(Drag::inspector)
  }

  pub(in crate::review) fn audio_drag_layer(&self, cx: &Context<Self>) -> Stateful<Div> {
    div()
      .id("audio-drag")
      .absolute()
      .inset_0()
      .occlude()
      .cursor_col_resize()
      .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
        if e.pressed_button == Some(MouseButton::Left) {
          v.adjust_clip_gain(e.position.x, e.modifiers.alt, false, cx);
        } else {
          v.cancel_clip_gain(cx);
        }
        cx.stop_propagation();
      }))
  }

  pub(in crate::review) fn finish_audio_drag(
    &mut self,
    e: &MouseUpEvent,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if e.button == MouseButton::Left && self.inspector_audio_drag() {
      self.adjust_clip_gain(e.position.x, e.modifiers.alt, true, cx);
      cx.stop_propagation();
    }
  }
}
