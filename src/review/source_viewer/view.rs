use super::*;
use transport::{Transport, TransportBar};

pub(in crate::review) const SOURCE: u32 = 0x92caff;
const INLINE_DURATION: Pixels = px(400.);

fn pane() -> Div {
  div()
    .flex_1()
    .min_w(px(0.))
    .flex()
    .flex_col()
    .overflow_hidden()
}

fn strip(width: Pixels) -> Div {
  div()
    .flex_none()
    .h(px(40.))
    .flex()
    .items_center()
    .justify_center()
    .gap(TransportBar::gap(width))
}

impl Review {
  pub(in crate::review) fn source_viewer_toggle(&self, cx: &Context<Self>) -> Stateful<Div> {
    let dual = self.source_viewer_visible();
    let tip = if dual {
      "Hide the source viewer and keep its marks    D"
    } else {
      "Show source and timeline viewers    D"
    };
    let button = icon_button("dual-viewer", Icon::DualViewer, dual, tip);
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("dual-viewer"));
    button.on_click(cx.listener(|v, _, w, cx| v.toggle_source_viewer(false, w, cx)))
  }

  pub(in crate::review) fn dual_monitors(
    &self,
    video: Div,
    width: Pixels,
    controls: impl IntoIterator<Item = Stateful<Div>>,
    window: &Window,
    cx: &Context<Self>,
  ) -> Div {
    let docked = self.assets.docked();
    let half = (width - px(2.)) * 0.5;
    let hits = self.viewer_hits();
    let source = if docked {
      self.asset_source_pane(half, cx)
    } else {
      self.video_source_pane(half, &hits, window, cx)
    };
    let shot = self.selected.map_or("", |key| self.shot_id(key));
    let right = self
      .monitor_header(
        Pane::Timeline,
        "Timeline",
        shot,
        self.transport_rate(),
        half,
        cx,
      )
      .when(!docked, |bar| {
        bar.child(self.source_button(
          "match-source-viewer",
          Icon::Match,
          "Match the timeline frame in Source    ⇧D",
          Request::Match {},
          cx,
        ))
      })
      .child(self.dual_clock(Pane::Timeline, half, window, cx))
      .when(!docked, |bar| {
        bar.child(self.source_viewer_toggle(cx).w(px(24.)).h(px(22.)))
      });
    let program_controls = strip(half)
      .child(
        div()
          .min_w(px(0.))
          .flex_1()
          .flex()
          .justify_end()
          .items_center()
          .when(half >= px(340.), |d| d.child(self.play_around_button(cx)))
          .child(
            self
              .jog_wheel(playhead::Target::Primary, cx)
              .w(TransportBar::side_width(half)),
          ),
      )
      .children(controls)
      .child(
        div()
          .min_w(px(0.))
          .flex_1()
          .flex()
          .when(half >= px(340.) && self.visible.len() > 1, |d| {
            d.child(self.comparison_button(cx))
          })
          .when(!docked, |d| d.child(self.preview_toggle(cx)))
          .child(self.mute_button(cx).w(px(26.))),
      );
    div()
      .flex_1()
      .min_h(px(0.))
      .flex()
      .gap(px(2.))
      .bg(rgb(BASE))
      .child(source)
      .child(
        pane()
          // Each header control selects its own pane. Changing focus on
          // mouse-down would toggle the newly selected zoom tools off on click.
          .child(right)
          .child(self.timeline_input(
            video.children(self.preview_badge(Pane::Timeline, window, cx)),
            cx,
          ))
          .when(!docked, |pane| {
            pane.child(self.monitor_ruler(Pane::Timeline, half, &hits, cx))
          })
          .child(self.timeline_input(program_controls, cx)),
      )
  }

  // Stack the readouts when both side panels leave very little width.
  // The mark length and the editable position have independent hit areas.
  fn dual_clock(&self, side: Pane, half: Pixels, window: &Window, cx: &Context<Self>) -> Div {
    let target = match side {
      Pane::Source => playhead::Target::SourceViewer,
      Pane::Timeline => playhead::Target::Primary,
    };
    let clock = self.viewer_clock(target, window, cx);
    let column = div().flex_none().flex().flex_col().items_end();
    if half < INLINE_DURATION
      && let Some(duration) = self.duration_field(side, true)
    {
      column
        .line_height(px(12.))
        .child(clock.py_0().h(px(14.)))
        .child(duration)
    } else {
      column.child(clock)
    }
  }

  pub(in crate::review) fn monitor_header(
    &self,
    side: Pane,
    label: &'static str,
    name: &str,
    rate: f32,
    half: Pixels,
    cx: &Context<Self>,
  ) -> Div {
    let (id, color, bg, target) = match side {
      Pane::Source => ("focus-source", SOURCE, 0x203349, "Source"),
      Pane::Timeline => ("focus-timeline", ACCENT, SELECTED, "Timeline"),
    };
    let active = if self.assets.docked() {
      self.assets.focus == side
    } else {
      self.source_viewer.as_ref().is_some_and(|s| s.focus == side)
    };
    let duration = if half < INLINE_DURATION {
      None
    } else {
      self.duration_field(side, false)
    };
    let stacked = half < px(370.) || (duration.is_some() && half < px(495.));
    let tip = if active {
      format!("{target} has keyboard focus    Q to switch viewers")
    } else {
      format!("Focus {target}    Q")
    };
    let tip = if name.is_empty() {
      tip
    } else {
      format!("{tip}\n{name}")
    };
    let display = if side == Pane::Source && half < px(420.) {
      recording_stem(name)
    } else {
      name
    };
    let title = div()
      .id(id)
      .relative()
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .cursor_pointer()
      .flex_1()
      .min_w(px(0.))
      .h_full()
      .flex()
      .when_else(
        stacked,
        |d| {
          d.flex_col()
            .justify_center()
            .line_height(px(12.))
            .text_size(px(10.))
        },
        |d| d.gap_1().items_center(),
      )
      .hover(|d| d.bg(rgb(bg)))
      .when(active && !stacked, |title| {
        title.child(Icon::Keyboard.glyph(color).size(px(15.)))
      })
      .child(
        div()
          .flex_none()
          .font_weight(gpui::FontWeight::SEMIBOLD)
          .text_color(rgb(if active { color } else { MUTED }))
          .child(label)
          .when(
            side == Pane::Source
              && !self.assets.docked()
              && self
                .source_viewer
                .as_ref()
                .is_some_and(|s| s.player.using_proxy()),
            |d| d.flex().items_center().child(proxy_label()),
          ),
      )
      .child(source_label(display).when_else(stacked, |d| d.w_full(), |d| d.flex_1()))
      .when(rate != 0. && rate != 1. && !stacked, |d| {
        d.child(
          timecode(format!("{rate}×"))
            .text_size(px(10.))
            .text_color(rgb(color)),
        )
      })
      .on_click(cx.listener(move |v, _, w, cx| {
        v.select_pane(side, cx);
        v.focus_player(w, cx);
      }));
    #[cfg(feature = "visual-tests")]
    let title = title.child(self.measure_monitor(id));
    div()
      .flex_none()
      .h(px(28.))
      .px_1()
      .flex()
      .gap(px(if stacked { 2. } else { 4. }))
      .items_center()
      .text_size(px(11.))
      .bg(rgb(if active { bg } else { PANEL }))
      .border_b_2()
      .border_color(rgb(if active { color } else { BASE }))
      .when(
        side == Pane::Timeline
          || (self.source_viewer_visible() && self.source_viewer_skim().is_none()),
        |bar| bar.child(self.pane_zoom_button(side, half, cx)),
      )
      .children(duration)
      .child(title)
  }

  fn video_source_pane(
    &self,
    half: Pixels,
    hits: &[matching::Hit],
    window: &Window,
    cx: &Context<Self>,
  ) -> Div {
    let s = self.source_viewer.as_ref().expect("visible source viewer");
    let skim = self.source_viewer_skim();
    let skim_frame = skim.and_then(|f| match f.item {
      skim::Item::Pool(item) => Some((item.recording_name(self)?, f.source_ms)),
      _ => None,
    });
    let (label, name) = skim_frame.map_or(("Source", s.file.as_str()), |(file, _)| ("Skim", file));
    let range = self.source_play_range().filter(|_| skim.is_none());
    let left = self.monitor_header(Pane::Source, label, name, s.snapshot.rate, half, cx)
      .when_some(range, |bar, range| {
        let duration = format_time(range.end - range.start);
        let tip = format!(
          "Copy source selection for the editor    ⌘C in Source    {}    {} – {}    Duration {duration}",
          s.file,
          format_time(range.start),
          format_time(range.end)
        );
        let icon = if s.copied.visible() {
          Icon::Check
        } else {
          Icon::Copy
        };
        bar.child(
          icon_button("copy-source-range", icon, s.copied.visible(), tip)
            .w(px(24.))
            .h(px(22.))
            .on_click(cx.listener(|v, _, _, cx| {
              v.select_pane(Pane::Source, cx);
              v.copy_viewer_range(cx);
            })),
        )
      })
      .when(skim.is_none(), |bar| bar.child(self.match_button(MatchAction::Reverse, hits, cx)))
      .map(|bar| {
        if let Some((_, at)) = skim_frame {
          bar.child(timecode(format_time(at)).px_1().text_color(rgb(SOURCE)))
        } else {
          bar.child(self.dual_clock(Pane::Source, half, window, cx))
        }
      });
    pane()
      .child(left)
      .child(
        self
          .source_picture(s, skim, cx)
          .children(self.preview_badge(Pane::Source, window, cx))
          .children(self.clock_hint(playhead::Target::SourceViewer, window)),
      )
      .when_else(
        skim.is_some(),
        |pane| {
          let load = icon_button(
            "load-source-skim",
            Icon::DualViewer,
            false,
            "Load this preview in Source    Option-click a thumbnail",
          );
          let dismiss = icon_button(
            "dismiss-source-skim",
            Icon::Close,
            false,
            "Return to the loaded source    Esc",
          );
          #[cfg(feature = "visual-tests")]
          let (load, dismiss) = (
            load.child(self.measure_monitor("load-source-skim")),
            dismiss.child(self.measure_monitor("dismiss-source-skim")),
          );
          pane.child(
            strip(half)
              .h(px(60.))
              .bg(rgb(PANEL))
              .child(load.on_click(
                cx.listener(|v, _, w, cx| v.source_viewer_click(Request::LoadSkim {}, w, cx)),
              ))
              .child(dismiss.on_click(cx.listener(|v, _, _, cx| v.clear_skim(cx)))),
          )
        },
        |pane| {
          pane
            .child(self.monitor_ruler(Pane::Source, half, hits, cx))
            .child(strip(half).children(self.source_transport_buttons(s, half, hits, cx)))
        },
      )
  }

  fn source_picture(
    &self,
    s: &SourceViewer,
    skim: Option<&skim::Preview>,
    cx: &Context<Self>,
  ) -> Div {
    let stage = div()
      .relative()
      .flex_1()
      .min_h(px(0.))
      .overflow_hidden()
      .bg(rgb(0x050607));
    if let Some(frame) = skim {
      return stage.child(frame.overlay()).child(
        div()
          .absolute()
          .inset_0()
          .id("keep-source-skim")
          .cursor_pointer()
          .role(gpui::Role::Button)
          .aria_label("Load this preview in Source")
          .tooltip(hint("Load this preview in Source"))
          .on_click(cx.listener(|v, _, w, cx| v.source_viewer_click(Request::LoadSkim {}, w, cx))),
      );
    }
    if let Some(e) = &s.snapshot.error {
      return stage.child(player_message(e.clone()));
    }
    if !s.snapshot.ready {
      return stage.child(player_message("Loading source…"));
    }
    let aspect = s.player.aspect_ratio().unwrap_or(16. / 9.);
    #[cfg(feature = "visual-tests")]
    if let Some(frame) = &self.control.source_still {
      return stage.child(self.pane_picture(Pane::Source, still_image(frame.clone()), aspect, cx));
    }
    stage.child(self.pane_picture(Pane::Source, s.player.view(), aspect, cx))
  }

  pub(in crate::review) fn toggle_source_playback(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Some(s) = self.source_viewer.as_ref().filter(|s| s.snapshot.ready) else {
      return;
    };
    self.source_viewer_click(
      if s.snapshot.playing {
        Request::Pause {}
      } else {
        Request::Play {}
      },
      window,
      cx,
    );
  }

  fn source_button(
    &self,
    id: &'static str,
    icon: Icon,
    tip: &'static str,
    action: Request,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let s = self.source_viewer.as_ref().expect("visible source viewer");
    let active = match action {
      Request::In {} => s.marks.start.is_some(),
      Request::Out {} => s.marks.end.is_some(),
      Request::PlayRange {} => s.snapshot.audition == Some(Audition::Once),
      Request::Loop {} => s.snapshot.audition == Some(Audition::Loop),
      Request::Mute { .. } => s.muted,
      _ => false,
    };
    let available = match action {
      Request::Match {} => true,
      Request::PlayRange {} | Request::Loop {} | Request::Clear {} => s.range().is_some(),
      _ => s.snapshot.ready && !s.snapshot.seeking,
    };
    let button = icon_button(id, icon, active, tip).w(px(24.)).h(px(23.));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor(id));
    button.when_else(
      available,
      |b| b.on_click(cx.listener(move |v, _, w, cx| v.source_viewer_click(action.clone(), w, cx))),
      |b| b.cursor_default().opacity(0.4),
    )
  }

  pub(super) fn source_mark_button(&self, out: bool, cx: &Context<Self>) -> Stateful<Div> {
    if out {
      self.source_button(
        "source-out",
        Icon::MarkOut,
        "Mark source out    O in Source · ⇧O to go to Out",
        Request::Out {},
        cx,
      )
    } else {
      self.source_button(
        "source-in",
        Icon::MarkIn,
        "Mark source in    I in Source · ⇧I to go to In",
        Request::In {},
        cx,
      )
    }
  }

  fn source_transport_buttons(
    &self,
    s: &SourceViewer,
    width: Pixels,
    hits: &[matching::Hit],
    cx: &Context<Self>,
  ) -> Vec<Stateful<Div>> {
    let bar = transport::TransportBar::dual(width, s.snapshot.rate, SOURCE);
    let control = |id, command, tip, request: Request| {
      let enabled = if matches!(command, Transport::Stop) {
        s.snapshot.playing
      } else {
        s.snapshot.ready
      };
      bar
        .button(id, command, tip, enabled, self)
        .when(enabled, |b| {
          b.on_click(cx.listener(move |v, _, w, cx| v.source_viewer_click(request.clone(), w, cx)))
        })
    };
    let side = TransportBar::side_width(width);
    let compact = TransportBar::marks_on_ruler(width);
    let (volume, tip) = if s.muted {
      (Icon::Muted, "Unmute source when timeline is paused")
    } else if self.source_silent() {
      (
        Icon::Muted,
        "Mute source independently    Timeline or master mute has priority",
      )
    } else {
      (Icon::Volume, "Mute source independently")
    };
    let mut buttons = Vec::with_capacity(15);
    if compact {
      buttons.push(self.match_button(MatchAction::Mark, hits, cx).w(side));
    } else {
      buttons.push(self.source_mark_button(false, cx).w(side));
      buttons.push(self.source_mark_button(true, cx).w(side));
    }
    buttons.push(
      self
        .source_button(
          "source-clear",
          Icon::Reset,
          "Clear source marks    ⌥X in Source",
          Request::Clear {},
          cx,
        )
        .w(side),
    );
    buttons.push(self.jog_wheel(playhead::Target::SourceViewer, cx).w(side));
    buttons.push(control(
      "source-start",
      Transport::PreviousClip,
      "Go to source start    Home in Source",
      Request::GoStart {},
    ));
    if bar.steps {
      buttons.push(control(
        "source-step-back",
        Transport::StepBack,
        "Previous source frame    ← in Source",
        Request::StepBack {},
      ));
    }
    buttons.extend([
      control(
        "source-reverse",
        Transport::Reverse,
        "Play source in reverse    J in Source · Repeat for 2× or 4×",
        Request::Reverse {},
      ),
      control(
        "source-stop",
        Transport::Stop,
        "Stop source    K in Source · Space to play or pause",
        Request::Pause {},
      ),
      control(
        "source-play",
        Transport::Forward,
        "Play source forward    L in Source · Repeat for 2× or 4×",
        Request::Forward {},
      ),
    ]);
    if bar.steps {
      buttons.push(control(
        "source-step-forward",
        Transport::StepForward,
        "Next source frame    → in Source",
        Request::StepForward {},
      ));
    }
    buttons.push(control(
      "source-end",
      Transport::NextClip,
      "Go to source end    End in Source",
      Request::GoEnd {},
    ));
    buttons.push(
      self
        .source_button(
          "source-play-range",
          Icon::PlayRange,
          "Play marked source range once    / in Source",
          Request::PlayRange {},
          cx,
        )
        .w(side),
    );
    buttons.push(
      self
        .source_button(
          "source-loop",
          Icon::Loop,
          if s.snapshot.audition == Some(Audition::Loop) {
            "Stop looping marked source range    ⌘L in Source"
          } else {
            "Loop marked source range    ⌘L in Source"
          },
          Request::Loop {},
          cx,
        )
        .w(side),
    );
    if !compact {
      buttons.push(self.match_button(MatchAction::Mark, hits, cx).w(side));
    }
    buttons.push(
      self
        .source_button(
          "source-mute",
          volume,
          tip,
          Request::Mute { muted: !s.muted },
          cx,
        )
        .w(side),
    );
    buttons
  }
}
