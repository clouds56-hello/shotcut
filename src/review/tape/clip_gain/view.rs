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

// Reserve the parts of the badge row crossed by the two ramps. A partial
// viewport can show either end of a fade or just the middle of its slope.
fn badge_left(
  fades: FadeEnvelope,
  visible: &std::ops::Range<u64>,
  width: f32,
  height: f32,
  badge: f32,
) -> Option<f32> {
  let tall = height >= 42.;
  let margin = if tall { 3. } else { 13. };
  let mut left = margin;
  let top = if tall { 11. } else { 1. };
  let level = |y: f32| ((height - 1. - y) / (height - 5.).max(1.)).clamp(0., 1.) as f64;
  let x = |edge: FadeEdge, y| {
    let delta = fades.duration(edge) as f64 * fades.curve(edge).fraction(level(y));
    let ms = match edge {
      FadeEdge::In => fades.start_ms as f64 + delta,
      FadeEdge::Out => fades.end_ms as f64 - delta,
    };
    (f64::from(width) * (ms - visible.start as f64) / (visible.end - visible.start).max(1) as f64)
      as f32
  };
  for edge in [FadeEdge::In, FadeEdge::Out] {
    if fades.duration(edge) == 0 {
      continue;
    }
    let (a, b) = (x(edge, top), x(edge, top + 16.));
    let mid_y = height - 1. - (height - 5.) * f32::from(fades.curve(edge).percent()) / 100.;
    let (mut start, mut end) = (a.min(b) - 3., a.max(b) + 3.);
    if (top - 7. ..=top + 23.).contains(&mid_y) {
      let center = x(edge, mid_y);
      start = start.min(center - 7.);
      end = end.max(center + 7.);
    }
    if start < left + badge && end > left {
      left = end;
    }
  }
  (left + badge <= width - margin).then_some(left)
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
              gain_db: 0.,
              muted: false,
              ..settings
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
    visible: std::ops::Range<u64>,
    width: f32,
    height: f32,
    cx: &Context<Self>,
  ) -> Option<Div> {
    if self.preview.is_none() || !self.clip_has_waveform(key) {
      return None;
    }
    let settings = self.displayed_audio(key);
    let open = self.studio.clip_gain;
    let span = self.fade_span(key, settings);
    let held = self.tape.gain_drag.is_some_and(|d| d.key == key);
    let color = if held {
      GOLD
    } else if settings.muted {
      SILENT
    } else {
      LEVEL
    };
    let grips = self.clip_fade_handles(key, visible.clone(), width, height, cx);
    let mut overlay = div().absolute().inset_0().when(span.active(), |d| {
      d.child(waveforms::fade_layer(span, visible.clone(), 0., true))
    });
    let tall = height >= 42.;
    let label = if settings.muted && !held {
      "Muted".into()
    } else {
      db(settings.gain_db)
    };
    let place = |size| badge_left(span, &visible, width, height, size);
    let text_width = label.len() as f32 * 6.5 + if open { 22. } else { 6. };
    let full = place(text_width);
    let left = full.or_else(|| open.then(|| place(19.)).flatten());
    if (open || settings.muted || settings.gain_db != 0.)
      && (tall || !open)
      && let Some(left) = left
    {
      let badge = div()
        .absolute()
        .left(px(left))
        .top(px(if tall { 11. } else { 1. }))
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
        .when(full.is_some(), |d| {
          d.child(timecode(label).text_size(px(10.5)))
        });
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
    } else if settings.muted && width >= if tall { 18. } else { 37. } {
      overlay = overlay.child(
        div()
          .absolute()
          .top(px(if tall { 11. } else { 0. }))
          .left(px(if tall { 1. } else { 12. }))
          .child(Icon::Muted.glyph(color).size(px(13.))),
      );
    }
    if !open {
      return Some(overlay.children(grips));
    }
    let top = if tall { 28. } else { 12. };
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
    Some(overlay.child(line).children(grips))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn clip_fades_keep_badges_clear_of_slopes_in_narrow_and_zoomed_views() {
    let span = FadeEnvelope::new(2400, 4800, 700, 1400);
    assert!(badge_left(span, &(2400..4800), 212., 76., 61.).unwrap() > 110.);
    assert_eq!(badge_left(span, &(3100..3400), 125., 76., 61.), Some(3.));
    assert!(badge_left(span, &(2400..4800), 90., 76., 61.).is_none());
    assert!(badge_left(span, &(2400..4800), 90., 76., 19.).is_some());
    assert!(badge_left(span, &(2400..4800), 16., 76., 19.).is_none());
  }
}
