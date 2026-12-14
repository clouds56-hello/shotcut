use super::*;
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent};
use std::{cell::Cell, rc::Rc};

impl Review {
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
    icon_button(
      "timeline-options",
      Icon::TimelineOptions,
      self.studio.timeline_options,
      "Timeline view options",
    )
    .on_click(cx.listener(|v, _, w, cx| {
      v.set_timeline_options(!v.studio.timeline_options);
      v.focus_player(w, cx);
      cx.notify();
    }))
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
          "Restore automatic track heights and filmstrip",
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
    let slider = self.timeline_slider(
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
      .child(self.timeline_slider(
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

  fn timeline_slider(
    &self,
    slider: Slider,
    id: &'static str,
    fraction: f32,
    label: String,
    tip: String,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let bounds = Rc::new(Cell::new(Option::<Bounds<Pixels>>::None));
    let down = bounds.clone();
    let drag = bounds.clone();
    let release = move |v: &mut Self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>| {
      if v.studio.resizing == Some(slider) {
        v.studio.resizing = None;
        cx.notify();
      }
    };
    div()
      .id(id)
      .role(gpui::Role::Slider)
      .aria_label(label)
      .tooltip(hint(tip))
      .cursor_pointer()
      .relative()
      .flex_1()
      .min_w(px(50.))
      .h(px(24.))
      .child(
        canvas(move |b, _, _| bounds.set(Some(b)), |_, (), _, _| {})
          .absolute()
          .size_full(),
      )
      .child(
        div()
          .absolute()
          .top(px(11.))
          .h(px(3.))
          .w_full()
          .bg(rgb(BORDER))
          .child(div().h_full().w(relative(fraction)).bg(rgb(ACCENT))),
      )
      .child(
        div()
          .absolute()
          .top(px(7.))
          .size(px(11.))
          .rounded_full()
          .left(relative(fraction))
          .ml(px(-5.5))
          .bg(rgb(if self.studio.resizing == Some(slider) {
            ACCENT
          } else {
            TEXT
          })),
      )
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
          let Some(b) = down.get() else { return };
          v.focus_player(w, cx);
          let reset = e.click_count == 2;
          v.studio.resizing = (!reset).then_some(slider);
          v.adjust_slider(slider, (!reset).then_some((b, e.position.x)), w, cx);
        }),
      )
      .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, w, cx| {
        if v.studio.resizing == Some(slider)
          && e.pressed_button == Some(MouseButton::Left)
          && let Some(b) = drag.get()
        {
          v.adjust_slider(slider, Some((b, e.position.x)), w, cx);
        }
      }))
      .on_mouse_up(MouseButton::Left, cx.listener(release))
      .on_mouse_up_out(MouseButton::Left, cx.listener(release))
  }

  fn adjust_slider(
    &mut self,
    slider: Slider,
    drag: Option<(Bounds<Pixels>, Pixels)>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let position = drag.map(|(b, x)| (x - b.left()) / b.size.width.max(px(1.)));
    match slider {
      Slider::Height(track) => {
        let value = position.map_or(0, |fraction| track.at(fraction));
        match track {
          Track::Video => self.studio.tracks.video_height = value,
          Track::Audio => self.studio.tracks.audio_height = value,
        }
        cx.notify();
      }
      Slider::Zoom => {
        let zoom = position.map_or(Zoom::Fit, |fraction| {
          Zoom::Span(self.tape.viewport.span_at(fraction))
        });
        self.zoom_tape(zoom, window, cx);
      }
    }
    cx.stop_propagation();
  }
}
