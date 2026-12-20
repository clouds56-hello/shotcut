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
      "Prefer native playback. Effects start at 540p. Canvas, Scene, shot loops, reverse and comparisons start at 360p.".to_owned()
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

  // A short tick represents one decoded picture. Avoid implying that
  // the whole shot was cached or taking over the ruler's hit targets.
  pub(in crate::review) fn preload_ticks(
    &self,
    view: viewport::Viewport,
    width: f32,
    ruler_height: f32,
  ) -> Option<Div> {
    if self.studio.hide_preload_indicators || self.comparison.active() || self.comparing_versions()
    {
      return None;
    }
    let m = self
      .studio
      .monitor
      .as_ref()
      .filter(|m| m.rate == 0. && m.failed.is_none())?;
    let marks = &m.indicators;
    if marks.ready_ms.is_empty() && marks.preparing_ms.is_none() {
      return None;
    }
    let ticks = marks
      .ready_ms
      .iter()
      .map(|&at| (at, PRELOAD_READY))
      .chain(marks.preparing_ms.map(|at| (at, PRELOAD_PREPARING)))
      .filter(|(at, _)| view.contains(*at))
      .map(|(at, color)| {
        let x = (view.fraction(at) as f32 * width).round();
        let length = 10_f32.min(width);
        let left = (x - length / 2.).clamp(0., width - length);
        div()
          .absolute()
          .top_0()
          .left(px(left))
          .w(px(length))
          .h(px(3.))
          .bg(rgb(color))
      });
    Some(
      div()
        .absolute()
        .left_0()
        .w_full()
        .top(px(ruler_height - 3.))
        .h(px(3.))
        .children(ticks),
    )
  }

  fn preload_button(&self, wide: bool, cx: &Context<Self>) -> Stateful<Div> {
    let shown = !self.studio.hide_preload_indicators;
    let action = if shown { "Hide" } else { "Show" };
    let mut tip = format!(
      "{action} frame cache indicators    Blue marks a ready frame. Red marks one being prepared.\nHiding the marks keeps preloading on."
    );
    let m = self
      .studio
      .monitor
      .as_ref()
      .filter(|m| m.failed.is_none() && m.rate == 0.);
    let timing = m.and_then(|m| m.first_picture_ms);
    if let Some(ms) = timing {
      tip.push_str(&format!(
        "\nThe monitor received the first picture in {ms} ms."
      ));
    }
    let button = icon_button("preload-indicators", Icon::PreloadIndicators, shown, tip)
      .h(px(23.))
      .w(px(26.))
      .when_some(m.filter(|_| wide), |d, m| {
        let n = m.indicators.ready_ms.len();
        let preparing = m.indicators.preparing_ms.is_some();
        d.w_auto()
          .px_1()
          .gap_1()
          .child(div().w(px(7.)).h(px(3.)).bg(rgb(if preparing {
            PRELOAD_PREPARING
          } else if n > 0 {
            PRELOAD_READY
          } else {
            MUTED
          })))
          .child(format!("{n} ready"))
          .when_some(timing, |d, ms| {
            d.child(
              timecode(format!("First frame  {ms} ms"))
                .text_color(rgb(MUTED))
                .text_size(px(11.)),
            )
          })
      })
      .on_click(cx.listener(|v, _, w, cx| {
        v.studio.hide_preload_indicators = !v.studio.hide_preload_indicators;
        v.focus_player(w, cx);
        cx.notify();
      }));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("preload-indicators"));
    button
  }

  pub(in crate::review) fn playback_options_bar(&self, width: Pixels, cx: &Context<Self>) -> Div {
    let compact = width < px(980.);
    let monitor = self.studio.monitor.as_ref();
    let mode = self.studio.playback_resolution;
    // Changing perspective during a pass retains its decoder. When stopped
    // the report belongs to the last pass, which can have a different size.
    let live = monitor.filter(|m| m.rate != 0.);
    let pixels = live.map_or_else(|| mode.width(1., self.paired_preview()), |m| m.report.width);
    let value = if self.comparison.active() {
      "Applies on return to timeline".to_owned()
    } else if monitor.is_none() && mode == Auto {
      "Native".to_owned()
    } else {
      let when = if live.is_some() { "Live" } else { "Next" };
      format!("{when}  {pixels} × {}", pixels * 9 / 16)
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
      .when(
        !self.comparison.active() && !self.comparing_versions(),
        |bar| {
          bar.child(self.preload_button(
            width >= px(775.) && monitor.is_some_and(|m| m.report.cadence.is_none()),
            cx,
          ))
        },
      )
      .child(div().flex_1().min_w(px(0.)))
      .when_some(monitor, |bar, m| {
        bar.when_some(m.report.cadence.as_ref(), |bar, stats| {
          let rate = if m.rate == 0. {
            Some(format!("Last  {}p", m.report.width * 9 / 16))
          } else {
            stats.fps.map(|n| format!("{n} fps"))
          };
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
                .children(rate)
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
