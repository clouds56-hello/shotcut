use super::*;
use gpui::MouseDownEvent;

pub(in crate::review::tape) const HANDLE_HEIGHT: f32 = 17.;
pub(in crate::review::tape) const INSERT: u32 = 0xffc660;

pub(in crate::review::tape) fn photo_hold(duration: u64, width: f32) -> Div {
  div()
    .flex_none()
    .flex()
    .gap_1()
    .items_center()
    .child(Icon::Image.glyph(0xb3cfe8).size(px(12.)))
    .when(width >= 136., |d| d.child(format_time(duration)))
}

impl Review {
  pub(in crate::review::tape) fn shot_handle(
    &self,
    row: usize,
    width: f32,
    active: bool,
    hold: Option<u64>,
    under_handle: bool,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let dragging = self
      .tape
      .order
      .drag
      .as_ref()
      .is_some_and(|drag| drag.from == row);
    let available = self.can_reorder();
    let id = format!("{:02}", row + 1);
    let key = self.visible[row];
    let label = if width > 48.
      && let Some(name) = self.shot_caption(self.shot_id(key))
    {
      format!("{id}   {name}")
    } else if width > 48.
      && let Some(shot) = self.tape.placements.shot_id(key)
    {
      shot.to_owned()
    } else if width > 92. {
      format!("{id}   {}", self.clip_at(key).recording_name())
    } else {
      id
    };
    let color = if dragging {
      0x63421d
    } else if active {
      0x35648a
    } else {
      0x2d4a65
    };
    div()
      .id(("shot-handle", row))
      .role(gpui::Role::Button)
      .aria_label(format!("Shot {} · {}", row + 1, self.shot_tip(key)))
      .absolute()
      .bottom_0()
      .left_0()
      .w_full()
      .h(px(HANDLE_HEIGHT))
      .when_else(
        under_handle && !dragging,
        |h| h.border_b_2().border_color(rgb(color)),
        |h| h.bg(rgb(color)),
      )
      .flex()
      .items_center()
      .gap(px(6.))
      .px_1()
      .overflow_hidden()
      .text_size(px(10.))
      .text_color(rgb(if dragging { INSERT } else { TEXT }))
      .when(width > 38. && self.visible.len() > 1, |bar| {
        bar.child(
          div()
            .flex()
            .flex_none()
            .gap(px(2.))
            .children((0..2).map(|_| {
              div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children((0..3).map(|_| {
                  div()
                    .size(px(2.))
                    .bg(rgb(if active { TEXT } else { MUTED }))
                }))
            })),
        )
      })
      .when(!under_handle, |h| {
        h.child(div().flex_1().min_w(px(0.)).truncate().child(label))
      })
      .when_some(hold.filter(|_| width >= 74.), |d, duration| {
        d.child(photo_hold(duration, width))
      })
      .when(available, |bar| {
        bar
          .cursor_grab()
          .hover(|style| style.bg(rgb(0x3e606c)))
          .when_else(
            input_tip::compact(width, self.studio.tracks.thumbnails),
            |b| {
              b.tooltip(input_tip::picture(
                cx.entity().downgrade(),
                input_tip::Input::Shot { row, handle: true },
              ))
            },
            |b| {
              b.tooltip(hint(format!(
                "{}\n{}",
                self.shot_tip(key),
                input_tip::SHOT_ACTIONS
              )))
            },
          )
      })
      .when(self.tape.moving_shot(), |bar| bar.cursor_grabbing())
      .when(self.comparison.adjusted(), |bar| {
        bar
          .cursor_default()
          .tooltip(hint("Apply or reset the cut before reordering"))
      })
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |view, event: &MouseDownEvent, window, cx| {
          cx.stop_propagation();
          view.begin_shot_move(row, event.position.x, window, cx);
        }),
      )
  }

  pub(in crate::review::tape) fn insertion_line(&self, music_height: f32) -> Option<Div> {
    let edge = self.tape.destination()?.edge;
    let viewport = self.tape.viewport;
    if !viewport.contains(edge) {
      return None;
    }
    Some(
      div()
        .absolute()
        .top_0()
        .bottom(px(music_height))
        .left(relative(viewport.fraction(edge) as f32))
        .ml(px(-1.5))
        .w(px(3.))
        .bg(rgb(INSERT))
        .children([true, false].map(|top| {
          div()
            .absolute()
            .when_else(top, |cap| cap.top_0(), |cap| cap.bottom_0())
            .left(px(-3.))
            .w(px(9.))
            .h(px(3.))
            .bg(rgb(INSERT))
        })),
    )
  }

  pub(in crate::review::tape) fn move_label(&self) -> Option<String> {
    let drag = self.tape.order.drag.as_ref()?;
    Some(match self.tape.destination() {
      Some(target) => format!("Move {:02} → {:02}", drag.from + 1, target.row + 1),
      None => format!("Move {:02}", drag.from + 1),
    })
  }

  pub(in crate::review) fn remove_shot_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    let row = self.active_shot()?;
    if self.visible.len() < 2 {
      return None;
    }
    let tip = if self.comparison.adjusted() {
      "Apply or reset the cut before removing a shot".to_owned()
    } else {
      format!(
        "Remove shot {:02} from this sequence and close the gap    Delete",
        row + 1
      )
    };
    Some(
      icon_button("remove-shot", Icon::Trash, false, tip).when_else(
        self.can_reorder(),
        |item| item.on_click(cx.listener(|view, _, _, cx| view.remove_shot(cx))),
        |item| item.opacity(0.4).cursor_default(),
      ),
    )
  }

  pub(in crate::review) fn order_controls(&self, cx: &Context<Self>) -> Div {
    let step = |redo| {
      let (id, symbol, tip) = if redo {
        ("redo-order", Icon::Redo, "Redo sequence edit    ⇧⌘Z")
      } else {
        ("undo-order", Icon::Undo, "Undo sequence edit    ⌘Z")
      };
      icon_button(
        id,
        symbol,
        false,
        if self.comparison.adjusted() {
          "Apply or reset the cut before using undo or redo"
        } else {
          tip
        },
      )
      .when_else(
        self.can_revisit_order(redo),
        |item| {
          item.on_click(cx.listener(move |view, _, window, cx| {
            view.focus_player(window, cx);
            if redo {
              view.redo_order(cx);
            } else {
              view.undo_order(cx);
            }
          }))
        },
        |item| item.opacity(0.4).cursor_default(),
      )
    };
    div().flex().gap_1().child(step(false)).child(step(true))
  }

  pub(in crate::review) fn order_notice(&self, cx: &Context<Self>) -> Option<Div> {
    if !self.tape.order_exit_pending() {
      return None;
    }
    Some(
      div()
        .flex()
        .flex_none()
        .items_center()
        .px_3()
        .gap_2()
        .h(px(34.))
        .bg(rgb(0x413324))
        .text_color(rgb(0xffdba1))
        .child(
          div()
            .flex_1()
            .truncate()
            .child("Unsaved sequence edits. Save a version before leaving?"),
        )
        .child(
          button("cancel-exit", "Keep editing", false)
            .h(px(23.))
            .when_else(
              self.can_keep_editing(),
              |item| {
                item.on_click(cx.listener(|view, _, _, cx| {
                  let _ = view.keep_editing(cx);
                }))
              },
              |item| item.opacity(0.45).cursor_default(),
            ),
        )
        .child(
          button("discard-order", "Discard & return", false)
            .h(px(23.))
            .on_click(cx.listener(|view, _, _, cx| {
              if view.discard_history(cx) {
                view.return_to_review(cx)
              }
            })),
        )
        .child(
          button("save-order", "Save & return", true)
            .h(px(23.))
            .when_else(
              self.can_save_edit(),
              |item| {
                item
                  .on_click(cx.listener(|view, _, window, cx| view.save_version(true, window, cx)))
              },
              |item| item.opacity(0.45).cursor_default(),
            ),
        ),
    )
  }
}
