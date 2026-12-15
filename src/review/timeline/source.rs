//! Shared controls for the source viewer and saved clip ranges.
use super::*;
use crate::review::marks::Mark;

impl Review {
  pub(in crate::review) fn source_selection(
    &self,
    span: Span,
    width: f32,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let range = self.selection()?;
    if range.start >= span.end || range.end <= span.start {
      return None;
    }
    let left = relative(span.fraction(range.start));
    let right = relative(1. - span.fraction(range.end));
    let shade = || {
      div()
        .absolute()
        .top(px(31.))
        .bottom_0()
        .bg(gpui::rgba(0x080a0dc0))
    };
    // Put both grips outside the range so a one-frame selection still
    // provides two independent targets. Leave the waveform free to scrub.
    let grip = |edge| {
      let (label, at) = match edge {
        Mark::In => ("Adjust In", range.start),
        Mark::Out => ("Adjust Out", range.end),
      };
      let line = || div().w(px(1.)).h(px(10.)).bg(rgb(SELECTED));
      let handle = div()
        .id(label)
        .role(gpui::Role::Slider)
        .aria_label(format!("{label}  {}", format_time(at)))
        .tooltip(hint(format!("{label}  ·  Drag to trim, Esc to cancel")))
        .occlude()
        .cursor_col_resize()
        .absolute()
        .top(px(29.))
        .w(px(12.))
        .h(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(2.))
        .bg(rgb(if self.dragged_mark() == Some(edge) {
          TEXT
        } else {
          ACCENT
        }))
        .hover(|s| s.bg(rgb(TEXT)))
        .child(line())
        .child(line())
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(move |v, event: &gpui::MouseDownEvent, w, cx| {
            cx.stop_propagation();
            v.begin_mark_drag(edge, span, width, event.position.x, w, cx);
          }),
        );
      #[cfg(feature = "visual-tests")]
      let handle = handle.when(self.offscreen, |d| d.child(self.measure_mark(edge)));
      handle
    };
    Some(
      div()
        .absolute()
        .inset_0()
        .child(shade().left_0().w(left))
        .child(shade().right_0().w(right))
        .child(
          div()
            .absolute()
            .left(left)
            .right(right)
            .top(px(29.))
            .bottom_0()
            .border_t_2()
            .border_b_2()
            .when(range.start >= span.start, |d| d.border_l_2())
            .when(range.end <= span.end, |d| d.border_r_2())
            .border_color(rgb(ACCENT)),
        )
        .when(range.start >= span.start, |d| {
          d.child(grip(Mark::In).left(left).ml(px(-12.)))
        })
        .when(range.end <= span.end, |d| {
          d.child(grip(Mark::Out).right(right).mr(px(-12.)))
        }),
    )
  }

  pub(in crate::review) fn source_controls(
    &self,
    clip: Option<&Clip>,
    span: Span,
    at: u64,
    width: Pixels,
    cx: &Context<Self>,
  ) -> Div {
    let selection = self.selection();
    let origin = self.origin_controls(width, cx);
    let matched = origin.is_some();
    let file_tape = self.files.file_tape_enabled();
    let compact_tape = file_tape && width < px(820.);
    let marks = self.source_marks();
    let edge_time = |id: &'static str, ms, edge, label: &'static str| {
      timecode(format_time(ms))
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .text_color(rgb(if self.dragged_mark() == Some(edge) {
          TEXT
        } else {
          ACCENT
        }))
        .cursor_pointer()
        .hover(|s| s.text_color(rgb(TEXT)))
        .tooltip(hint(label))
        .on_click(cx.listener(move |v, _, w, cx| {
          let _ = v.jump_mark(edge, w, cx);
        }))
    };
    div()
      .flex()
      .items_center()
      .gap_2()
      .when(compact_tape, |d| d.gap_1())
      .h(px(if clip.is_some() { 40. } else { 34. }))
      .children(origin)
      .when(file_tape && !matched, |bar| {
        bar.when_some(self.files.selected_index(), |bar, file| {
          bar.children(self.files.file_tape_label(file, MUTED, compact_tape))
        })
      })
      .map(|bar| {
        if let Some(range) = &selection {
          let duration = format_time(range.end - range.start);
          let bounds = format!("{} – {}", format_time(range.start), format_time(range.end));
          if width
            < px(if clip.is_some() {
              610.
            } else if matched {
              885.
            } else {
              775.
            })
          {
            return bar.child(
              div()
                .id("marked-duration")
                .flex()
                .items_center()
                .gap_1()
                .tooltip(hint(format!("Marked range    {bounds}")))
                .when(!matched || width >= px(660.), |d| {
                  d.child(Icon::MarkRange.glyph(ACCENT).size(px(16.)).flex_none())
                })
                .child(timecode(duration).text_color(rgb(ACCENT))),
            );
          }
          bar
            .child(edge_time(
              "source-in-time",
              range.start,
              Mark::In,
              "Go to In    ⇧I",
            ))
            .child(div().text_color(rgb(MUTED)).child("–"))
            .child(edge_time(
              "source-out-time",
              range.end,
              Mark::Out,
              "Go to last marked frame    ⇧O",
            ))
            .child(timecode(duration).text_color(rgb(MUTED)))
        } else if matched {
          bar
        } else {
          bar
            .child(timecode(format_time(at.saturating_sub(span.start))).text_color(rgb(ACCENT)))
            .when(
              width >= px(610.) || (clip.is_none() && width >= px(505.)),
              |bar| {
                let separator = if clip.is_some_and(|clip| clip.image_sha256.is_some()) {
                  "Max hold"
                } else {
                  "/"
                };
                bar.child(
                  timecode(format!("{separator} {}", format_time(span.duration())))
                    .text_color(rgb(MUTED)),
                )
              },
            )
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
          })
          .when(
            self.status.is_none() && file_tape && width >= px(880.),
            |message| {
              message.when_some(self.files.selected(), |d, f| d.child(source_label(&f.name)))
            },
          )
          .when(self.status.is_none() && self.tape.enabled, |message| {
            message.when_some(clip, |d, clip| {
              d.flex()
                .items_center()
                .gap_2()
                .children(self.selected_clip_label())
                .when(
                  width >= px(if selection.is_some() { 820. } else { 695. }),
                  |d| d.child(source_label(clip.recording_name())),
                )
            })
          }),
      )
      .when(
        clip.is_some_and(|clip| !clip.time_points.is_empty() || self.tape.has_markers())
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
                .on_click(cx.listener(|view, _, window, cx| view.jump_marker(true, window, cx))),
            )
        },
      )
      .when(
        clip.is_none() && selection.is_none() && width >= px(if matched { 1020. } else { 635. }),
        |bar| bar.children(self.file_range_legend(width, cx)),
      )
      .when(clip.is_none(), |bar| {
        bar.children(self.file_marker_toggle(cx))
      })
      .when(
        clip.is_none() && span.duration() > tape::MIN_VIEWPORT_SPAN,
        |d| d.child(self.file_zoom_controls(width, cx)),
      )
      .children(clip.and_then(|clip| self.match_timeline_button(clip, cx)))
      .when(self.snapshot.ready, |bar| {
        bar
          .child(
            icon_button(
              "mark-in",
              Icon::MarkIn,
              marks.start.is_some(),
              "Mark in    I",
            )
            .on_click(cx.listener(|view, _, window, cx| view.mark(Mark::In, window, cx))),
          )
          .child(
            icon_button(
              "mark-out",
              Icon::MarkOut,
              marks.end.is_some(),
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
          } else if clip.is_none() {
            "Copy file reference    ⌘C"
          } else {
            "Copy clip reference    ⌘C"
          },
        )
        .on_click(cx.listener(|view, _, _, cx| view.copy_reference(cx))),
      )
  }
}
