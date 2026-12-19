use super::*;
use std::{cell::Cell, rc::Rc};

const GREEN: u32 = 0x58d299;
const AMBER: u32 = 0xffc153;
const RED: u32 = 0xff6c64;
const TICKS: [i32; 6] = [0, -6, -12, -24, -36, -60];

impl Channel {
  fn name(self) -> &'static str {
    match self {
      Self::A1 => "A1 Source",
      Self::A2 => "A2 Music",
      Self::Main => "Main",
    }
  }

  fn color(self) -> u32 {
    match self {
      Self::A1 => 0x8bd9ae,
      Self::A2 => 0xd4baff,
      Self::Main => SPEED,
    }
  }
}

fn meter_height(db: f32) -> f32 {
  if db < -24. {
    0.4 * ((db + 60.) / 36.).max(0.)
  } else {
    1. + db.min(0.) / 40.
  }
}

fn bar(now: f32, peak: f32, over: bool) -> Div {
  let height = meter_height(20. * now.log10());
  let mark = meter_height(20. * peak.log10());
  let mut rail = div().relative().h_full().w(px(7.)).bg(rgb(0x090b0d));
  for (low, high, color) in [(-60., -12., GREEN), (-12., -3., AMBER), (-3., 0., RED)] {
    let base = meter_height(low);
    let top = meter_height(high).min(height);
    if top > base {
      rail = rail.child(
        div()
          .absolute()
          .w_full()
          .bottom(relative(base))
          .h(relative(top - base))
          .bg(rgb(color)),
      );
    }
  }
  if mark > 0. {
    rail = rail.child(
      div()
        .absolute()
        .w_full()
        .bottom(relative(mark))
        .mb(px(-1.))
        .h(px(2.))
        .bg(rgb(if over { RED } else { TEXT })),
    );
  }
  rail
}

fn number(db: Option<f64>) -> String {
  db.map_or_else(|| "−∞".to_owned(), |v| format!("{v:.1}"))
}

struct Strip {
  channel: Channel,
  faders: Faders,
  current: Option<Peaks>,
  held: Peaks,
  compact: bool,
}

impl Strip {
  fn signal(&self) -> Stateful<Div> {
    let ch = self.channel;
    let peak = ch.peaks(self.held);
    let now = ch.peaks(self.current.unwrap_or_default());
    let hot = if ch == Channel::Main {
      self.held.before_limiter
    } else {
      peak
    };
    let tip = format!(
      "{}    L {}   R {} dBFS    Peak hold    L {}   R {} dBFS",
      ch.name(),
      number(dbfs(now[0])),
      number(dbfs(now[1])),
      number(dbfs(peak[0])),
      number(dbfs(peak[1]))
    );
    let mut scale = div().relative().w(px(19.)).h_full().text_color(rgb(MUTED));
    for db in TICKS {
      if self.compact && matches!(db, -6 | -36) {
        continue;
      }
      scale = scale.child(
        timecode(db.to_string())
          .absolute()
          .bottom(relative(meter_height(db as f32)))
          .mb(px(-6.))
          .line_height(px(12.))
          .text_size(px(9.)),
      );
    }
    div()
      .flex()
      .h_full()
      .gap(px(2.))
      .child(bar(now[0], peak[0], hot[0] > 1.))
      .child(bar(now[1], peak[1], hot[1] > 1.))
      .child(scale)
      .id(("mixer-meter", ch as usize))
      .aria_label(tip.clone())
      .tooltip(hint(tip))
  }
}

impl Review {
  pub(in crate::review) fn mixer_width(&self, width: Pixels) -> Pixels {
    if !self.mixer_visible() {
      px(0.)
    } else if width < px(1050.) {
      px(213.)
    } else {
      px(267.)
    }
  }

  fn mixer_icon(
    &self,
    id: &'static str,
    icon: Icon,
    active: bool,
    tip: impl Into<SharedString>,
  ) -> Stateful<Div> {
    let button = icon_button(id, icon, active, tip).relative();
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |d| d.child(self.measure_monitor(id)));
    button
  }

  pub(in crate::review) fn mixer_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let open = self.studio.mixer.open;
    self
      .mixer_icon(
        "mixer",
        Icon::Mixer,
        open,
        if open {
          "Hide mixer"
        } else {
          "Show mixer and stereo meters"
        },
      )
      .on_click(cx.listener(|v, _, w, cx| {
        if !v.tape.dragging() {
          v.studio.mixer.open = !v.studio.mixer.open;
          v.focus_player(w, cx);
          cx.notify();
        }
      }))
  }

  fn fader(&self, strip: &Strip, cx: &Context<Self>) -> Stateful<Div> {
    let ch = strip.channel;
    let held = self.tape.mixer_drag.is_some_and(|d| d.channel == ch);
    let ready = self.can_mix(ch);
    let level = strip.faders.db(ch);
    let y = ch.position(level);
    let travel = Rc::new(Cell::new(0_f32));
    let measure = travel.clone();
    let label = format!(
      "{} gain    {} dB",
      ch.name(),
      number(level.is_finite().then_some(level))
    );
    let tip = if ready || held {
      format!("{label}    Drag vertically • Option bypasses snapping • Double-click for unity")
    } else if ch == Channel::A2 && !self.music.attached() {
      "Choose music to enable A2    M".into()
    } else {
      format!("{label}    Read only")
    };
    let mut rail = div()
      .id(ch.id())
      .relative()
      .h_full()
      .w(px(25.))
      .role(gpui::Role::Slider)
      .aria_label(label)
      .tooltip(hint(tip))
      .child(
        canvas(
          move |b, _, _| measure.set(f32::from(b.size.height)),
          |_, (), _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full(),
      )
      .child(
        div()
          .absolute()
          .left(px(10.))
          .w(px(4.))
          .h_full()
          .rounded(px(2.))
          .bg(rgb(0x080b0d)),
      );
    for gain in [-60., -24., -12., -6., 0., 6., 12.] {
      if ch == Channel::A2 && gain > 0. {
        continue;
      }
      let unity = gain == 0.;
      rail = rail.child(
        div()
          .absolute()
          .bottom(relative(ch.position(gain)))
          .left(px(if unity { 0. } else { 3. }))
          .w(px(if unity { 24. } else { 5. }))
          .h(px(1.))
          .bg(rgb(if unity { ch.color() } else { 0x67707a })),
      );
    }
    let thumb = div()
      .absolute()
      .bottom(relative(y))
      .mb(px(-6.))
      .w(px(23.))
      .h(px(13.))
      .rounded(px(2.))
      .border_1()
      .border_color(rgb(0x0a0b0c))
      .bg(rgb(if held { ch.color() } else { 0xb5bec6 }))
      .child(div().mt(px(5.)).w_full().h(px(1.)).bg(rgb(BASE)));
    #[cfg(feature = "visual-tests")]
    let thumb = thumb.when(self.offscreen, |d| d.child(self.measure_monitor(ch.id())));
    rail.child(thumb).when_else(
      ready,
      |rail| {
        rail.cursor_row_resize().on_mouse_down(
          MouseButton::Left,
          cx.listener(move |v, e: &MouseDownEvent, w, cx| {
            v.begin_fader(ch, travel.get(), e, w, cx);
            cx.stop_propagation();
          }),
        )
      },
      |rail| rail.when(!held, |r| r.opacity(0.5)),
    )
  }

  fn strip_buttons(&self, strip: &Strip, cx: &Context<Self>) -> Div {
    let ch = strip.channel;
    let muted = strip.faders.muted(ch);
    let solo = strip.faders.music.is_some_and(|m| m.enabled && m.solo);
    let id = match ch {
      Channel::A1 => "mute-a1",
      Channel::A2 => "mute-a2",
      Channel::Main => "mute-main",
    };
    let tip = format!(
      "{} {} in the mix    Changes the edit and export",
      if muted { "Unmute" } else { "Mute" },
      ch.name()
    );
    let mute = self
      .mixer_icon(
        id,
        if muted { Icon::Muted } else { Icon::Volume },
        muted,
        tip,
      )
      .w(px(26.))
      .h(px(21.))
      .when(muted, |b| b.bg(rgb(0x5d292a)))
      .when_else(
        self.can_mix(ch),
        |b| {
          b.on_click(cx.listener(move |v, _, w, cx| {
            let patch = if ch == Channel::A2 {
              json!({"enabled":muted})
            } else {
              json!({"muted":!muted})
            };
            v.apply_fader(ch, patch, w, cx);
          }))
        },
        |b| b.opacity(0.4).cursor_default(),
      );
    div()
      .flex()
      .flex_none()
      .h(px(24.))
      .items_center()
      .justify_center()
      .gap(px(3.))
      .child(mute)
      .when(ch == Channel::A2, |row| {
        row.child(
          self
            .mixer_icon(
              "solo-a2",
              Icon::SoloMusic,
              solo,
              if solo {
                "Turn off music solo in the mix    Changes the edit and export"
              } else {
                "Solo music in the mix    Changes the edit and export"
              },
            )
            .w(px(26.))
            .h(px(21.))
            .when_else(
              self.can_mix(ch),
              |b| {
                b.on_click(
                  cx.listener(move |v, _, w, cx| v.apply_fader(ch, json!({"solo":!solo}), w, cx)),
                )
              },
              |b| b.opacity(0.4).cursor_default(),
            ),
        )
      })
  }

  fn mixer_strip(&self, strip: Strip, cx: &Context<Self>) -> Div {
    let ch = strip.channel;
    let values = strip.faders;
    let empty = ch == Channel::A2 && values.music.is_none();
    let soloed_out = ch == Channel::A1 && values.music.is_some_and(|m| m.enabled && m.solo);
    let color = if empty || soloed_out {
      MUTED
    } else if values.muted(ch) {
      0xff938b
    } else {
      ch.color()
    };
    let db = values.db(ch);
    let gain = if empty {
      "—".to_owned()
    } else if ch == Channel::A2 {
      format!("{}%", values.level())
    } else if db > 0. {
      format!("+{db:.1}")
    } else {
      format!("{db:.1}")
    };
    let peak = ch.peaks(strip.held).into_iter().fold(0_f32, f32::max);
    let hot = if ch == Channel::Main {
      strip.held.before_limiter.iter().any(|v| *v > 1.)
    } else {
      peak > 1.
    };
    let peak_label = if hot {
      "OVER".to_owned()
    } else if strip.current.is_none() || empty {
      "—".to_owned()
    } else {
      number(dbfs(peak))
    };
    div()
      .flex_1()
      .min_w(px(0.))
      .flex()
      .flex_col()
      .bg(rgb(if ch == Channel::Main {
        0x21262e
      } else {
        0x1b1f24
      }))
      .border_t_2()
      .border_color(rgb(color))
      .child(
        div()
          .flex()
          .items_center()
          .justify_center()
          .h(px(20.))
          .flex_none()
          .text_size(px(11.))
          .font_weight(gpui::FontWeight::SEMIBOLD)
          .text_color(rgb(color))
          .child(ch.name()),
      )
      .child(
        div()
          .flex()
          .flex_1()
          .min_h(px(0.))
          .justify_center()
          .gap(px(if strip.compact { 1. } else { 6. }))
          .my(px(8.))
          .child(self.fader(&strip, cx))
          .child(strip.signal())
          .when(empty || soloed_out, |d| d.opacity(0.48)),
      )
      .child(
        div()
          .flex()
          .items_center()
          .justify_around()
          .flex_none()
          .h(px(17.))
          .bg(rgb(0x121518))
          .child(timecode(gain).text_size(px(10.)).text_color(rgb(color)))
          .child(
            timecode(peak_label)
              .text_size(px(10.))
              .text_color(rgb(if hot { RED } else { MUTED })),
          ),
      )
      .child(self.strip_buttons(&strip, cx))
  }

  pub(in crate::review) fn mixer_panel(&self, width: Pixels, cx: &Context<Self>) -> Div {
    let (current, held, error) = self.readings();
    let faders = self.faders();
    let compact = width < px(240.) || self.studio.hide_curves || !self.music.attached();
    let status = if error.is_some() {
      "Unavailable"
    } else if current.is_none() {
      "Reading…"
    } else if self.tape.mixer_drag.is_some() || faders.preview.is_some() {
      "Preview"
    } else {
      "dBFS"
    };
    let tip = error.unwrap_or("Left and right sample peaks at the playhead. Red shows levels above full scale before limiting.").to_owned();
    let head = div()
      .flex()
      .items_center()
      .pl(px(9.))
      .pr_1()
      .gap_1()
      .flex_none()
      .h(px(28.))
      .bg(rgb(0x181b1f))
      .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Mixer"))
      .child(
        div()
          .id("meter-status")
          .flex_1()
          .min_w(px(0.))
          .truncate()
          .text_size(px(10.))
          .tooltip(hint(tip))
          .text_color(rgb(if error.is_some() { RED } else { MUTED }))
          .child(status),
      )
      .child(
        self
          .mixer_icon(
            "reset-peaks",
            Icon::Reset,
            false,
            "Clear held peaks and overload indicators",
          )
          .w(px(23.))
          .h(px(21.))
          .on_click(cx.listener(|v, _, w, cx| {
            v.studio.mixer.reset_peaks();
            v.focus_player(w, cx);
            cx.notify();
          })),
      )
      .child(
        self
          .mixer_icon("close-mixer", Icon::Close, false, "Close mixer")
          .w(px(23.))
          .h(px(21.))
          .on_click(cx.listener(|v, _, w, cx| {
            v.studio.mixer.open = false;
            v.focus_player(w, cx);
            cx.notify();
          })),
      );
    let strips = [Channel::A1, Channel::A2, Channel::Main].map(|channel| {
      self.mixer_strip(
        Strip {
          channel,
          faders,
          current,
          held,
          compact,
        },
        cx,
      )
    });
    div()
      .relative()
      .flex_none()
      .w(width)
      .min_h(px(162.))
      .bg(rgb(0x090b0d))
      .child(
        div()
          .absolute()
          .inset_0()
          .flex()
          .flex_col()
          .overflow_hidden()
          .pl(px(1.))
          .pt(px(1.))
          .child(head)
          .child(
            div()
              .flex()
              .flex_1()
              .min_h(px(0.))
              .gap(px(1.))
              .children(strips),
          ),
      )
  }
}
