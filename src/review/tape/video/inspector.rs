use super::*;
mod entry;
pub(in crate::review) use entry::Entry;
use gpui::{PathBuilder, point, rgba};

impl Field {
  fn unit(self) -> &'static str {
    if self == Self::OpacityPct { "%" } else { "ms" }
  }
  fn reset_id(self) -> &'static str {
    match self {
      Self::OpacityPct => "reset-video-opacity",
      Self::FadeInMs => "reset-video-fade-in",
      Self::FadeOutMs => "reset-video-fade-out",
    }
  }
}

fn graph(video: ClipVideo, span: FadeEnvelope, time: u64) -> Div {
  let width = (span.end_ms - span.start_ms).max(1) as f64;
  let fraction = |ms: u64| ((ms.saturating_sub(span.start_ms)) as f64 / width).clamp(0., 1.) as f32;
  // Sample the exact rendered envelope, including fades shorter than one frame.
  let (first, last) = ClipVideo::black_frames(span);
  let end = span.end_ms.saturating_sub(1).max(span.start_ms);
  let mut knots = [
    span.start_ms,
    first,
    first.saturating_add(1),
    span.time(FadeEdge::In),
    span.time(FadeEdge::Out),
    last.saturating_sub(1),
    last,
    span.end_ms,
  ];
  knots.sort_unstable();
  let curve = knots.map(|t| {
    let value = video.opacity(span, t.clamp(span.start_ms, end)) as f32;
    (fraction(t), value)
  });
  let now = fraction(time);
  let opacity = video.opacity(span, time) as f32;
  div()
    .relative()
    .mx_3()
    .my_1()
    .h(px(53.))
    .bg(rgb(BASE))
    .rounded(px(3.))
    .child(
      canvas(
        |_, _, _| (),
        move |b, (), w, _| {
          let p = |x: f32, y: f32| {
            point(
              b.left() + b.size.width * x,
              b.bottom() - px(4.) - (b.size.height - px(8.)) * y,
            )
          };
          let points = curve.map(|(x, y)| p(x, y));
          let mut area = PathBuilder::fill();
          area.move_to(p(0., 0.));
          let mut line = PathBuilder::stroke(px(1.5));
          line.move_to(points[0]);
          for v in points {
            area.line_to(v);
            line.line_to(v);
          }
          area.line_to(p(1., 0.));
          area.close();
          if let Ok(path) = area.build() {
            w.paint_path(path, rgba(0x71bfff35));
          }
          if let Ok(path) = line.build() {
            w.paint_path(path, rgb(VIDEO));
          }
        },
      )
      .absolute()
      .inset_0(),
    )
    .child(
      div()
        .absolute()
        .left(relative(now))
        .top_0()
        .bottom_0()
        .w(px(1.))
        .bg(rgb(PLAYHEAD)),
    )
    .child(
      div()
        .absolute()
        .left(relative(now))
        .ml(px(-3.))
        .bottom(px(45. * opacity + 1.))
        .size(px(7.))
        .rounded_full()
        .bg(rgb(TEXT)),
    )
}

impl Review {
  pub(in crate::review) fn clip_video_inspector(
    &self,
    scroll: gpui::ScrollHandle,
    cx: &Context<Self>,
  ) -> Div {
    let panel = div()
      .relative()
      .flex()
      .flex_col()
      .flex_none()
      .text_size(px(12.));
    let Some(key) = self.video_key() else {
      return panel;
    };
    let video = self.displayed_video(key);
    let span = self.video_span(key, video);
    let time = self.tape_position().min(span.end_ms.saturating_sub(1));
    let level = video.opacity(span, time) * 100.;
    let short = scroll.bounds().size.height < px(208.);
    let active = self.proposed_video().is_some_and(|(k, _)| k == key);
    panel
      .child(
        canvas(
          |_, _, _| (),
          move |_, (), window, _| {
            if short != (scroll.bounds().size.height < px(208.)) {
              window.on_next_frame(|window, _| window.refresh());
            }
          },
        )
        .absolute()
        .size_full(),
      )
      .child(
        div()
          .px_2()
          .h(px(28.))
          .flex()
          .gap_1()
          .items_center()
          .border_b_1()
          .border_color(rgb(BASE))
          .child(div().text_color(rgb(VIDEO)).child("V1"))
          .child(div().text_color(rgb(MUTED)).flex_1().child("At playhead"))
          .child(timecode(format!("{level:.1}%")).text_color(rgb(if active {
            GOLD
          } else {
            VIDEO
          })))
          .child(self.video_reset(key, None, cx)),
      )
      .when(!short, |p| p.child(graph(video, span, time)))
      .children(
        [Field::OpacityPct, Field::FadeInMs, Field::FadeOutMs].map(|field| {
          div()
            .border_b_1()
            .border_color(rgb(BASE))
            .px_2()
            .child(
              div()
                .flex()
                .gap_1()
                .items_center()
                .h(px(if short { 26. } else { 31. }))
                .child(div().pl_1().flex_1().child(field.label()))
                .when_some(field.edge(), |d, edge| {
                  d.child(self.video_at_playhead(key, edge, cx))
                })
                .child(
                  div()
                    .text_color(rgb(MUTED))
                    .text_size(px(11.))
                    .child(field.unit()),
                )
                .child(self.video_number(key, field, video, cx))
                .child(self.video_reset(key, Some(field), cx)),
            )
            .when(field == Field::OpacityPct, |d| {
              d.child(div().px_2().child(self.opacity_slider(key, video, cx)))
            })
        }),
      )
  }

  fn video_reset(&self, key: usize, field: Option<Field>, cx: &Context<Self>) -> Stateful<Div> {
    let (id, tip) = field.map_or_else(
      || ("reset-video", "Reset clip opacity and fades".into()),
      |f| (f.reset_id(), format!("Reset {}", f.label().to_lowercase())),
    );
    let original = self.tape.recipe.video(self.shot_id(key));
    let next = field.map_or_else(ClipVideo::default, |f| {
      f.reset(original, self.video_span(key, original))
    });
    let button = icon_button(id, Icon::Reset, false, tip)
      .relative()
      .size(px(22.));
    if !self.can_edit_video() || original == next {
      return button.opacity(0.35).cursor_default();
    }
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
    button.on_click(cx.listener(move |v, _, w, cx| {
      if v.video_key() == Some(key) && v.tape.recipe.video(v.shot_id(key)) == original {
        v.focus_player(w, cx);
        v.pause_for_input(cx);
        v.commit_video(key, next, cx);
      }
    }))
  }

  fn video_at_playhead(&self, key: usize, edge: FadeEdge, cx: &Context<Self>) -> Stateful<Div> {
    let (id, icon, label) = match edge {
      FadeEdge::In => (
        "video-fade-in-here",
        Icon::PlayheadRight,
        "Fade picture in to playhead",
      ),
      FadeEdge::Out => (
        "video-fade-out-here",
        Icon::PlayheadLeft,
        "Fade picture out from playhead",
      ),
    };
    let original = self.tape.recipe.video(self.shot_id(key));
    let span = self.video_span(key, original);
    let ms = span.duration_at(edge, self.tape_position());
    let tip = ms.map_or_else(
      || format!("{label}    Move outside the opposite fade"),
      |n| format!("{label}    {n} ms"),
    );
    let button = icon_button(id, icon, false, tip).relative().size(px(22.));
    if !self.can_edit_video() || ms.is_none_or(|n| n == span.duration(edge)) {
      return button.opacity(0.35).cursor_default();
    }
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| b.child(self.measure_monitor(id)));
    button.on_click(cx.listener(move |v,_,w,cx|{
      if v.video_key()!=Some(key) || !v.can_edit_video() {return;}
      v.focus_player(w,cx);
      v.pause_for_input(cx);
      let command = json!({"op":"shot","action":"fade_to_playhead","track":"v1","edge":edge,"shot_id":v.shot_id(key)});
      match v.agent_effects(None,command,cx) {
        Ok(_) => v.flush_history(cx),
        Err(e) => v.status = Some(e),
      }
      cx.notify();
    }))
  }

  fn opacity_slider(&self, key: usize, video: ClipVideo, cx: &Context<Self>) -> Stateful<Div> {
    let field = Field::OpacityPct;
    let held = self.tape.video_drag.is_some_and(|d| d.field == field);
    let (rail, bounds) = self.clip_slider(
      field.control(),
      format!("Opacity  {}%", video.opacity_pct),
      f32::from(video.opacity_pct) / 100.,
      0.,
      held,
    );
    if !self.can_edit_video() {
      return rail.when(!held, |d| d.opacity(0.55));
    }
    rail
      .cursor_col_resize()
      .tooltip(hint("Clip opacity    Double-click to reset"))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
          let Some(b) = bounds.get() else { return };
          if v.video_key() != Some(key) {
            return;
          }
          cx.stop_propagation();
          v.start_video_drag(
            key,
            field,
            (b.left(), 100. / f64::from(f32::from(b.size.width).max(1.))),
            e,
            w,
            cx,
          );
        }),
      )
  }
}
