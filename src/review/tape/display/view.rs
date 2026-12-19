use super::*;
use crate::review::slider::Slider;

impl Review {
  pub(in crate::review) fn timeline_panel_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let collapsed = self.timeline_collapsed();
    let tip = if collapsed {
      "Show timeline tracks    T"
    } else {
      "Collapse timeline to a scrub bar    T"
    };
    let button = icon_button("timeline-panel-toggle", Icon::PanelBottom, !collapsed, tip);
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| {
      b.child(self.measure_monitor("timeline-panel-toggle"))
    });
    if !self.can_resize_timeline() || self.active_panels().cinema {
      button.opacity(0.4)
    } else {
      button.on_click(cx.listener(|v, _, w, cx| v.toggle_timeline_panel(w, cx)))
    }
  }

  pub(in crate::review::tape) fn pin_button(
    &self,
    id: &'static str,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let fixed = self.fixed_playhead();
    let tip = if fixed {
      "Release the fixed playhead    Y"
    } else {
      "Fix the playhead at the center    Y"
    };
    icon_button(id, Icon::FixedPlayhead, fixed, tip).on_click(cx.listener(|v, _, w, cx| {
      v.set_fixed_playhead(!v.studio.fixed_playhead);
      v.focus_player(w, cx);
      cx.notify();
    }))
  }

  pub(in crate::review::tape) fn timeline_options_button(
    &self,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let filtered = self.studio.tracks.occupied_only;
    let (icon, tip) = if filtered && !self.studio.timeline_options {
      (
        Icon::Filter,
        "Timeline view options    Empty layer tracks are filtered",
      )
    } else {
      (Icon::TimelineOptions, "Timeline view options")
    };
    let button = icon_button(
      "timeline-options",
      icon,
      self.studio.timeline_options || filtered,
      tip,
    )
    .on_click(cx.listener(|v, _, w, cx| {
      v.set_timeline_options(!v.studio.timeline_options);
      v.focus_player(w, cx);
      cx.notify();
    }));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("timeline-options"));
    button
  }

  pub(in crate::review::tape) fn timeline_options_bar(
    &self,
    heights: TrackHeights,
    cx: &Context<Self>,
  ) -> Div {
    use TimelineThumbnails::*;
    let modes = [
      (
        "timeline-filmstrip",
        Filmstrip,
        Icon::Filmstrip,
        "Continuous filmstrip",
      ),
      (
        "timeline-head-tail",
        HeadTail,
        Icon::HeadTail,
        "Show the first and last frames at each cut",
      ),
      (
        "timeline-labels",
        None,
        Icon::ClipLabels,
        "Show clip labels without thumbnails",
      ),
    ];
    div()
      .h(px(OPTIONS_HEIGHT))
      .flex_none()
      .flex()
      .items_center()
      .gap_2()
      .border_t_1()
      .border_color(rgb(BORDER))
      .child(self.pin_button("options-pin", cx))
      .child(self.reuse_button(cx))
      .child(self.occupied_button(cx))
      .child(div().h(px(17.)).w(px(1.)).bg(rgb(BORDER)))
      .child(div().text_color(rgb(MUTED)).child("Thumbnails"))
      .child(
        div()
          .flex()
          .gap_1()
          .children(modes.into_iter().map(|(id, mode, icon, tip)| {
            icon_button(id, icon, mode == self.studio.tracks.thumbnails, tip).on_click(cx.listener(
              move |v, _, w, cx| {
                v.studio.tracks.thumbnails = mode;
                v.focus_player(w, cx);
                cx.notify();
              },
            ))
          })),
      )
      .child(div().h(px(17.)).w(px(1.)).bg(rgb(BORDER)))
      .child(
        div()
          .flex()
          .items_center()
          .flex_1()
          .min_w(px(0.))
          .gap_3()
          .child(self.height_slider(Track::Video, heights.video, cx))
          .child(self.height_slider(Track::Audio, heights.music, cx)),
      )
      .child(
        icon_button(
          "reset-track-layout",
          Icon::Reset,
          false,
          "Restore all layer tracks, automatic heights, filmstrip, clip markers and reuse indicators",
        )
        .on_click(cx.listener(|v, _, w, cx| {
          v.studio.tracks = TrackLayout::default();
          v.focus_player(w, cx);
          cx.notify();
        })),
      )
      .child(
        icon_button(
          "close-timeline-options",
          Icon::Close,
          false,
          "Close timeline view options    Esc",
        )
        .on_click(cx.listener(|v, _, w, cx| {
          v.set_timeline_options(false);
          v.focus_player(w, cx);
          cx.notify();
        })),
      )
  }

  fn occupied_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let filtered = self.studio.tracks.occupied_only;
    let tip = if filtered {
      "Show all layer tracks"
    } else {
      "Only show layer tracks with clips in the visible time range"
    };
    let button = icon_button("timeline-occupied-only", Icon::Filter, filtered, tip).on_click(
      cx.listener(move |v, _, w, cx| {
        v.studio.tracks.occupied_only = !filtered;
        v.tape.layers.reveal_track();
        v.focus_player(w, cx);
        cx.notify();
      }),
    );
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("timeline-occupied-only"));
    button
  }

  fn reuse_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    let shown = !self.studio.tracks.hide_reuse;
    let action = if shown { "Hide" } else { "Show" };
    let tip = format!(
      "{action} reused footage on V1    {} occurrences in Edit Index",
      self.reuses().items.len()
    );
    let button = icon_button("timeline-reuse", Icon::Reuse, shown, tip).on_click(cx.listener(
      move |v, _, w, cx| {
        v.studio.tracks.hide_reuse = shown;
        v.focus_player(w, cx);
        cx.notify();
      },
    ));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("timeline-reuse"));
    button
  }

  fn height_slider(&self, track: Track, actual: f32, cx: &Context<Self>) -> Div {
    let (id, label, requested) = match track {
      Track::Video => ("video-height", "Video", self.studio.tracks.video_height),
      Track::Audio => ("audio-height", "Audio", self.studio.tracks.audio_height),
    };
    let auto = requested == 0;
    let fraction = track.fraction(if auto { actual } else { f32::from(requested) });
    let value = if auto {
      "Auto".to_owned()
    } else {
      format!("{actual:.0} px")
    };
    let tip = if !auto && actual < f32::from(requested) {
      format!(
        "{label} height limited to {actual:.0} px in this window. Preferred height {requested} px"
      )
    } else {
      format!("{label} track height. Double-click for automatic sizing")
    };
    let slider = self.slider(
      Slider::Height(track),
      id,
      fraction,
      format!("{label} track height {value}"),
      tip,
      cx,
    );
    div()
      .flex()
      .items_center()
      .gap_3()
      .flex_1()
      .max_w(px(275.))
      .child(div().pl_1().text_color(rgb(MUTED)).child(label))
      .child(slider)
      .child(timecode(value).w(px(49.)).text_size(px(11.)))
  }

  pub(in crate::review::tape) fn zoom_slider(&self, value: &str, cx: &Context<Self>) -> Div {
    let viewport = self.tape.viewport;
    div()
      .w(px(102.))
      .px_2()
      .flex()
      .flex_none()
      .items_center()
      .child(self.slider(
        Slider::Zoom,
        "timeline-zoom",
        viewport.zoom_fraction(),
        format!("Timeline zoom {value}"),
        format!(
          "Timeline zoom {value}  ·  {} visible. Double-click to fit",
          format_time(viewport.span())
        ),
        cx,
      ))
  }
}
