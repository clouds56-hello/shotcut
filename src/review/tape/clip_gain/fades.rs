//! A1 fades follow the output boundaries of a placement. The single
//! waveform lane changes rows at the midpoint of a dissolve, so a grip
//! hidden by that overlap is parked on the shared edge of the two cells.
use super::*;
use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) struct Movement {
  pub edge: FadeEdge,
  pub curve: Option<waveforms::CurveDrag>,
  span: FadeEnvelope,
  playhead: u64,
  ms_per_pixel: f64,
  snapped: bool,
}

impl Movement {
  pub(super) fn update(&mut self, original: ClipAudio, delta: f32, free: bool) -> ClipAudio {
    if let Some(curve) = self.curve {
      let mut preview = original;
      Field::midpoint(self.edge).set(&mut preview, f64::from(curve.update(delta, free).percent()));
      return preview;
    }
    let dx = delta;
    self.snapped = false;
    if dx.abs() < 1. {
      return original;
    }
    let (lo, hi) = self.span.limits(self.edge);
    // A grip parked at the dissolve midpoint is displaced visually.
    // Apply the pointer delta to the actual fade, even inside the overlap.
    let anchor = self.span.time(self.edge);
    let mut time = (anchor as f64 + f64::from(dx) * self.ms_per_pixel)
      .round()
      .clamp(lo as f64, hi as f64) as u64;
    let near = (self.ms_per_pixel * 6.).min(350.);
    if !free
      && (lo..=hi).contains(&self.playhead)
      && time.abs_diff(self.playhead) as f64 <= near
      && time > lo
      && time < hi
    {
      time = self.playhead;
      self.snapped = true;
    }
    let ms = self
      .span
      .duration_at(self.edge, time)
      .expect("Clamped fade position");
    original.with_fade(self.span, self.edge, ms)
  }
}

impl Drag {
  fn fade(self) -> Option<(Movement, FadeEnvelope)> {
    let Control::Fade(m) = self.control else {
      return None;
    };
    Some((m, self.preview.envelope(m.span.start_ms, m.span.end_ms)))
  }

  pub(super) fn fade_state(self) -> Option<Value> {
    let (m, span) = self.fade()?;
    let time = if m.curve.is_some() {
      span.midpoint(m.edge).round() as u64
    } else {
      span.time(m.edge)
    };
    Some(
      json!({"edge":m.edge,"tape_ms":time,"duration_ms":span.duration(m.edge),
      "midpoint_pct":span.curve(m.edge),"snapped_to_playhead":m.snapped}),
    )
  }
}

impl Review {
  pub(in crate::review::tape) fn fade_guide(&self, width: f32, bottom: f32) -> Option<Div> {
    let (m, span) = self.tape.gain_drag?.fade()?;
    if m.curve.is_some() {
      let time = span.midpoint(m.edge).round() as u64;
      let x = self.projected_viewport().fraction(time) as f32 * width;
      return Some(waveforms::audio_guide(
        m.edge.describe(span.curve(m.edge)),
        x,
        width,
        bottom,
        GOLD,
      ));
    }
    let time = span.time(m.edge);
    let x = self.projected_viewport().fraction(time) as f32 * width;
    let prefix = if m.snapped { "Playhead " } else { "" };
    let label = format!(
      "{}  {} ms  →  {prefix}{}",
      Field::fade(m.edge).title(),
      span.duration(m.edge),
      format_time(time)
    );
    Some(waveforms::audio_guide(
      label,
      x,
      width,
      bottom,
      if m.snapped { GOLD } else { ACCENT },
    ))
  }

  fn start_fade(
    &mut self,
    key: usize,
    movement: Movement,
    event: &MouseDownEvent,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.can_edit_clip_gain() {
      return;
    }
    self.select_timeline(cx);
    self.focus_player(w, cx);
    self.pause_for_input(cx);
    self.clear_skim(cx);
    self.tape.hover = None;
    let original = self.tape.recipe.audio(self.shot_id(key));
    if event.click_count == 2 {
      let mut next = original;
      if movement.curve.is_some() {
        Field::midpoint(movement.edge).set(&mut next, 50.);
      } else {
        next = original.with_fade(movement.span, movement.edge, 0);
      }
      self.commit_audio(key, next, cx);
    } else {
      self.tape.gain_drag = Some(Drag {
        key,
        control: Control::Fade(movement),
        origin: if movement.curve.is_some() {
          event.position.y
        } else {
          event.position.x
        },
        original,
        preview: original,
      });
    }
    cx.notify();
  }

  pub(super) fn clip_fade_handles(
    &self,
    key: usize,
    visible: Range<u64>,
    width: f32,
    height: f32,
    cx: &Context<Self>,
  ) -> Vec<Stateful<Div>> {
    let mut grips = Vec::new();
    let active = self
      .tape
      .gain_drag
      .filter(|d| d.key == key)
      .and_then(Drag::fade);
    let enabled = self.can_adjust_audio(key);
    if (!enabled && active.is_none()) || width < 16. || height < 12. || visible.is_empty() {
      return grips;
    }
    let Some(row) = self.tape.map.row(key) else {
      return grips;
    };
    let dominant = self.tape.timing().dominant_range(row);
    let span = self.fade_span(key, self.displayed_audio(key));
    let grip = (width / 2.).min(12.);
    let ms_per_pixel = (visible.end - visible.start) as f64 / f64::from(width);
    let grip_time = |edge| span.time(edge).clamp(dominant.start, dominant.end);
    let x = |edge| {
      ((grip_time(edge).clamp(visible.start, visible.end) - visible.start) as f64 / ms_per_pixel)
        as f32
    };
    // Reserve distinct hit areas even if both fades meet at one sample.
    let split = ((x(FadeEdge::In) + x(FadeEdge::Out)) / 2.).clamp(grip, width - grip);
    for edge in [FadeEdge::In, FadeEdge::Out] {
      if let Some(grip) = waveforms::CurveGrip::new(span, edge, &visible, width, height, 0.) {
        let selected = active.is_some_and(|(m, _)| m.edge == edge && m.curve.is_some());
        let id = Field::midpoint(edge).slider();
        let item = grip
          .element((id, key), self.shot_id(key), selected, enabled)
          .when(enabled, |d| {
            d.on_mouse_down(
              MouseButton::Left,
              cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                let movement = Movement {
                  edge,
                  curve: Some(grip.drag),
                  span,
                  playhead: v.tape_position(),
                  ms_per_pixel,
                  snapped: false,
                };
                v.start_fade(key, movement, e, w, cx);
              }),
            )
          });
        #[cfg(feature = "visual-tests")]
        let item = item.when(self.offscreen && enabled, |d| {
          d.child(self.measure_curve(key, edge))
        });
        grips.push(item);
      }
      if !(visible.start..=visible.end).contains(&grip_time(edge)) {
        continue;
      }
      let selected = active.is_some_and(|(m, _)| m.edge == edge && m.curve.is_none());
      let left = x(edge) - grip / 2.;
      let left = match edge {
        FadeEdge::In => left.clamp(0., split - grip),
        FadeEdge::Out => left.clamp(split, width - grip),
      };
      let field = Field::fade(edge);
      let title = format!(
        "{}  {} ms  ·  {}",
        field.title(),
        span.duration(edge),
        self.shot_id(key)
      );
      let tip =
        format!("{title}\nDrag to adjust · Double-click to reset · Hold ⌥ to ignore the playhead");
      let visible_grip = self.studio.clip_gain || span.duration(edge) > 0 || active.is_some();
      let item = div()
        .id((field.slider(), key))
        .role(gpui::Role::Slider)
        .aria_label(title)
        .aria_description(tip.clone())
        .absolute()
        .top_0()
        .left(px(left))
        .w(px(grip))
        .h(px(11.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(2.))
        .when(!visible_grip, |d| {
          d.opacity(0.).group_hover("a1-clip", |s| s.opacity(1.))
        })
        .child(
          div()
            .size(px(8.))
            .rounded(px(2.))
            .border_1()
            .border_color(rgb(BASE))
            .bg(rgb(if selected { GOLD } else { ACCENT })),
        )
        .when(enabled, |d| {
          d.cursor_col_resize()
            .tooltip(hint(tip))
            .hover(|s| s.bg(gpui::rgba(0xffffff38)))
            .on_mouse_down(
              MouseButton::Left,
              cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                let a = v.tape.recipe.audio(v.shot_id(key));
                let movement = Movement {
                  edge,
                  curve: None,
                  span: v.fade_span(key, a),
                  playhead: v.tape_position(),
                  ms_per_pixel,
                  snapped: false,
                };
                v.start_fade(key, movement, e, w, cx);
              }),
            )
        });
      #[cfg(feature = "visual-tests")]
      let item = item.when(self.offscreen && enabled, |d| {
        d.child(self.measure_fade(key, edge))
      });
      grips.push(item);
    }
    grips
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn clip_fades_move_from_original_snap_optionally_and_stop_at_each_other() {
    let audio = ClipAudio {
      fade_in_ms: 100,
      fade_out_ms: 200,
      balance: 25,
      gain_db: -3.5,
      ..Default::default()
    };
    let mut drag = Movement {
      edge: FadeEdge::In,
      curve: None,
      span: audio.envelope(2000, 3000),
      playhead: 2450,
      ms_per_pixel: 5.,
      snapped: false,
    };
    assert_eq!(drag.update(audio, 0.5, false), audio);
    assert_eq!(drag.update(audio, 65., false).fade_in_ms, 450);
    assert!(drag.snapped);
    assert_eq!(drag.update(audio, 65., true).fade_in_ms, 425);
    assert!(!drag.snapped);
    let until_end = drag.update(audio, 190., false);
    assert_eq!(
      until_end,
      ClipAudio {
        fade_in_ms: 800,
        ..audio
      }
    );
    assert_eq!(
      drag.update(audio, -50., false),
      ClipAudio {
        fade_in_ms: 0,
        ..audio
      }
    );
    drag.edge = FadeEdge::Out;
    assert_eq!(
      drag.update(audio, -500., false),
      ClipAudio {
        fade_out_ms: 900,
        ..audio
      }
    );
    assert_eq!(
      drag.update(audio, 90., false),
      ClipAudio {
        fade_out_ms: 0,
        ..audio
      }
    );
    assert_eq!(drag.update(audio, 0., false), audio);
  }
}
