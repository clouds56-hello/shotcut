use super::*;
use std::{cell::Cell, rc::Rc};

// The red line is the source audition cursor. A thin bar across the top
// marks the part used on A2, independently of the current timeline zoom.
fn used_range(usage: &music::SourceUse, duration: u64, tape_ms: u64) -> impl IntoElement {
  let range = usage.source_range_ms.clone();
  let at = usage
    .start_ms
    .checked_neg()
    .and_then(|offset| tape_ms.checked_add_signed(offset));
  canvas(
    |_, _, _| (),
    move |bounds, _, window, _| {
      let Some(range) = range.as_ref() else {
        window.paint_quad(gpui::fill(bounds, gpui::rgba(0x09081199)));
        return;
      };
      let x =
        |ms: u64| bounds.left() + bounds.size.width * (ms.min(duration) as f32 / duration as f32);
      let left = x(range.start);
      let right = x(range.end);
      let top = bounds.top();
      let shade = |a, b| {
        gpui::fill(
          Bounds::from_corners(gpui::point(a, top), gpui::point(b, bounds.bottom())),
          gpui::rgba(0x09081199),
        )
      };
      window.paint_quad(shade(bounds.left(), left));
      window.paint_quad(shade(right, bounds.right()));
      let bar = |a, b, height| {
        gpui::fill(
          Bounds::from_corners(gpui::point(a, top), gpui::point(b, top + px(height))),
          rgb(ACCENT),
        )
      };
      window.paint_quad(bar(left, right, 2.));
      window.paint_quad(bar(left, left + px(2.), 9.));
      window.paint_quad(bar(right - px(2.), right, 9.));
      if let Some(ms) = at.filter(|t| range.contains(t)) {
        for row in 0..5 {
          let half = px(5. - row as f32);
          window.paint_quad(bar(x(ms) - half, x(ms) + half, 3. + row as f32));
        }
      }
    },
  )
  .absolute()
  .size_full()
}

impl Review {
  pub(super) fn sound_preview(
    &self,
    track: &music::Analysis,
    width: Pixels,
    cx: &Context<Self>,
  ) -> Div {
    let duration = track.duration_ms;
    let usage = self.selected_music_use();
    let playing = self.assets.audition.started.is_some();
    let time = self.assets.audition.time(duration);
    let fraction = time as f32 / duration as f32;
    let compact = width < px(330.);
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let paint = bounds.clone();
    let seek = move |v: &mut Review, x: Pixels, w: &mut Window, cx: &mut Context<Review>| {
      if let Some(b) = bounds.get() {
        let fraction = ((x - b.left()) / b.size.width).clamp(0., 1.);
        let position_ms = ((duration as f64 * f64::from(fraction)) as u64).min(duration - 1);
        v.run_input(Request::Seek { position_ms }, w, cx);
      }
    };
    let down = seek.clone();
    let release =
      |v: &mut Review, _: &gpui::MouseUpEvent, _: &mut Window, _: &mut Context<Review>| {
        v.assets.audition.scrubbing = false;
      };
    let wave = waveforms::music_wave(track.peaks.clone(), 0..duration)
      .id("asset-wave")
      .role(gpui::Role::Slider)
      .aria_label("Seek within audio")
      .tooltip(hint("Drag to seek    ←/→ 100 ms · Shift for 10 ms"))
      .cursor_pointer()
      .w_full()
      .h(px(116.))
      .min_h(px(16.))
      .rounded_sm()
      .child(
        canvas(move |b, _, _| paint.set(Some(b)), |_, (), _, _| {})
          .absolute()
          .size_full(),
      )
      .when_some(usage.as_ref(), |wave, usage| {
        wave.child(used_range(usage, duration, self.tape_position()))
      })
      .child(
        div()
          .absolute()
          .left(relative(fraction))
          .ml(px(-1.))
          .w(px(2.))
          .h_full()
          .bg(rgb(PLAYHEAD)),
      )
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &gpui::MouseDownEvent, w, cx| {
          v.assets.stop();
          v.assets.audition.scrubbing = true;
          down(v, e.position.x, w, cx);
          cx.stop_propagation();
        }),
      )
      .on_mouse_move(cx.listener(move |v, e: &gpui::MouseMoveEvent, w, cx| {
        if v.assets.audition.scrubbing && e.pressed_button == Some(MouseButton::Left) {
          seek(v, e.position.x, w, cx);
        }
      }))
      .on_mouse_up(MouseButton::Left, cx.listener(release))
      .on_mouse_up_out(MouseButton::Left, cx.listener(release));
    #[cfg(feature = "visual-tests")]
    let wave = wave.child(self.measure_monitor("asset-wave"));
    let stamp = |ms| timecode(format_time(ms)).text_size(px(if compact { 10. } else { 12. }));
    div()
      .size_full()
      .flex()
      .flex_col()
      .justify_center()
      .px(px(if compact { 8. } else { 16. }))
      .py_1()
      .gap_1()
      .when_some(usage, |viewer, usage| {
        let text = usage.source_range_ms.map_or_else(
          || "Outside edit".to_string(),
          |r| format!("{} – {}", format_time(r.start), format_time(r.end)),
        );
        viewer.child(
          div()
            .flex()
            .items_center()
            .gap_2()
            .flex_none()
            .text_size(px(11.))
            .text_color(rgb(ACCENT))
            .child("A2")
            .child(timecode(text).truncate().text_size(px(10.))),
        )
      })
      .child(wave)
      .child(
        div()
          .flex()
          .flex_none()
          .gap_1()
          .items_center()
          .child(
            action(
              self,
              "asset-play",
              if playing { Icon::Pause } else { Icon::Play },
              if playing {
                "Pause audio    Space"
              } else {
                "Play audio    Space"
              },
              playing,
            )
            .on_click(cx.listener(|v, _, w, cx| v.toggle_input_audio(w, cx))),
          )
          .child(stamp(time).text_color(rgb(PURPLE)))
          .child(div().text_color(rgb(MUTED)).child("/"))
          .child(stamp(duration).text_color(rgb(MUTED)))
          .child(div().flex_1())
          .child(
            action(
              self,
              "asset-mute",
              if self.muted {
                Icon::Muted
              } else {
                Icon::Volume
              },
              "Toggle master mute",
              self.muted,
            )
            .on_click(cx.listener(|v, _, w, cx| v.toggle_mute(w, cx))),
          ),
      )
  }

  pub(in crate::review) fn toggle_input_audio(&mut self, w: &mut Window, cx: &mut Context<Self>) {
    if self.assets.audio().is_some() {
      self.run_input(
        if self.assets.audition.started.is_some() {
          Request::Pause {}
        } else {
          Request::Play {}
        },
        w,
        cx,
      );
    }
  }

  pub(super) fn music_placement(
    &self,
    row: Div,
    asset_id: String,
    width: Pixels,
    cx: &Context<Self>,
  ) -> Div {
    let usage = self.selected_music_use();
    let reposition = usage.is_some();
    let level = usage.as_ref().map_or(music::DEFAULT_LEVEL, |u| u.level);
    let label = if reposition {
      "Move A2"
    } else if self.music.attached() {
      "Replace A2"
    } else {
      "Add to A2"
    };
    let offset = self.aligned_music_start(None, reposition).map(|offset| {
      if reposition {
        offset.saturating_sub(self.music.at_tape_start())
      } else {
        offset
      }
    });
    let apply = |align_playheads: bool| {
      let id = asset_id.clone();
      cx.listener(move |v, _, w, cx| {
        v.run_input(
          Request::SetMusic {
            asset_id: id.clone(),
            start_ms: None,
            align_playheads,
            reposition,
            level: None,
          },
          w,
          cx,
        );
      })
    };
    let align = action(
      self,
      "asset-align",
      Icon::SyncHit,
      match offset {
        Ok(start) => format!(
          "{label} at matching playheads    Start {} · {level}%",
          music::offset_label(start)
        ),
        Err(ref error) => format!("Align playheads    {error}"),
      },
      false,
    )
    .when_some(
      offset.as_ref().ok().filter(|_| width >= px(235.)),
      |b, start| {
        b.w_auto().px_1().gap_1().child(
          timecode(music::offset_label(*start))
            .text_size(px(10.))
            .text_color(rgb(PURPLE)),
        )
      },
    )
    .when_else(
      offset.is_ok(),
      |b| b.on_click(apply(true)),
      |b| b.opacity(0.4).cursor_default(),
    );
    row
      .child(div().flex_none().text_color(rgb(PURPLE)).child(label))
      .child(div().flex_1())
      .when(width >= px(320.), |row| {
        row.child(
          timecode(format!("{level}%"))
            .text_size(px(11.))
            .text_color(rgb(MUTED)),
        )
      })
      .child(align)
      .child(
        action(
          self,
          "asset-music",
          if reposition {
            Icon::Reset
          } else {
            Icon::AddMusic
          },
          if reposition {
            "Place the retained A2 selection at the start and keep the mix".into()
          } else {
            format!("{label} from the beginning    Start 0 ms · {level}%")
          },
          !reposition,
        )
        .when_else(
          usage.is_some_and(|u| u.start_ms == self.music.at_tape_start()),
          |button| button.opacity(0.4).cursor_default(),
          |button| button.on_click(apply(false)),
        ),
      )
  }
}
