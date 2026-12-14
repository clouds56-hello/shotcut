//! Shared controls for the source viewer and saved clip ranges.
use super::*;
use crate::review::marks::Mark;

impl Review {
  pub(in crate::review) fn source_selection(&self, span: Span, footer: f32) -> Option<Div> {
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
    // Keep the boundary flags visible even when the two samples are less
    // than a screen pixel apart. The actual interval is never widened.
    let flag = || {
      div()
        .absolute()
        .top(px(25.))
        .w(px(7.))
        .h(px(6.))
        .bg(rgb(ACCENT))
    };
    Some(
      div()
        .absolute()
        .inset_0()
        .bottom(px(footer))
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
          d.child(flag().left(left).ml(px(-6.)))
        })
        .when(range.end <= span.end, |d| {
          d.child(flag().right(right).mr(px(-6.)))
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
    let marks = self.source_marks();
    let edge_time = |id: &'static str, ms, edge, label: &'static str| {
      timecode(format_time(ms))
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .text_color(rgb(ACCENT))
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
      .h(px(if clip.is_some() { 40. } else { 34. }))
      .map(|bar| {
        if let Some(range) = &selection {
          let duration = format_time(range.end - range.start);
          let bounds = format!("{} – {}", format_time(range.start), format_time(range.end));
          if width < px(if clip.is_some() { 610. } else { 775. }) {
            return bar.child(
              div().id("marked-duration").tooltip(hint(bounds)).child(
                timecode(if width < px(515.) {
                  duration
                } else {
                  format!("Marked  {duration}")
                })
                .text_color(rgb(ACCENT)),
              ),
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
        } else {
          bar
            .child(timecode(format_time(at.saturating_sub(span.start))).text_color(rgb(ACCENT)))
            .when(
              width >= px(610.) || (clip.is_none() && width >= px(505.)),
              |bar| {
                bar.child(
                  timecode(format!("/ {}", format_time(span.duration()))).text_color(rgb(MUTED)),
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
        clip.is_none() && selection.is_none() && width >= px(635.),
        |bar| {
          bar.when_some(self.files.selected(), |d, file| {
            d.when(!file.clips.is_empty(), |d| {
              d.child(div().size(px(8.)).bg(rgb(ACCENT)))
            })
            .child(
              div()
                .text_color(rgb(MUTED))
                .child(files::count_label(file.clips.len())),
            )
          })
        },
      )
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
