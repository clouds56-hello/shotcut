use super::*;
use gpui::ClickEvent;

const LEVEL: u32 = 0xb9f9d7;
const SILENT: u32 = 0xff938b;

pub(in crate::review::tape) fn db(value: f64) -> String {
  if value == 0. {
    "0.0 dB".into()
  } else {
    let sign = if value > 0. { "+" } else { "" };
    format!("{sign}{} dB", Field::GainDb.format(value))
  }
}

impl Review {
  pub(in crate::review::tape) fn clip_gain_button(
    &self,
    height: f32,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let open = self.studio.clip_gain;
    let tip = if open {
      "Collapse A1 clip gain"
    } else {
      "Edit A1 clip gain and mute individual clips"
    };
    let button = icon_button("clip-gain", Icon::ClipGain, open, tip)
      .w(px(20.))
      .h(px(height.min(21.)))
      .relative();
    if self.tape.dragging() {
      return button.opacity(0.4).cursor_default();
    }
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| {
      b.child(self.measure_monitor("clip-gain"))
    });
    button.on_click(cx.listener(|v, _: &ClickEvent, w, cx| {
      v.studio.clip_gain = !v.studio.clip_gain;
      v.focus_player(w, cx);
      cx.notify();
    }))
  }

  pub(in crate::review::tape) fn clip_gain_tools(
    &self,
    height: f32,
    cx: &Context<Self>,
  ) -> Option<Div> {
    if !self.studio.clip_gain || height < 43. {
      return None;
    }
    let key = self
      .tape
      .gain_drag
      .map(|d| d.key)
      .or_else(|| self.current_audio_key());
    let key = key.filter(|&key| self.clip_has_waveform(key));
    let settings = key.map(|k| self.displayed_audio(k));
    let muted = settings.is_some_and(|a| a.muted);
    let ready = self.can_edit_clip_gain();
    let action = |reset: bool| {
      let (id, icon, tip) = if reset {
        (
          "clip-gain-reset",
          Icon::Reset,
          "Reset gain and unmute this A1 clip",
        )
      } else if muted {
        ("clip-mute", Icon::Muted, "Unmute this A1 clip")
      } else {
        ("clip-mute", Icon::Volume, "Mute this A1 clip")
      };
      let button = icon_button(id, icon, !reset && muted, tip)
        .relative()
        .w(px(20.))
        .h(px(19.));
      let Some((key, settings)) = key
        .zip(settings)
        .filter(|(_, a)| ready && (!reset || a.gain_db != 0. || a.muted))
      else {
        return button.opacity(0.35).cursor_default();
      };
      #[cfg(feature = "visual-tests")]
      let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
      button.on_click(cx.listener(move |v, _: &ClickEvent, w, cx| {
        v.select_timeline(cx);
        v.focus_player(w, cx);
        v.commit_audio(
          key,
          if reset {
            ClipAudio {
              balance: settings.balance,
              ..ClipAudio::default()
            }
          } else {
            ClipAudio {
              muted: !muted,
              ..settings
            }
          },
          cx,
        );
      }))
    };
    let color = if muted {
      SILENT
    } else if self.tape.gain_drag.is_some() {
      GOLD
    } else {
      LEVEL
    };
    Some(
      div()
        .bg(rgb(RAISED))
        .flex()
        .h(px(height - 22.))
        .items_center()
        .justify_between()
        .child(action(false))
        .child(
          timecode(settings.map_or_else(
            || "—".into(),
            |a| {
              if a.muted && self.tape.gain_drag.is_none() {
                "−∞ dB".into()
              } else {
                db(a.gain_db)
              }
            },
          ))
          .text_size(px(10.))
          .text_color(rgb(color)),
        )
        .child(action(true)),
    )
  }

  pub(in crate::review::tape) fn clip_gain_layer(
    &self,
    key: usize,
    width: f32,
    height: f32,
    cx: &Context<Self>,
  ) -> Option<Div> {
    if self.preview.is_none() || !self.clip_has_waveform(key) {
      return None;
    }
    let settings = self.displayed_audio(key);
    let open = self.studio.clip_gain;
    if !open && !settings.muted && settings.gain_db == 0. {
      return None;
    }
    let held = self.tape.gain_drag.is_some_and(|d| d.key == key);
    let color = if held {
      GOLD
    } else if settings.muted {
      SILENT
    } else {
      LEVEL
    };
    let mut overlay = div().absolute().inset_0();
    let tall = height >= 42.;
    let show_value = width >= if open { 83. } else { 66. };
    if show_value && (tall || !open) {
      let label = if settings.muted && !held {
        "Muted".into()
      } else {
        db(settings.gain_db)
      };
      let badge = div()
        .absolute()
        .left(px(3.))
        .top(px(1.))
        .flex()
        .gap(px(3.))
        .h(px(16.))
        .items_center()
        .px(px(3.))
        .rounded(px(2.))
        .bg(rgb(0x101d1a))
        .text_color(rgb(color))
        .when(open, |b| {
          b.child(
            if settings.muted {
              Icon::Muted
            } else {
              Icon::Volume
            }
            .glyph(color)
            .size(px(13.)),
          )
        })
        .child(timecode(label).text_size(px(10.5)));
      overlay = if open && self.can_edit_clip_gain() {
        let action = if settings.muted { "Unmute" } else { "Mute" };
        let tip = format!(
          "{action} A1 on {}    {}",
          self.shot_id(key),
          db(settings.gain_db)
        );
        let badge = badge
          .id(("a1-badge", key))
          .role(gpui::Role::Button)
          .aria_label(tip.clone())
          .tooltip(hint(tip))
          .cursor_pointer()
          .hover(|b| b.bg(rgb(SELECTED)))
          .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
          .on_click(cx.listener(move |v, _: &ClickEvent, w, cx| {
            v.select_timeline(cx);
            v.focus_player(w, cx);
            v.commit_audio(
              key,
              ClipAudio {
                muted: !settings.muted,
                ..settings
              },
              cx,
            );
          }));
        #[cfg(feature = "visual-tests")]
        let badge = badge.when(self.offscreen, |b| b.child(self.measure_gain_badge(key)));
        overlay.child(badge)
      } else {
        overlay.child(badge)
      };
    } else if settings.muted && width >= 18. {
      overlay = overlay.child(
        div()
          .absolute()
          .top_0()
          .left_0()
          .child(Icon::Muted.glyph(color).size(px(13.))),
      );
    }
    if !open {
      return Some(overlay);
    }
    let top = if tall { 21. } else { 4. };
    let span = (height - top - 4.).max(1.);
    let at = |db| (top + (1. - position(db)) * span).round();
    if settings.gain_db != 0. {
      overlay = overlay.child(
        div()
          .absolute()
          .left_0()
          .right_0()
          .top(px(at(0.)))
          .h(px(1.))
          .bg(gpui::rgba(0xc7ffdf48)),
      );
    }
    let line = div()
      .id(("a1-gain", key))
      .absolute()
      .top(px(at(settings.gain_db) - 4.))
      .h(px(8.))
      .left_0()
      .right_0()
      .role(gpui::Role::Slider)
      .aria_label(format!(
        "A1 gain for {}    {}",
        self.shot_id(key),
        db(settings.gain_db)
      ))
      .flex()
      .items_center()
      .child(
        div()
          .w_full()
          .h(px(4.))
          .bg(rgb(0x0c211e))
          .flex()
          .items_center()
          .child(div().h(px(2.)).w_full().bg(rgb(color))),
      );
    let line = if self.can_edit_clip_gain() {
      #[cfg(feature = "visual-tests")]
      let line = line.when(self.offscreen, |line| {
        line.child(self.measure_gain_line(key))
      });
      line
        .cursor_row_resize()
        .tooltip(hint(
          "Drag to change A1 gain · Double-click to reset · Hold ⌥ to bypass snapping",
        ))
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(move |v, e: &MouseDownEvent, w, cx| {
            cx.stop_propagation();
            v.begin_clip_gain(key, span, e, w, cx);
          }),
        )
    } else {
      line
    };
    Some(overlay.child(line))
  }
}
