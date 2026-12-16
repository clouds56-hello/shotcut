mod gestures;
pub(super) use gestures::Ruler;
mod source;
use super::*;
use crate::thumbnails::CLIP_THUMBNAILS;
use std::{cell::Cell, rc::Rc};

// A photograph has one frame, even when its placement has two edit edges.
// V1 puts the hold and type in its name bar, clear of the fade envelope.
pub(super) fn still_strip(
  poster: Option<std::sync::Arc<gpui::RenderImage>>,
  width: f32,
  height: f32,
  on_source_tape: bool,
) -> Div {
  let frame_width = (height * 16. / 9.).min(width);
  let room = width - frame_width;
  div()
    .flex()
    .items_center()
    .gap(px(7.))
    .when(!on_source_tape, |strip| strip.justify_center())
    .w(px(width))
    .h(px(height))
    .overflow_hidden()
    .child(
      div()
        .flex_none()
        .h_full()
        .w(px(frame_width))
        .bg(rgb(BASE))
        .when_some(poster, |tile, frame| tile.child(fitted_frame(frame))),
    )
    .when(on_source_tape && room >= 27., |strip| {
      strip.child(Icon::Image.glyph(0xb3cfe8).size(px(13.)).flex_none())
    })
    .when(on_source_tape && room >= 92., |strip| {
      strip.child(
        div()
          .text_size(px(11.))
          .text_color(rgb(TEXT))
          .child("Still image"),
      )
    })
}

#[derive(Clone, Copy)]
pub(super) struct Span {
  pub(super) start: u64,
  pub(super) end: u64,
}

impl Span {
  fn duration(self) -> u64 {
    self.end - self.start
  }

  pub(super) fn scrub_time(self, bounds: Bounds<Pixels>, x: Pixels) -> Option<u64> {
    if bounds.size.width <= px(0.) || self.end <= self.start {
      return None;
    }
    let fraction = ((x - bounds.left()) / bounds.size.width).clamp(0., 1.);
    Some(self.start + (f64::from(fraction) * self.duration() as f64).round() as u64)
  }

  pub(super) fn fraction(self, time: u64) -> f32 {
    (time.clamp(self.start, self.end) - self.start) as f32 / self.duration() as f32
  }

  pub(super) fn sample(self, index: usize, count: usize) -> u64 {
    let offset = u128::from(self.duration()) * (2 * index + 1) as u128 / (2 * count) as u128;
    self.start + offset as u64
  }
}

impl Review {
  fn span(&self, clip: &Clip) -> Span {
    if self.snapshot.ready {
      Span {
        start: self.snapshot.start_ms,
        end: self.snapshot.end_ms,
      }
    } else {
      Span {
        start: clip.start_ms,
        end: clip.end_ms,
      }
    }
  }

  pub(super) fn source_position(&self, clip: &Clip) -> u64 {
    let span = self.span(clip);
    self
      .scrub
      .as_ref()
      .map_or_else(
        || {
          self
            .tape
            .requested_time()
            .unwrap_or(self.snapshot.source_ms)
        },
        |scrub| scrub.source_ms,
      )
      .clamp(span.start, span.end)
  }

  pub(super) fn source_wave_height(&self, height: Pixels) -> f32 {
    if self.waveforms.hidden || (!self.files.active() && self.source_dir.is_none()) {
      0.
    } else if height < px(650.) {
      20.
    } else {
      38.
    }
  }

  pub(super) fn timeline(
    &self,
    clip: &Clip,
    width: Pixels,
    height: Pixels,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> Div {
    let span = self.span(clip);
    let elapsed = self.source_position(clip) - span.start;
    let compact = height < px(650.);
    let strip_height = if compact { 38. } else { 60. };
    let still = clip.image_sha256.is_some();
    let wave_height = if still {
      0.
    } else {
      self.source_wave_height(height)
    };
    let track_width = f32::from(width) - 36.;
    let count = match self.media {
      MediaState::Loaded { aspect_ratio } => (track_width / (strip_height * aspect_ratio))
        .round()
        .clamp(4., CLIP_THUMBNAILS as f32) as usize,
      _ => 0,
    };
    let source = self.source_dir.as_deref().filter(|_| self.snapshot.ready);
    let frames = if still {
      let poster = self.thumbnails.get(source, clip, window, cx);
      vec![still_strip(poster, track_width, strip_height, true).bg(rgb(RAISED))]
    } else {
      self
        .thumbnails
        .strip(
          source,
          clip,
          count,
          |index| span.sample(index, count),
          window,
          cx,
        )
        .into_iter()
        .map(|image| {
          div()
            .flex_1()
            .h_full()
            .min_w(px(0.))
            .overflow_hidden()
            .bg(rgb(RAISED))
            .when_some(image, |cell, frame| cell.child(fitted_frame(frame)))
        })
        .collect::<Vec<_>>()
    };
    let track = self
      .track(
        Some(clip),
        span,
        track_width,
        strip_height + wave_height,
        cx,
      )
      .child(
        div()
          .absolute()
          .top(px(31.))
          .left_0()
          .right_0()
          .h(px(strip_height))
          .flex()
          .gap(px(1.))
          .overflow_hidden()
          .children(frames),
      )
      .when(wave_height > 0., |track| {
        track.when_some(self.selected, |track, index| {
          track.child(
            self
              .waveform_lane(index, span.start..span.end, waveforms::Lane::Clip)
              .absolute()
              .left_0()
              .right_0()
              .bottom_0()
              .h(px(wave_height)),
          )
        })
      })
      .children(self.source_selection(span, track_width, cx))
      .children(self.usage_strips(clip, span))
      .when(self.snapshot.ready, |track| {
        track.child(Self::source_playhead(span, span.start + elapsed))
      })
      .children(self.note_markers(false, |time| Some(span.fraction(time)), cx));
    div()
      .flex_none()
      .flex()
      .flex_col()
      .border_t_1()
      .border_color(rgb(0x070809))
      .bg(rgb(PANEL))
      .pb_3()
      .px(px(18.))
      .child(self.source_controls(Some(clip), span, span.start + elapsed, width, cx))
      .child(track)
  }

  pub(super) fn source_playhead(span: Span, at: u64) -> Div {
    div()
      .absolute()
      .left(relative(span.fraction(at)))
      .top(px(1.))
      .bottom_0()
      .ml(px(-1.))
      .w(px(2.))
      .bg(rgb(PLAYHEAD))
      .child(
        div()
          .ml(px(-4.))
          .w(px(10.))
          .h(px(8.))
          .bg(rgb(PLAYHEAD))
          .rounded(px(1.)),
      )
  }

  pub(super) fn track(
    &self,
    clip: Option<&Clip>,
    span: Span,
    width: f32,
    height: f32,
    cx: &mut Context<Self>,
  ) -> Stateful<Div> {
    let step = tick_interval(span.duration(), width);
    let recording_markers = clip.is_none()
      && !self.files.hide_markers
      && self
        .files
        .selected()
        .is_some_and(|file| !file.markers.is_empty());
    // Clips show elapsed time. A zoomed recording keeps the absolute time
    // on its ruler so adjacent pages retain the same tick positions.
    let origin = if clip.is_none() { span.start } else { 0 };
    let first = origin.next_multiple_of(step) - origin;
    let ticks = (first..=span.duration())
      .step_by(step as usize)
      .take(81)
      .map(|offset| {
        let fraction = offset as f32 / span.duration() as f32;
        div()
          .absolute()
          .left(relative(fraction))
          .top(px(3.))
          .h(px(25.))
          .flex()
          .items_end()
          .child(div().h(px(8.)).w(px(1.)).bg(rgb(0x78818b)))
          .when((1. - fraction) * width > 76., |tick| {
            tick.child(
              timecode(format_time(origin + offset))
                .ml(px(3.))
                .mb(px(if recording_markers { 12. } else { 8. }))
                .text_size(px(10.))
                .text_color(rgb(MUTED)),
            )
          })
      });
    let points = clip.map_or(&[][..], |c| c.time_points.as_slice());
    let ranges = points.iter().enumerate().filter_map(|(index, point)| {
      let end = point.end_ms?;
      Some(
        div()
          .absolute()
          .left(relative(span.fraction(point.time_ms)))
          .right(relative(1. - span.fraction(end)))
          .top(px(25.))
          .h(px(3.))
          .bg(rgb(if self.point_index == Some(index) {
            TEXT
          } else {
            ACCENT
          })),
      )
    });
    let markers = points.iter().enumerate().map(|(index, point)| {
      let selected = self.point_index == Some(index);
      div()
        .id(("ruler-marker", index))
        .absolute()
        .left(relative(span.fraction(point.time_ms)))
        .ml(px(-7.))
        .top(px(15.))
        .size(px(14.))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .child(
          div()
            .size(px(9.))
            .rounded(px(2.))
            .bg(rgb(if selected { TEXT } else { ACCENT })),
        )
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            view.set_point(Some(index), window, cx);
          }),
        )
    });
    self
      .source_scrubber(span, height + 32., false, cx)
      .children(ticks)
      .children(ranges)
      .children(markers)
  }

  pub(super) fn source_scrubber(
    &self,
    span: Span,
    height: f32,
    overview: bool,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let detail = self.files.active() && !overview;
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    #[cfg(feature = "visual-tests")]
    let bounds = if detail && self.offscreen {
      self.control.file_ruler.clone()
    } else {
      bounds
    };
    let wheel = bounds.clone();
    let down = bounds.clone();
    let drag = bounds.clone();
    let up = bounds.clone();
    let outside = bounds.clone();
    div()
      .id(if overview {
        "recording-overview"
      } else {
        "player-scrubber"
      })
      .when(detail, |d| {
        Self::ruler_gestures(d, wheel, Ruler::Recording, cx)
      })
      .relative()
      .w_full()
      .h(px(height))
      .when(self.snapshot.ready, |track| track.cursor_pointer())
      .child(
        canvas(
          move |geometry, _, _| bounds.set(Some(geometry)),
          |_, (), _, _| {},
        )
        .absolute()
        .size_full(),
      )
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |view, event: &gpui::MouseDownEvent, window, cx| {
          if let Some(bounds) = down.get() {
            view.start_scrub(span, bounds, event.position.x, window, cx);
          }
        }),
      )
      .on_mouse_move(
        cx.listener(move |view, event: &gpui::MouseMoveEvent, _, cx| {
          if let Some(bounds) = drag.get() {
            view.drag_scrub(bounds, event.position.x, cx);
          }
        }),
      )
      .on_mouse_up(
        MouseButton::Left,
        cx.listener(move |view, event: &gpui::MouseUpEvent, _, cx| {
          if let Some(bounds) = up.get() {
            view.end_scrub(bounds, event.position.x, cx);
          }
        }),
      )
      .on_mouse_up_out(
        MouseButton::Left,
        cx.listener(move |view, event: &gpui::MouseUpEvent, _, cx| {
          if let Some(bounds) = outside.get() {
            view.end_scrub(bounds, event.position.x, cx);
          }
        }),
      )
  }
}

fn tick_interval(duration: u64, width: f32) -> u64 {
  let minimum = duration.div_ceil((width / 96.).floor().max(1.) as u64);
  let base = 10u64.pow(minimum.ilog10());
  [1, 2, 5, 10]
    .into_iter()
    .map(|factor| base.saturating_mul(factor))
    .find(|step| *step >= minimum)
    .unwrap_or(minimum)
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{point, size};
  #[test]
  fn scrubbing_uses_the_displayed_source_span_and_clamps_pointer_overrun() {
    let detail = Span {
      start: 70_865,
      end: 73_165,
    };
    let full = Span {
      start: 24,
      end: 720_024,
    };
    let bounds = Bounds::new(point(px(120.), px(20.)), size(px(800.), px(42.)));
    assert_eq!(detail.scrub_time(bounds, px(50.)), Some(detail.start));
    assert_eq!(detail.scrub_time(bounds, px(520.)), Some(72_015));
    assert_eq!(detail.scrub_time(bounds, px(940.)), Some(detail.end));
    assert_eq!(full.scrub_time(bounds, px(520.)), Some(360_024));
    assert_eq!(full.scrub_time(Bounds::default(), px(120.)), None);
    assert_eq!(detail.sample(1, 3), 72_015);
  }
}
