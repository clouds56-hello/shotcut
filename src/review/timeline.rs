use super::marks::Mark;
use super::*;
use crate::thumbnails::CLIP_THUMBNAILS;
use gpui::{ObjectFit, img};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy)]
pub(super) struct Span {
  pub(super) start: u64,
  pub(super) end: u64,
}

impl Span {
  fn duration(self) -> u64 {
    self.end - self.start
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
    let selection = self.selection();
    let compact = height < px(650.);
    let strip_height = if compact { 38. } else { 60. };
    let wave_height = if self.waveforms.hidden || self.source_dir.is_none() {
      0.
    } else if compact {
      20.
    } else {
      38.
    };
    let track_width = f32::from(width) - 36.;
    let count = match self.media {
      MediaState::Loaded { aspect_ratio } => (track_width / (strip_height * aspect_ratio))
        .round()
        .clamp(4., CLIP_THUMBNAILS as f32) as usize,
      _ => 0,
    };
    let frames = self
      .thumbnails
      .strip(
        self.source_dir.as_deref().filter(|_| self.snapshot.ready),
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
          .when_some(image, |cell, frame| {
            cell.child(
              img(frame)
                .size_full()
                .aspect_ratio(track_width / count as f32 / strip_height)
                .object_fit(ObjectFit::Contain),
            )
          })
      })
      .collect::<Vec<_>>();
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
      .when_some(selection.clone(), |track, range| {
        let left = relative(span.fraction(range.start));
        let right = relative(1. - span.fraction(range.end));
        let shade = || {
          div()
            .absolute()
            .top(px(31.))
            .bottom_0()
            .bg(gpui::rgba(0x080a0dc0))
        };
        track
          .child(shade().left_0().w(left))
          .child(shade().right_0().w(right))
          .child(
            div()
              .absolute()
              .left(left)
              .right(right)
              .top(px(29.))
              .bottom_0()
              .border_2()
              .border_color(rgb(ACCENT)),
          )
      })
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
      .child(
        div()
          .flex()
          .gap_2()
          .items_center()
          .h(px(40.))
          .map(|bar| {
            if let Some(range) = selection.as_ref() {
              let interval = format!("{} – {}", format_time(range.start), format_time(range.end));
              let duration = format_time(range.end - range.start);
              if width < px(590.) {
                return bar.child(
                  div()
                    .id("marked-duration")
                    .tooltip(hint(interval))
                    .child(timecode(format!("Marked  {duration}")).text_color(rgb(ACCENT))),
                );
              }
              bar
                .child(timecode(interval).text_color(rgb(ACCENT)))
                .child(timecode(duration).text_color(rgb(MUTED)))
            } else {
              bar
                .child(timecode(format_time(elapsed)).text_color(rgb(ACCENT)))
                .when(width >= px(610.), |bar| {
                  bar.child(
                    timecode(format!("/ {}", format_time(span.duration()))).text_color(rgb(MUTED)),
                  )
                })
            }
          })
          .child(
            div()
              .flex_1()
              .min_w(px(0.))
              .truncate()
              .text_color(rgb(MUTED))
              .when_some(self.status.as_ref(), |message, text| {
                message.child(text.clone())
              }),
          )
          .when(
            (!clip.time_points.is_empty() || self.tape.has_markers())
              && width >= px(710.)
              && selection.is_none(),
            |bar| {
              bar
                .child(
                  icon_button(
                    "marker-back",
                    Icon::MarkerBack,
                    false,
                    "Previous marker    ⇧↑",
                  )
                  .on_click(cx.listener(|view, _, window, cx| view.jump_marker(false, window, cx))),
                )
                .child(
                  icon_button("marker-next", Icon::MarkerNext, false, "Next marker    ⇧↓")
                    .on_click(
                      cx.listener(|view, _, window, cx| view.jump_marker(true, window, cx)),
                    ),
                )
            },
          )
          .children(self.match_timeline_button(clip, cx))
          .when(self.snapshot.ready, |bar| {
            bar
              .child(
                icon_button(
                  "mark-in",
                  Icon::MarkIn,
                  self.marks.start.is_some(),
                  "Mark in    I",
                )
                .on_click(cx.listener(|view, _, window, cx| view.mark(Mark::In, window, cx))),
              )
              .child(
                icon_button(
                  "mark-out",
                  Icon::MarkOut,
                  self.marks.end.is_some(),
                  "Mark out    O",
                )
                .on_click(cx.listener(|view, _, window, cx| view.mark(Mark::Out, window, cx))),
              )
          })
          .when(selection.is_some(), |bar| {
            bar
              .child(
                icon_button(
                  "preview-range",
                  Icon::PlayRange,
                  self.snapshot.audition == Some(Audition::Once),
                  "Play marked range once    /",
                )
                .on_click(
                  cx.listener(|view, _, window, cx| view.preview_range(Audition::Once, window, cx)),
                ),
              )
              .child(
                icon_button(
                  "loop-range",
                  Icon::Loop,
                  self.snapshot.audition == Some(Audition::Loop),
                  "Loop marked range    ⌘L",
                )
                .on_click(
                  cx.listener(|view, _, window, cx| view.preview_range(Audition::Loop, window, cx)),
                ),
              )
              .child(
                icon_button(
                  "clear-range",
                  Icon::Close,
                  false,
                  "Clear marked range    ⌥X",
                )
                .on_click(cx.listener(|view, _, _, cx| view.clear_marks(cx))),
              )
          })
          .child(
            icon_button(
              "copy-reference",
              Icon::Copy,
              false,
              if selection.is_some() {
                "Copy marked range    ⌘C"
              } else {
                "Copy clip reference    ⌘C"
              },
            )
            .on_click(cx.listener(|view, _, _, cx| view.copy_reference(cx))),
          ),
      )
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
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let down = bounds.clone();
    let drag = bounds.clone();
    let up = bounds.clone();
    let outside = bounds.clone();
    let step = tick_interval(span.duration(), width);
    let major = (span.duration() / step).min(80);
    let ticks = (0..=major).map(|index| {
      let offset = index * step;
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
            timecode(format_time(offset))
              .ml(px(3.))
              .mb(px(8.))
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
    div()
      .id("player-scrubber")
      .relative()
      .w_full()
      .h(px(height + 32.))
      .when(self.snapshot.ready, |track| track.cursor_pointer())
      .child(
        canvas(
          move |geometry, _, _| bounds.set(Some(geometry)),
          |_, (), _, _| {},
        )
        .absolute()
        .size_full(),
      )
      .children(ticks)
      .children(ranges)
      .children(markers)
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |view, event: &gpui::MouseDownEvent, window, cx| {
          if let Some(bounds) = down.get() {
            view.start_scrub(bounds, event.position.x, window, cx);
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
