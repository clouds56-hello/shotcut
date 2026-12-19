use super::*;

pub(super) const GOLD: u32 = 0xffc660;

fn control(
  id: impl Into<gpui::ElementId>,
  label: impl Into<SharedString>,
  active: bool,
) -> Stateful<Div> {
  button(id, label, active).h(px(22.)).px(px(6.)).flex_none()
}

impl Review {
  pub(in crate::review) fn notes_button(&self, compact: bool, cx: &Context<Self>) -> Stateful<Div> {
    let rows = self.note_rows();
    let off = rows.open.off.len();
    let hidden = rows.open.hidden;
    let count = rows.open.visible();
    let mut detail = String::new();
    if off > 0 {
      detail.push_str(&format!(", {off} off cut"));
    }
    if hidden > 0 {
      detail.push_str(&format!(", {hidden} more via All versions"));
    }
    icon_button(
      "notes",
      Icon::Notes,
      self.notes.open,
      format!("Review notes ({count} open{detail})    ⇧N    Add at frame    N"),
    )
    .when(compact, |b| b.relative().w(px(26.)))
    .when(compact && count + hidden > 0, |b| {
      b.child(
        div()
          .absolute()
          .top(px(3.))
          .right(px(2.))
          .size(px(5.))
          .rounded_full()
          .bg(rgb(if count > 0 { GOLD } else { MUTED })),
      )
    })
    .when(!compact && count + hidden > 0, |button| {
      button
        .w_auto()
        .px_1()
        .gap_1()
        .text_color(rgb(if count > 0 { GOLD } else { MUTED }))
        .child(if count > 0 {
          count.to_string()
        } else {
          format!("+{hidden}")
        })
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
      .note_rows()
      .open
      .on
      .iter()
      .copied()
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

  fn open_note_revision(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    if let Err(err) = self.preview_original_note(index, window, cx) {
      self.notes.error = Some(err);
      cx.notify();
    }
  }

  fn note_row(
    &self,
    index: usize,
    placement: Result<Position, OffCut>,
    compact: bool,
    cx: &Context<Self>,
  ) -> Div {
    let record = &self.notes.records[index];
    let note = &record.note;
    let anchor = &note.anchor;
    let selected = self.notes.selected == Some(index);
    let revision = record.original_revision();
    let original = revision
      .filter(|_| anchor.sequence_id.is_some() && anchor.sequence_id == self.tape.sequence_id);
    let time = match placement {
      Ok(pos) if self.preview.is_some() => pos.tape_ms,
      Ok(pos) => pos.source_ms,
      Err(_) => anchor.timeline_ms.unwrap_or(anchor.source_ms),
    };
    let stamp = format_time(time);
    let author = record
      .origin
      .as_ref()
      .map(|origin| origin.actor.as_str())
      .unwrap_or("local");
    let location = revision.map_or_else(
      || anchor.label(),
      |r| {
        if anchor.sequence_id != self.tape.sequence_id || anchor.edge.is_some() {
          format!("{} · r{r} · {author}", anchor.label())
        } else {
          format!("r{r} · {author}")
        }
      },
    );
    let unreadable = matches!(placement, Err(OffCut::UnreadablePoint));
    let can_preview = original.is_some()
      && !unreadable
      && self.versions.is_none()
      && !self.comparison.adjusted()
      && self.note_available();
    let preview_hint = if unreadable {
      "The saved point is unreadable. Inspect its revision in History."
    } else if self.versions.is_some() {
      "Return from A/B before previewing this revision."
    } else if self.comparison.adjusted() {
      "Apply or reset the cut before previewing this revision."
    } else {
      "Finish the pending operation before previewing this revision."
    };
    let label = match placement {
      Ok(_) => location.clone(),
      Err(reason) => match revision {
        Some(r) => format!("r{r} · {}", reason.label()),
        None => format!("{} · No revision", reason.label()),
      },
    };
    let origin = format!(
      "{} · {} · {} · {}",
      location,
      anchor.shot_id.as_deref().unwrap_or(&anchor.segment_id),
      anchor.source_file,
      format_time(anchor.source_ms)
    );
    let action = if placement.is_ok() {
      format!("Go to note at {stamp}")
    } else if original.is_some() && !can_preview {
      preview_hint.to_owned()
    } else if let Some(r) = original {
      format!("Preview original frame in r{r} at {stamp}")
    } else {
      "Original revision unavailable".to_owned()
    };
    let jump = div()
      .id(("jump-note", index))
      .flex()
      .flex_1()
      .min_w(px(0.))
      .flex_col()
      .gap_1()
      .tooltip(hint(format!("{action}    {origin}")))
      .child(
        div()
          .flex()
          .items_center()
          .gap_2()
          .child(timecode(stamp.clone()).text_color(rgb(if note.resolved { MUTED } else { GOLD })))
          .child(div().truncate().text_color(rgb(MUTED)).child(label)),
      )
      .child(
        div()
          .w_full()
          .text_size(px(13.))
          .line_height(px(18.))
          .child(note.text.clone()),
      )
      .when(placement.is_ok() || can_preview, |d| {
        d.role(gpui::Role::Button)
          .aria_label(format!("{action}, {}", note.text))
          .cursor_pointer()
          .on_click(cx.listener(move |view, _, window, cx| match placement {
            Ok(pos) => view.jump_note(pos, window, cx),
            Err(_) => view.open_note_revision(index, window, cx),
          }))
      });
    let actions = div()
      .flex()
      .flex_none()
      .items_center()
      .gap_1()
      .when_some(record.point(), |row, p| {
        let number = placement
          .ok()
          .and_then(|p| p.point)
          .map_or(p.number, |q| q.number);
        let text = format!("V{number} · {}", p.label);
        let source = format!("{} · {}    {}", p.placement_id, p.label, anchor.source_file);
        let enabled = placement.is_ok_and(|pos| pos.point.is_some()) && self.can_inspect_note();
        let tip = if enabled {
          format!("Inspect the layer at this note    {source}")
        } else {
          source
        };
        let target = div()
          .id(("note-target", index))
          .relative()
          .flex_1()
          .min_w(px(0.))
          .flex()
          .items_center()
          .gap_1()
          .text_size(px(11.))
          .text_color(rgb(ACCENT))
          .tooltip(hint(tip))
          .when(enabled, |d| {
            d.cursor_pointer()
              .role(gpui::Role::Button)
              .aria_label(format!("Inspect {text} at {stamp}"))
              .hover(|d| d.bg(rgb(SELECTED)))
              .on_click(cx.listener(move |v, _, w, cx| {
                if let Err(message) = v.inspect_note(index, w, cx) {
                  v.notes.error = Some(message);
                  cx.notify()
                }
              }))
              .child(Icon::Layers.glyph(ACCENT).flex_none().size(px(15.)))
          })
          .child(div().min_w(px(0.)).truncate().child(text));
        #[cfg(feature = "visual-tests")]
        let target = target.when(enabled && selected, |b| {
          b.child(self.measure_monitor("note-layer"))
        });
        row.child(target)
      })
      .when(!compact && record.point().is_none(), |row| {
        row.child(
          source_label(&note.anchor.source_file)
            .flex_1()
            .text_size(px(11.))
            .text_color(rgb(MUTED)),
        )
      })
      .when_some(original, |row, r| {
        let here = self.tape.historical == Some(r) && placement.is_ok();
        let button = icon_button(
          ("original-note", index),
          Icon::History,
          here,
          if can_preview {
            format!("Preview the original frame in r{r}    {origin}")
          } else {
            format!("Preview the original frame in r{r}    {preview_hint}")
          },
        )
        .when_else(
          can_preview,
          |b| {
            b.on_click(
              cx.listener(move |view, _, window, cx| view.open_note_revision(index, window, cx)),
            )
          },
          |b| b.opacity(0.42).cursor_default(),
        );
        #[cfg(feature = "visual-tests")]
        let button = button
          .relative()
          .child(self.measure_monitor(if placement.is_ok() {
            "note-original"
          } else {
            "note-off-cut"
          }));
        row.child(button)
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
    let rows = self.note_rows();
    let open_count = rows.open.visible();
    let done_count = rows.done.visible();
    let group = rows.group(self.notes.resolved);
    let entries = &group.on;
    let off = &group.off;
    let hidden = group.hidden;
    let first_off = entries.len();
    let preview = self.tape.historical.and_then(|rev| {
      let id = self.tape.sequence_id.as_deref()?;
      Some((rev, self.drafts.book.head_revision(id)?))
    });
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
      .when(preview.is_none(), |d| d.child(div().px_1().child("Notes")))
      .when_some(preview, |d, (rev, head)| {
        let btn = control("notes-return", format!("Return to r{head}"), true)
          .tooltip(hint(self.return_target().map_or_else(
            || format!("Leave preview r{rev} and return to the working cut"),
            |t| t.tip(),
          )))
          .on_click(cx.listener(|view, _, window, cx| {
            if let Some(id) = view.tape.sequence_id.clone() {
              view.notes.error = view.resume_history(&id, cx).err();
              if let Some(index) = view.notes.selected {
                view.reveal_note(index);
              }
              view.focus_player(window, cx);
              cx.notify();
            }
          }));
        #[cfg(feature = "visual-tests")]
        let btn = btn.relative().child(self.measure_monitor("notes-return"));
        d.child(btn)
      })
      .child(step(false))
      .child(step(true))
      .when(
        !off.is_empty() && preview.is_none() && first_off != 0,
        |bar| {
          bar.child(
            control("go-off-cut", format!("Off cut {}", off.len()), false)
              .tooltip(hint("Show notes on frames no longer in this cut"))
              .on_click(cx.listener(move |view, _, _, cx| {
                view.note_scroll.scroll_to_item(first_off);
                cx.notify();
              })),
          )
        },
      )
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
            "Copy open notes on this timeline and timecodes as JSON"
          },
        )
        .when_else(
          !rows.open.on.is_empty(),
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
    let versions = if hidden > 0 {
      format!("All versions +{hidden}")
    } else {
      "All versions".to_owned()
    };
    let versions = control("all-notes", versions, self.notes.all)
      .tooltip(hint(
        "Include notes from other versions, picks and source on frames still in view",
      ))
      .on_click(cx.listener(|view, _, window, cx| {
        view.notes.all = !view.notes.all;
        view.notes.feedback.clear();
        view.note_scroll.scroll_to_item(0);
        view.focus_player(window, cx);
        cx.notify();
      }));
    #[cfg(feature = "visual-tests")]
    let versions = versions.relative().child(self.measure_monitor("notes-all"));
    let filters = div()
      .flex()
      .items_center()
      .gap_1()
      .flex_none()
      .when(!compact, |row| row.w_full())
      .child(tab("open-notes", format!("Open {open_count}"), false))
      .child(tab("done-notes", format!("Done {done_count}"), true))
      .child(div().flex_1())
      .child(versions);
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
          .when(entries.is_empty() && off.is_empty(), |list| {
            list.child(div().p_3().text_color(rgb(MUTED)).child(if hidden > 0 {
              "Select All versions to see notes on these frames."
            } else if self.notes.resolved {
              "No resolved notes here."
            } else {
              "Press N to pause and add a note."
            }))
          })
          .children(
            entries
              .iter()
              .map(|&at| self.note_row(at.record, Ok(at), compact, cx)),
          )
          .when(!off.is_empty(), |list| {
            list.child(
              div()
                .px_3()
                .py_1()
                .text_color(rgb(MUTED))
                .bg(rgb(RAISED))
                .child(format!("Off cut · {}", off.len())),
            )
          })
          .children(
            off
              .iter()
              .map(|&(index, reason)| self.note_row(index, Err(reason), compact, cx)),
          ),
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
        .when(change.record.point().is_none(), |d| {
          d.child(div().text_color(rgb(MUTED)).child(anchor.label()))
        })
        .when_some(change.record.point(), |d, p| {
          let mut d = d.child(
            div()
              .max_w(px(140.))
              .truncate()
              .text_color(rgb(ACCENT))
              .child(format!("V{} · {}", p.number, p.label)),
          );
          if change.prior.is_none() && !saving {
            let btn = icon_button(
              "detach-point",
              Icon::PickLayer,
              true,
              "Detach the point and keep a frame note",
            )
            .on_click(cx.listener(|view, _, window, cx| {
              if let Some(edit) = &mut view.notes.editor
                && edit.prior.is_none()
                && let Some(origin) = &mut edit.record.origin
              {
                origin.attachment = Attachment::Frame;
              }
              cx.focus_view(&view.note_input, window);
              cx.notify();
            }));
            #[cfg(feature = "visual-tests")]
            let btn = btn.relative().child(self.measure_monitor("detach-point"));
            d = d.child(btn);
          }
          d
        })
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
