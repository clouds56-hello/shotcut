use super::*;
use gpui::{ClickEvent, MouseMoveEvent, MouseUpEvent};
use std::{cell::Cell, rc::Rc};
use studio::Section;

// The timeline, Mixer and open panels can change the space available to
// the Inspector independently of the size of the window.
#[derive(Clone, Copy, PartialEq)]
enum Density {
  Full,
  Compact,
  Inline,
}

impl Density {
  fn for_height(height: Pixels) -> Self {
    if height < px(235.) {
      Self::Inline
    } else if height < px(335.) {
      Self::Compact
    } else {
      Self::Full
    }
  }
}

#[derive(Clone, Copy)]
enum Action {
  Mute,
  Reset(Option<Field>),
}

impl Action {
  fn apply(self, mut audio: ClipAudio, span: FadeEnvelope) -> ClipAudio {
    match self {
      Self::Mute => audio.muted = !audio.muted,
      Self::Reset(Some(field)) => {
        if let Some(edge) = field.edge() {
          return audio.with_fade(span, edge, 0);
        }
        field.set(
          &mut audio,
          if field.curve_edge().is_some() {
            50.
          } else {
            0.
          },
        );
      }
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
      Self::Reset(Some(Field::FadeInMs)) => ("reset-audio-fade-in", Icon::Reset, "Clear fade in"),
      Self::Reset(Some(Field::FadeOutMs)) => {
        ("reset-audio-fade-out", Icon::Reset, "Clear fade out")
      }
      Self::Reset(Some(Field::FadeInMidpointPct)) => (
        "reset-audio-curve-in",
        Icon::Reset,
        "Restore linear fade in",
      ),
      Self::Reset(Some(Field::FadeOutMidpointPct)) => (
        "reset-audio-curve-out",
        Icon::Reset,
        "Restore linear fade out",
      ),
      Self::Reset(Some(Field::Balance)) => {
        ("reset-audio-balance", Icon::Reset, "Center stereo balance")
      }
    }
  }
}

impl Field {
  pub(super) fn title(self) -> &'static str {
    match self {
      Self::GainDb => "Volume",
      Self::Balance => "Balance",
      Self::FadeInMs => "Fade in",
      Self::FadeOutMs => "Fade out",
      Self::FadeInMidpointPct => "Fade in midpoint",
      Self::FadeOutMidpointPct => "Fade out midpoint",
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
      "fade_in_midpoint_pct":a.fade_in_midpoint_pct,"fade_out_midpoint_pct":a.fade_out_midpoint_pct,
      "fade_in_ms":a.fade_in_ms,"fade_out_ms":a.fade_out_ms,"effective_fades":self.fade_span(key,a),
      "preview":self.preview_audio().is_some_and(|(k, _)| k == key),
      "read_only":!self.can_adjust_audio(key) && !self.tape.gain_drag.is_some_and(|d| d.key == key)
    })
  }

  pub(super) fn can_adjust_audio(&self, key: usize) -> bool {
    self.can_edit_clip_gain() && !self.clip_without_audio(key)
  }

  pub(in crate::review) fn clip_audio_inspector(
    &self,
    scroll: gpui::ScrollHandle,
    cx: &Context<Self>,
  ) -> Div {
    let panel = div().flex().flex_col().flex_none().text_size(px(12.));
    let Some(key) = self.current_audio_key() else {
      return panel.child(
        div()
          .p_3()
          .text_color(rgb(MUTED))
          .child("Still image · no source audio"),
      );
    };
    let density = Density::for_height(scroll.bounds().size.height);
    let compact = density != Density::Full;
    // A resize or a taller track first changes the viewport during layout.
    // Request another draw only when that crosses a density boundary.
    let panel = panel.relative().child(
      canvas(
        |_, _, _| (),
        move |_, (), window, _| {
          if Density::for_height(scroll.bounds().size.height) != density {
            window.on_next_frame(|window, _| window.refresh());
          }
        },
      )
      .absolute()
      .inset_0(),
    );
    let requested = self.displayed_audio(key);
    let a = self.fitted_audio(key, requested);
    let mixer = self.tape.recipe.mixer;
    let (message, color) = if let Some(input) = &self.audio_entry {
      if input.preview().is_some() {
        ("Enter to apply · Esc to cancel".into(), ACCENT)
      } else {
        (input.range(), PLAYHEAD)
      }
    } else if let Some(status) = self.audio_status(key, a) {
      (status.to_owned(), GOLD)
    } else if requested != a {
      ("Fades fit the shorter clip".into(), GOLD)
    } else {
      (
        format!(
          "{}{}    →    Main   {}",
          if compact { "" } else { "A1   " },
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
      .children(
        [
          Field::GainDb,
          Field::Balance,
          Field::FadeInMs,
          Field::FadeOutMs,
        ]
        .map(|field| self.audio_field(key, field, a, density, cx)),
      )
      .when(!compact, |d| d.child(status().px_3().py_2()))
  }

  fn audio_button(&self, key: usize, action: Action, cx: &Context<Self>) -> Stateful<Div> {
    // Base one-click actions on the committed values, even if clicking
    // outside a number field also dismisses a pending entry.
    let a = self.tape.recipe.audio(self.shot_id(key));
    let span = self.fade_span(key, a);
    let (id, icon, label) = action.button(a.muted);
    let button = icon_button(id, icon, a.muted && matches!(action, Action::Mute), label)
      .relative()
      .size(px(22.));
    if !self.can_adjust_audio(key) || action.apply(a, span) == a {
      return button.opacity(0.35).cursor_default();
    }
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
    button.on_click(cx.listener(move |v, _: &ClickEvent, w, cx| {
      v.focus_player(w, cx);
      if v.current_audio_key() == Some(key) && v.tape.recipe.audio(v.shot_id(key)) == a {
        v.commit_audio(key, action.apply(a, span), cx);
      }
    }))
  }

  fn fade_to_playhead(&self, key: usize, edge: FadeEdge, cx: &Context<Self>) -> Stateful<Div> {
    let (id, icon, label) = match edge {
      FadeEdge::In => (
        "audio-fade-in-here",
        Icon::PlayheadRight,
        "Fade in to the playhead",
      ),
      FadeEdge::Out => (
        "audio-fade-out-here",
        Icon::PlayheadLeft,
        "Fade out from the playhead",
      ),
    };
    let audio = self.tape.recipe.audio(self.shot_id(key));
    let span = self.fade_span(key, audio);
    let ms = span.duration_at(edge, self.tape_position());
    let tip = ms.map_or_else(
      || format!("{label}    Move the playhead outside the opposite fade"),
      |n| format!("{label}    {n} ms"),
    );
    let button = icon_button(id, icon, false, tip).relative().size(px(22.));
    if !self.can_adjust_audio(key) || ms.is_none_or(|n| n == span.duration(edge)) {
      return button.opacity(0.35).cursor_default();
    }
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
    button.on_click(cx.listener(move |v, _: &ClickEvent, w, cx| {
      if !v.can_adjust_audio(key) || v.current_audio_key() != Some(key) {
        return;
      }
      v.pause_for_input(cx);
      v.clear_skim(cx);
      v.focus_player(w, cx);
      let request =
        json!({"op":"shot","action":"fade_to_playhead","shot_id":v.shot_id(key),"edge":edge});
      v.apply_audio_request(request, cx);
    }))
  }

  fn audio_field(
    &self,
    key: usize,
    field: Field,
    a: ClipAudio,
    density: Density,
    cx: &Context<Self>,
  ) -> Div {
    let edge = field.edge();
    let compact = density != Density::Full;
    let inline = density == Density::Inline;
    let row_height = if inline { 23. } else { 26. };
    let rail = match field {
      Field::GainDb => Some(Rail::Volume),
      Field::Balance => Some(Rail::Balance),
      _ => None,
    };
    let item = div()
      .flex()
      .flex_col()
      .px_2()
      .py(px(if compact { 0. } else { 4. }))
      .border_b_1()
      .border_color(rgb(BASE))
      .child(
        div()
          .flex()
          .items_center()
          .h(px(row_height))
          .gap_1()
          .child(
            div()
              .pl_1()
              .when_else(inline && rail.is_some(), |d| d.w(px(57.)), |d| d.flex_1())
              .child(field.title()),
          )
          .when_some(rail.filter(|_| inline), |d, rail| {
            d.child(
              div()
                .flex_1()
                .px_1()
                .child(self.audio_slider(key, rail, a, cx)),
            )
          })
          .when_some(edge, |d, e| d.child(self.fade_to_playhead(key, e, cx)))
          .when(field != Field::Balance, |d| {
            d.child(
              div()
                .text_size(px(11.))
                .text_color(rgb(MUTED))
                .child(if edge.is_some() { "ms" } else { "dB" }),
            )
          })
          .child(self.audio_number(key, field, a, cx))
          .child(self.audio_button(key, Action::Reset(Some(field)), cx)),
      );
    if let Some(edge) = edge {
      let shape = Field::midpoint(edge);
      let span = self.fade_span(key, a);
      if span.duration(edge) == 0 {
        return item;
      }
      return item.child(
        div()
          .flex()
          .items_center()
          .h(px(row_height))
          .gap_1()
          .child(
            div()
              .ml_1()
              .w(px(34.))
              .h(px(19.))
              .rounded(px(2.))
              .bg(rgb(BASE))
              .relative()
              .child(waveforms::fade_layer(
                span,
                match edge {
                  FadeEdge::In => span.start_ms..span.time(edge),
                  FadeEdge::Out => span.time(edge)..span.end_ms,
                },
                0.,
                true,
              )),
          )
          .child(
            div()
              .flex_1()
              .text_size(px(11.))
              .text_color(rgb(MUTED))
              .child("Midpoint"),
          )
          .child(div().text_size(px(11.)).text_color(rgb(MUTED)).child("%"))
          .child(self.audio_number(key, shape, a, cx))
          .child(self.audio_button(key, Action::Reset(Some(shape)), cx)),
      );
    }
    let Some(rail) = rail.filter(|_| !inline) else {
      return item;
    };
    let (left, center, right) = match rail {
      Rail::Volume => ("−60", "0", "+12"),
      Rail::Balance => ("L 100", "C", "100 R"),
    };
    let neutral = rail.position(ClipAudio::default());
    item.child(
      div()
        .px_1()
        .child(self.audio_slider(key, rail, a, cx))
        .when(!compact, |d| {
          d.child(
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
          )
        }),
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
      field.range(self.fade_span(key, a))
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
    rail: Rail,
    a: ClipAudio,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let down = bounds.clone();
    let field = rail.field();
    let at = rail.position(a);
    let neutral = rail.position(ClipAudio::default());
    let dragging = self
      .tape
      .gain_drag
      .is_some_and(|d| matches!(d.control, Control::Slider(f,_) if f == rail));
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
    let track = div()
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
      return track.when(self.tape.gain_drag.is_none(), |d| d.opacity(0.55));
    }
    track
      .cursor_col_resize()
      .tooltip(hint(format!(
        "{}    {}\nHold ⌥ to bypass snapping",
        field.title(),
        field.range(self.fade_span(key, a))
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
            control: Control::Slider(rail, f32::from(b.size.width).max(1.)),
            origin: b.left(),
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

  pub(in crate::review) fn horizontal_audio_drag(&self) -> bool {
    self.tape.gain_drag.is_some_and(Drag::horizontal)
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
    if e.button == MouseButton::Left && self.horizontal_audio_drag() {
      self.adjust_clip_gain(e.position.x, e.modifiers.alt, true, cx);
      cx.stop_propagation();
    }
  }
}
