//! Sequence A2 keeps a draggable name strip separate from waveform scrubbing.
//! Cut comparisons and the source tape continue to use a read-only waveform.
use super::{placement::Target, *};
use gpui::MouseDownEvent;
use std::{cell::Cell, ops::Range, rc::Rc};

const LANE: u32 = 0x191522;

impl Track {
  fn wave(&self, source: Range<u64>) -> Div {
    waveforms::music_wave(self.peaks.clone(), source.clone()).when(self.hits.visible, |wave| {
      wave.child(self.hits.markers(source))
    })
  }
}

impl Music {
  pub(in crate::review) fn lane(&self, viewport: Range<u64>, duration: u64) -> Option<Div> {
    let track = self.track.as_ref()?;
    let ramps = track
      .placement
      .region(duration)
      .filter(|r| r.fade_in_ms > 0 || r.fade_out_ms > 0);
    Some(
      div()
        .relative()
        .overflow_hidden()
        .bg(rgb(0x14101c))
        .when(!track.mix.enabled, |lane| lane.opacity(0.4))
        .when_some(track.placement.slice(viewport), |lane, part| {
          lane.child(
            track
              .wave(part.source)
              .absolute()
              .left(relative(part.left))
              .w(relative(part.width))
              .h_full()
              .when_some(ramps, |wave, r| {
                wave.child(envelope::draw(r, part.tape, 0., true))
              }),
          )
        }),
    )
  }
}

impl Review {
  pub(super) fn displayed_music(&self) -> Option<Placement> {
    let placement = self.music.track.as_ref()?.placement;
    Some(
      self
        .tape
        .music_drag
        .as_ref()
        .map_or(placement, |d| d.preview),
    )
  }

  pub(in crate::review) fn music_clip(
    &self,
    width: f32,
    height: f32,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    cx: &Context<Self>,
  ) -> Div {
    let lane = div().relative().overflow_hidden().bg(rgb(LANE));
    let message = |text: &'static str| {
      div()
        .size_full()
        .flex()
        .items_center()
        .pl_2()
        .text_size(px(10.))
        .text_color(rgb(MUTED))
        .child(text)
    };
    let Some(track) = self.music.track.as_ref() else {
      return lane.child(message("No soundtrack"));
    };
    let view = self.projected_viewport();
    let placement = self.displayed_music().unwrap();
    let Some(part) = placement.slice(view.start()..view.end()) else {
      let text = if placement.slice(0..view.duration()).is_none() {
        "Music outside edit"
      } else if i128::from(placement.retained_start()) >= i128::from(view.end()) {
        "Music starts later"
      } else {
        "Music ended"
      };
      return lane.child(message(text));
    };
    let moving = self.tape.music_drag.is_some();
    let interactive = self.can_move_music();
    let hidden = self.waveforms.hidden;
    let grip_height = if hidden {
      height
    } else if height < 29. {
      7.
    } else {
      14.
    };
    let name = track
      .path
      .file_name()
      .unwrap_or_default()
      .to_string_lossy()
      .into_owned();
    let title = format!("Position music  ·  {name}");
    let tooltip = if interactive {
      format!(
        "{name}\nDrag to move A2. Grab a gold hit to sync it.\nHold ⌥ for free movement. Esc cancels."
      )
    } else {
      format!("{name}  ·  Music position locked")
    };
    let at = |ms: u64| view.fraction(ms) as f32 * width;
    let start = part.tape.start;
    let end = part.tape.end;
    let left = at(start);
    let size = (at(end) - left).max(1.);
    let envelope = envelope::Envelope {
      region: placement
        .region(view.duration())
        .expect("visible music is on the timeline"),
      visible: start..end,
      height,
      width: size,
      top: if hidden {
        0.
      } else {
        grip_height.min((height - 14.).max(0.))
      },
    };
    let move_bounds = bounds.clone();
    let header = div()
      .id("music-move")
      .role(gpui::Role::Slider)
      .aria_label(title)
      .aria_description(tooltip.clone())
      .absolute()
      .top_0()
      .w_full()
      .h(px(grip_height))
      .overflow_hidden()
      .bg(rgb(if moving {
        0x73599a
      } else if interactive {
        0x584571
      } else {
        0x413653
      }))
      .flex()
      .items_center()
      .gap(px(4.))
      .px(px(if hidden { 12. } else { 4. }))
      .when(grip_height > 8., |header| {
        header
          .when(interactive || moving, |bar| {
            bar.child(Icon::GripVertical.glyph(LILAC).size(px(13.)).flex_none())
          })
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .truncate()
              .text_size(px(10.))
              .text_color(rgb(TEXT))
              .child(name),
          )
          .when(size >= 185., |bar| {
            bar.child(
              div()
                .text_color(rgb(LILAC))
                .text_size(px(10.))
                .child(format!("{}%", track.mix.level)),
            )
          })
      })
      .when(grip_height <= 8., |bar| {
        bar.child(div().w(px(21.)).h(px(2.)).rounded(px(1.)).bg(rgb(LILAC)))
      })
      .when(!moving, |bar| bar.tooltip(hint(tooltip)))
      .when(interactive, |bar| {
        bar
          .cursor_grab()
          .hover(|style| style.bg(rgb(0x70588c)))
          .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, e: &MouseDownEvent, w, cx| {
              cx.stop_propagation();
              if let Some(rect) = move_bounds.get() {
                v.begin_music_drag(None, rect, e, w, cx);
              }
            }),
          )
      });
    #[cfg(feature = "visual-tests")]
    let header = header.when(self.offscreen && interactive, |bar| {
      bar.child(self.measure_monitor("music-move"))
    });
    let clip = div()
      .absolute()
      .h_full()
      .left(px(left))
      .w(px(size))
      .overflow_hidden()
      .when(!track.mix.enabled && !moving, |clip| clip.opacity(0.52))
      .child(header)
      .when(!hidden, |clip| {
        clip
          .child(
            waveforms::music_wave(track.peaks.clone(), part.source.clone())
              .absolute()
              .top(px(grip_height))
              .bottom_0()
              .w_full(),
          )
          .when(track.hits.visible, |clip| {
            // Keep the gold handles in the draggable strip and leave the
            // waveform below available for ordinary timeline scrubbing.
            clip.child(
              div()
                .absolute()
                .top(px(grip_height - 4.))
                .bottom_0()
                .w_full()
                .child(track.hits.markers(part.source.clone())),
            )
          })
      })
      .when(
        envelope.region.fade_in_ms > 0 || envelope.region.fade_out_ms > 0,
        |clip| {
          clip.child(envelope::draw(
            envelope.region,
            part.tape,
            envelope.top,
            !hidden,
          ))
        },
      )
      .children(envelope.controls(self, bounds, cx));
    let edge = |x| {
      div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(x))
        .w(px(1.))
        .bg(rgb(LILAC))
    };
    lane
      .child(clip)
      .when(start == envelope.region.tape_in_ms, |lane| {
        lane.child(edge(left))
      })
      .when(end == envelope.region.tape_out_ms, |lane| {
        lane.child(edge(left + size - 1.))
      })
  }

  pub(in crate::review) fn music_guide(&self, width: f32, height: f32) -> Option<Div> {
    let drag = self.tape.music_drag.as_ref()?;
    let plan = drag.plan;
    let view = self.projected_viewport();
    let x = view.fraction(plan.tape_ms) as f32 * width;
    let color = if plan.target == Target::Position {
      LILAC
    } else {
      GOLD
    };
    let cue = if let Some(handle) = drag.handle {
      handle.display(drag.preview.region(view.duration())?)
    } else {
      plan
        .hit
        .map_or_else(|| format_time(plan.source_ms), |n| format!("Hit {n}"))
    };
    let label = match plan.target {
      Target::Position => "",
      Target::Playhead => "Playhead ",
      Target::Cut => "Cut ",
      Target::Start => "Start ",
      Target::End => "End ",
    };
    let text = format!("{cue}  →  {label}{}", format_time(plan.tape_ms));
    let size = (text.len() as f32 * 6.5 + 16.).min(width);
    let left = if x + 5. + size <= width {
      x + 5.
    } else {
      (x - size - 5.).max(0.)
    };
    Some(
      div()
        .absolute()
        .inset_0()
        .child(
          div()
            .absolute()
            .left(px(x.clamp(0., width - 1.)))
            .w(px(1.))
            .top_0()
            .bottom_0()
            .bg(rgb(color)),
        )
        .child(
          div()
            .absolute()
            .bottom(px(height + 3.))
            .left(px(left))
            .h(px(19.))
            .max_w(px(size))
            .px_2()
            .rounded(px(3.))
            .bg(rgb(BASE))
            .flex()
            .items_center()
            .text_color(rgb(color))
            .text_size(px(11.))
            .child(text),
        ),
    )
  }
}
