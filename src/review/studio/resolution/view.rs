use super::super::view::playback_summary;
use super::*;
use PlaybackResolution::*;

impl PlaybackResolution {
  pub(in crate::review::studio) fn name(self) -> &'static str {
    match self {
      Auto => "Auto",
      Full => "Full",
      Half => "Half",
      Quarter => "Quarter",
    }
  }

  fn short(self) -> &'static str {
    match self {
      Half => "½",
      Quarter => "¼",
      _ => self.name(),
    }
  }

  fn description(self) -> String {
    let detail = if self == Auto {
      "Prefer native playback. Use 540p for effects and 360p in reverse or A/B.".to_owned()
    } else {
      let width = self.width(1., false);
      format!(
        "Play at {width} × {}. Pause to inspect at 1080p.",
        width * 9 / 16
      )
    };
    format!(
      "{} playback resolution\n{detail}\nExport settings stay unchanged.",
      self.name()
    )
  }
}

impl Review {
  pub(in crate::review::studio) fn playback_toggle(
    &self,
    control: Stateful<Div>,
    _id: &'static str,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    #[cfg(feature = "visual-tests")]
    let control = control.child(self.measure_monitor(_id));
    control
      .cursor_pointer()
      .when(self.studio.playback_options, |d| d.bg(rgb(SELECTED)))
      .hover(|s| s.bg(rgb(BORDER)))
      .on_click(cx.listener(|v, _, w, cx| {
        v.set_playback_options(!v.studio.playback_options);
        v.focus_player(w, cx);
        cx.notify();
      }))
  }

  pub(in crate::review) fn playback_ruler_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let resolution = self.studio.playback_resolution;
    let arrow = if self.studio.playback_options {
      Icon::Ascending
    } else {
      Icon::Descending
    };
    let tip = self.timebase_hint();
    self.playback_toggle(
      div()
        .id("sequence-frame-rate")
        .role(gpui::Role::Button)
        .aria_label(format!(
          "Playback settings. {} resolution",
          resolution.name()
        ))
        .tooltip(hint(tip))
        .w(px(65.))
        .h(px(21.))
        .rounded(px(3.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .child(format!("{} fps", render::FPS))
        .when_else(
          resolution == Auto,
          |d| d.child(arrow.glyph(MUTED).size(px(12.))),
          |d| {
            d.child(div().text_color(rgb(ACCENT)).child(if resolution == Full {
              "1×"
            } else {
              resolution.short()
            }))
          },
        ),
      "sequence-frame-rate",
      cx,
    )
  }

  fn resolution_button(&self, mode: PlaybackResolution, cx: &Context<Self>) -> Stateful<Div> {
    let id = match mode {
      Auto => "playback-auto",
      Full => "playback-full",
      Half => "playback-half",
      Quarter => "playback-quarter",
    };
    let active = self.studio.playback_resolution == mode;
    let label = format!(
      "{} playback resolution{}",
      mode.name(),
      if active { ", selected" } else { "" }
    );
    let item = button(id, mode.short(), active)
      .flex_none()
      .w(px(if matches!(mode, Auto | Full) {
        46.
      } else {
        34.
      }))
      .h(px(23.))
      .role(gpui::Role::Button)
      .aria_label(label)
      .tooltip(hint(mode.description()));
    #[cfg(feature = "visual-tests")]
    let item = item.child(self.measure_monitor(id));
    item.on_click(cx.listener(move |v, _, w, cx| {
      v.set_playback_resolution(mode, cx);
      v.focus_player(w, cx);
    }))
  }

  fn preview_gap_button(
    &self,
    stats: &cadence::Cadence,
    wide: bool,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let target = self.preview_gap_target();
    let tip = match (target, stats.gap_after_ms) {
      (Some(t), _) => format!(
        "Go to {} before the longest gap ({} ms)",
        playhead::format(t),
        stats.longest_gap_ms
      ),
      (_, Some(_)) => "Pause to inspect the longest gap".to_owned(),
      _ => "Waiting for two pictures to measure a gap".to_owned(),
    };
    let item = div()
      .id("seek-playback-gap")
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .rounded(px(3.))
      .h(px(23.))
      .px_1()
      .flex_none()
      .flex()
      .items_center()
      .gap_1()
      .text_color(rgb(if stats.longest_gap_ms > cadence::LATE_MS {
        GOLD
      } else {
        MUTED
      }))
      .child(format!("Max  {} ms", stats.longest_gap_ms))
      .when_some(target.filter(|_| wide), |d, t| {
        d.child(
          timecode(playhead::format(t))
            .text_color(rgb(ACCENT))
            .text_size(px(11.)),
        )
      })
      .child(
        Icon::Locate
          .glyph(if target.is_some() { ACCENT } else { BORDER })
          .size(px(14.)),
      );
    if target.is_none() {
      return item;
    }
    #[cfg(feature = "visual-tests")]
    let item = item.child(self.measure_monitor("seek-playback-gap"));
    item
      .bg(rgb(RAISED))
      .cursor_pointer()
      .hover(|s| s.bg(rgb(BORDER)))
      .on_click(cx.listener(|v, _, w, cx| {
        if v.seek_playback_gap(cx).is_ok() {
          v.focus_player(w, cx);
        }
      }))
  }

  pub(in crate::review) fn playback_options_bar(&self, width: Pixels, cx: &Context<Self>) -> Div {
    let compact = width < px(980.);
    let monitor = self.studio.monitor.as_ref();
    let mode = self.studio.playback_resolution;
    let rate = monitor.map_or(1., |m| if m.rate == 0. { 1. } else { m.rate });
    let pixels = mode.width(rate, self.comparing_versions());
    let value = if self.comparison.active() {
      "Applies on return to timeline".to_owned()
    } else if monitor.is_none() && mode == Auto {
      "Native".to_owned()
    } else {
      format!("{pixels} × {}", pixels * 9 / 16)
    };
    let close = icon_button(
      "close-playback-options",
      Icon::Close,
      false,
      "Close playback settings    Esc",
    );
    #[cfg(feature = "visual-tests")]
    let close = close.child(self.measure_monitor("close-playback-options"));
    div()
      .flex_none()
      .h(px(tape::OPTIONS_HEIGHT))
      .flex()
      .items_center()
      .gap_2()
      .text_size(px(11.))
      .text_color(rgb(MUTED))
      .border_t_1()
      .border_color(rgb(BORDER))
      .child(Icon::Speed.glyph(MUTED).size(px(16.)))
      .child(if compact {
        "Playback"
      } else {
        "Playback resolution"
      })
      .child(
        div().flex().gap(px(2.)).children(
          [Auto, Full, Half, Quarter]
            .into_iter()
            .map(|mode| self.resolution_button(mode, cx)),
        ),
      )
      .child(timecode(value).text_size(px(11.)).text_color(rgb(ACCENT)))
      .when_some(monitor.filter(|m| m.rate == 0.), |bar, m| {
        let still = if m.pending {
          Some("Updating…".to_owned())
        } else {
          m.image
            .as_ref()
            .map(|i| format!("Still  {}p", i.size(0).height.0))
        };
        bar.children(still)
      })
      .child(div().flex_1().min_w(px(0.)))
      .when_some(monitor, |bar, m| {
        bar.when_some(m.report.cadence.as_ref(), |bar, stats| {
          let last = if m.rate == 0. { "Last" } else { "Live" };
          let count = |n, label| {
            div()
              .text_color(rgb(if n == 0 { MUTED } else { GOLD }))
              .child(format!("{n} {label}"))
          };
          bar
            .child(
              div()
                .id("preview-performance")
                .tooltip(hint(playback_summary(stats)))
                .flex()
                .items_center()
                .gap_3()
                .child(format!("{last}  {}p", m.report.width * 9 / 16))
                .when(!compact, |d| d.child(format!("{} frames", stats.presented)))
                .child(count(stats.skipped, "skipped"))
                .child(count(
                  stats.stalls,
                  if stats.stalls == 1 { "stall" } else { "stalls" },
                )),
            )
            .child(self.preview_gap_button(stats, width >= px(1130.), cx))
        })
      })
      .child(close.on_click(cx.listener(|v, _, w, cx| {
        v.set_playback_options(false);
        v.focus_player(w, cx);
        cx.notify();
      })))
  }
}
