use super::*;

const GOLD: u32 = 0xffc660;

fn control(
  id: impl Into<gpui::ElementId>,
  label: impl Into<SharedString>,
  active: bool,
) -> Stateful<Div> {
  button(id, label, active).h(px(22.)).px(px(6.)).flex_none()
}

impl Review {
  pub(in crate::review) fn notes_button(&self, compact: bool, cx: &Context<Self>) -> Stateful<Div> {
    let count = self.note_positions(false).len();
    icon_button(
      "notes",
      Icon::Notes,
      self.notes.open,
      format!("Review notes ({count} open)    ⇧N    Add at frame    N"),
    )
    .when(compact, |b| b.relative().w(px(26.)))
    .when(compact && count > 0, |b| {
      b.child(
        div()
          .absolute()
          .top(px(3.))
          .right(px(2.))
          .size(px(5.))
          .rounded_full()
          .bg(rgb(GOLD)),
      )
    })
    .when(!compact && count > 0, |button| {
      button
        .w_auto()
        .px_1()
        .gap_1()
        .text_color(rgb(GOLD))
        .child(count.to_string())
    })
    .on_click(cx.listener(|view, _, window, cx| view.toggle_notes(window, cx)))
  }

  pub(in crate::review) fn note_markers(
    &self,
    tape: bool,
    fraction: impl Fn(u64) -> Option<f32>,
    cx: &Context<Self>,
  ) -> Vec<Stateful<Div>> {
    let row = self.current_row();
    let id = if tape { "tape-note" } else { "clip-note" };
    self
      .note_positions(false)
      .into_iter()
      .filter_map(|at| {
        if !tape && Some(at.row) != row {
          return None;
        }
        let left = fraction(if tape { at.tape_ms } else { at.source_ms })?;
        let note = &self.notes.records[at.record].note;
        Some(
          div()
            .id((id, at.record))
            .absolute()
            .left(relative(left))
            .top(px(if tape { 2. } else { 31. }))
            .ml(px(-5.))
            .size(px(11.))
            .rounded_full()
            .bg(rgb(GOLD))
            .border_1()
            .border_color(rgb(BASE))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(TEXT)))
            .tooltip(hint(note.text.clone()))
            .on_mouse_down(
              MouseButton::Left,
              cx.listener(move |view, _: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                view.jump_note(at, window, cx);
              }),
            ),
        )
      })
      .collect()
  }

  fn note_row(&self, at: Position, compact: bool, cx: &Context<Self>) -> Div {
    let index = at.record;
    let note = &self.notes.records[index].note;
    let selected = self.notes.selected == Some(index);
    let time = if self.preview.is_some() {
      at.tape_ms
    } else {
      at.source_ms
    };
    let stamp = format_time(time);
    let label = note.anchor.label();
    let origin = format!(
      "{}   {}   {}",
      label,
      note.anchor.source_file,
      format_time(at.source_ms)
    );
    let jump = div()
      .id(("jump-note", index))
      .role(gpui::Role::Button)
      .aria_label(format!("Go to note at {stamp}, {}", note.text))
      .flex()
      .flex_1()
      .min_w(px(0.))
      .flex_col()
      .gap_1()
      .cursor_pointer()
      .tooltip(hint(origin))
      .child(
        div()
          .flex()
          .items_center()
          .gap_2()
          .child(timecode(stamp).text_color(rgb(if note.resolved { MUTED } else { GOLD })))
          .child(div().truncate().text_color(rgb(MUTED)).child(label)),
      )
      .child(
        div()
          .w_full()
          .text_size(px(13.))
          .line_height(px(18.))
          .child(note.text.clone()),
      )
      .on_click(cx.listener(move |view, _, window, cx| view.jump_note(at, window, cx)));
    let actions = div()
      .flex()
      .flex_none()
      .items_center()
      .gap_1()
      .when(!compact, |row| {
        row.child(
          source_label(&note.anchor.source_file)
            .flex_1()
            .text_size(px(11.))
            .text_color(rgb(MUTED)),
        )
      })
      .child(
        icon_button(("edit-note", index), Icon::Edit, false, "Edit note").on_click(
          cx.listener(move |view, _, window, cx| view.compose_note(Some(index), window, cx)),
        ),
      )
      .child(
        icon_button(
          ("resolve-note", index),
          if note.resolved {
            Icon::Reset
          } else {
            Icon::Check
          },
          false,
          if note.resolved {
            "Reopen note"
          } else {
            "Resolve note"
          },
        )
        .on_click(cx.listener(move |view, _, window, cx| view.resolve_note(index, window, cx))),
      );
    div()
      .flex()
      .gap_2()
      .px_3()
      .py_2()
      .w_full()
      .flex_none()
      .when(!compact, |row| row.flex_col())
      .border_b_1()
      .border_color(rgb(BORDER))
      .when(selected, |row| {
        row.bg(rgb(0x30302d)).border_l_2().border_color(rgb(GOLD))
      })
      .hover(|row| row.bg(rgb(0x2a2e34)))
      .child(jump)
      .child(actions)
  }

  pub(in crate::review) fn note_panel(&self, compact: bool, width: u16, cx: &Context<Self>) -> Div {
    let open = self.note_positions(false);
    let done = self.note_positions(true);
    let entries = if self.notes.resolved { &done } else { &open };
    let copied = self.notes.feedback.visible();
    let (back, next) = self.note_neighbors(entries);
    let step = |forward: bool| {
      let (id, icon, label) = if forward {
        ("next-note", Icon::Next, "Next note    ]")
      } else {
        ("previous-note", Icon::Previous, "Previous note    [")
      };
      let target = if forward { next } else { back };
      let enabled = target.is_some() && self.note_available() && !self.comparison.adjusted();
      icon_button(id, icon, false, label).w(px(25.)).when_else(
        enabled,
        |b| {
          b.on_click(cx.listener(move |view, _, window, cx| {
            view.step_note(forward, window, cx);
          }))
        },
        |b| b.opacity(0.36).cursor_default(),
      )
    };
    let header = div()
      .flex()
      .items_center()
      .gap_1()
      .flex_none()
      .when(!compact, |row| row.w_full())
      .child(div().px_1().child("Notes"))
      .child(step(false))
      .child(step(true))
      .child(div().flex_1())
      .child(
        icon_button("add-note", Icon::Add, false, "Pause and add a note    N")
          .on_click(cx.listener(|view, _, window, cx| view.compose_note(None, window, cx))),
      )
      .child(
        icon_button(
          "copy-notes",
          if copied { Icon::Check } else { Icon::Copy },
          copied,
          if copied {
            "Copied notes"
          } else {
            "Copy open notes and timecodes as JSON"
          },
        )
        .when_else(
          !open.is_empty(),
          |b| b.on_click(cx.listener(|view, _, _, cx| view.copy_notes(cx))),
          |b| b.opacity(0.42).cursor_default(),
        ),
      )
      .child(
        icon_button("close-notes", Icon::Close, false, "Close notes    ⇧N")
          .on_click(cx.listener(|view, _, window, cx| view.toggle_notes(window, cx))),
      );
    let tab = |id, name, resolved| {
      control(id, name, self.notes.resolved == resolved).on_click(cx.listener(
        move |view, _, window, cx| {
          view.notes.resolved = resolved;
          view.note_scroll.scroll_to_item(0);
          view.focus_player(window, cx);
          cx.notify();
        },
      ))
    };
    let filters = div()
      .flex()
      .items_center()
      .gap_1()
      .flex_none()
      .when(!compact, |row| row.w_full())
      .child(tab("open-notes", format!("Open {}", open.len()), false))
      .child(tab("done-notes", format!("Done {}", done.len()), true))
      .child(div().flex_1())
      .child(
        control("all-notes", "All versions", self.notes.all)
          .tooltip(hint(
            "Include notes from other versions, picks and source on frames still in view",
          ))
          .on_click(cx.listener(|view, _, window, cx| {
            view.notes.all = !view.notes.all;
            view.notes.feedback.clear();
            view.note_scroll.scroll_to_item(0);
            view.focus_player(window, cx);
            cx.notify();
          })),
      );
    div()
      .flex()
      .flex_col()
      .flex_none()
      .bg(rgb(PANEL))
      .when_else(
        compact,
        |p| p.h(px(112.)).border_t_1(),
        |p| p.w(px(f32::from(width))).border_l_1(),
      )
      .border_color(rgb(BASE))
      .child(
        div()
          .flex()
          .flex_none()
          .gap_2()
          .p_2()
          .border_b_1()
          .border_color(rgb(BORDER))
          .when_else(compact, |row| row.justify_between(), |row| row.flex_col())
          .child(header)
          .child(filters),
      )
      .child(
        div()
          .id("notes-list")
          .flex_1()
          .min_h(px(0.))
          .overflow_y_scroll()
          .track_scroll(&self.note_scroll)
          .when(entries.is_empty(), |list| {
            list.child(
              div()
                .p_3()
                .text_color(rgb(MUTED))
                .child(if self.notes.resolved {
                  "No resolved notes here."
                } else {
                  "Press N to pause and add a note."
                }),
            )
          })
          .children(entries.iter().map(|&at| self.note_row(at, compact, cx))),
      )
  }

  pub(in crate::review) fn note_shield(&self, cx: &Context<Self>) -> Stateful<Div> {
    div()
      .id("note-shield")
      .absolute()
      .inset_0()
      .occlude()
      .bg(gpui::rgba(0x090b0e30))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(|view, _, window, cx| {
          if !view.notes.saving() {
            cx.focus_view(&view.note_input, window);
          }
          cx.stop_propagation();
        }),
      )
  }

  pub(in crate::review) fn note_notice(&self, cx: &Context<Self>) -> Option<Div> {
    let error = self.notes.error.as_ref()?;
    Some(
      div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .bg(rgb(0x492d24))
        .text_color(rgb(0xffc4a4))
        .child(div().flex_1().child(error.clone()))
        .child(
          icon_button(
            "dismiss-note-error",
            Icon::Close,
            false,
            "Dismiss note error",
          )
          .on_click(cx.listener(|view, _, _, cx| {
            view.notes.error = None;
            cx.notify();
          })),
        ),
    )
  }

  pub(in crate::review) fn note_editor(&self, cx: &Context<Self>) -> Option<Div> {
    let change = self.notes.editor.as_ref()?;
    let anchor = &change.record.note.anchor;
    let time = anchor.timeline_ms.unwrap_or(anchor.source_ms);
    let saving = self.notes.saving();
    Some(
      div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .px_3()
        .h(px(48.))
        .bg(rgb(PANEL))
        .border_t_1()
        .border_color(rgb(BORDER))
        .child(
          div()
            .text_color(rgb(GOLD))
            .child(if change.prior.is_some() {
              "Edit note"
            } else {
              "New note"
            }),
        )
        .child(div().text_color(rgb(MUTED)).child(anchor.label()))
        .child(timecode(format_time(time)))
        .when_else(
          saving,
          |bar| bar.child(div().px_3().child("Saving…")),
          |bar| {
            bar
              .child(div().flex_1().min_w(px(0.)).child(self.note_input.clone()))
              .child(
                icon_button("cancel-note", Icon::Close, false, "Cancel note    Esc")
                  .on_click(cx.listener(|view, _, window, cx| view.cancel_note(window, cx))),
              )
              .child(
                icon_button("save-note", Icon::Check, true, "Save note    Enter")
                  .on_click(cx.listener(|view, _, window, cx| view.submit_note(window, cx))),
              )
          },
        ),
    )
  }
}
