use super::*;

impl Review {
  pub(in crate::review) fn edit_title(&self) -> String {
    let mut title = match &self.preview {
      None => "Source Tape".into(),
      Some(saved) => saved
        .version
        .map_or_else(|| "Picks".into(), |v| format!("Edit v{v}")),
    };
    if let Some(id) = &self.tape.sequence_id {
      title = format!("Sequence {id}");
      if let Some(v) = self.preview.as_ref().and_then(|p| p.version) {
        title.push_str(&format!(" · v{v}"));
      }
    }
    if self.sequence_changed() {
      title.push_str(" *");
    }
    title
  }

  pub(in crate::review) fn edit_controls(&self, width: Pixels, cx: &Context<Self>) -> Div {
    let save = self.can_save_edit();
    let play = self.can_play_edit();
    let copied = self.drafts.feedback.visible();
    let narrow = width < px(950.);
    div()
      .flex_none()
      .flex()
      .gap_1()
      .items_center()
      .when(!self.comparing_versions(), |bar| {
        bar
          .children(self.order_controls(cx))
          .children(self.remove_shot_button(width, cx))
      })
      .child(
        button("play-edit", "Play all", false)
          .h(px(21.))
          .px(px(6.))
          .tooltip(hint(if self.comparison.adjusted() {
            "Apply or reset the cut before playing the whole edit"
          } else {
            "Play the sequence from the beginning    Shift-P"
          }))
          .when_else(
            play,
            |item| item.on_click(cx.listener(|view, _, window, cx| view.play_edit(window, cx))),
            |item| item.opacity(0.4).cursor_default(),
          ),
      )
      .when(!self.comparing_versions(), |bar| {
        bar.child(
          button(
            "save-edit",
            if self.drafts.busy() {
              "Saving…"
            } else if narrow {
              "Save"
            } else {
              "Save version"
            },
            save,
          )
          .h(px(21.))
          .px(px(6.))
          .tooltip(hint(
            "Save shot order, trims, the proposed cut and music as a new local version    ⌘S",
          ))
          .when_else(
            save,
            |item| item.on_click(cx.listener(|view, _, window, cx| view.save_edit(window, cx))),
            |item| item.opacity(0.45).cursor_default(),
          ),
        )
      })
      .child(
        button(
          "copy-edit",
          if copied {
            "Copied"
          } else if narrow {
            "Copy"
          } else {
            "Copy edit"
          },
          copied,
        )
        .h(px(21.))
        .w(px(if narrow { 51. } else { 69. }))
        .px_1()
        .tooltip(hint(
          "Copy all shots and music timing as JSON without folder paths    ⇧⌘C",
        ))
        .when_else(
          save,
          |item| item.on_click(cx.listener(|view, _, _, cx| view.copy_edit(cx))),
          |item| item.opacity(0.4).cursor_default(),
        ),
      )
  }

  pub(in crate::review) fn edit_picker(&self, cx: &Context<Self>) -> Option<Div> {
    let version = self.drafts.selected()?;
    let available = self.can_open_edit();
    let step = |forward: bool| {
      let next = self
        .drafts
        .selected
        .checked_add_signed(if forward { 1 } else { -1 })
        .filter(|&index| index < self.drafts.versions.len());
      let (id, label, tip) = if forward {
        ("next-edit", "›", "Select the next saved version")
      } else {
        ("previous-edit", "‹", "Select the previous saved version")
      };
      button(id, label, false)
        .h(px(22.))
        .w(px(23.))
        .px_0()
        .text_size(px(16.))
        .tooltip(hint(tip))
        .when_else(
          next.is_some() && !self.drafts.busy(),
          |item| {
            item
              .bg(rgb(BORDER))
              .on_click(cx.listener(move |view, _, window, cx| {
                if let Some(index) = next
                  && !view.drafts.busy()
                  && index < view.drafts.versions.len()
                {
                  view.drafts.selected = index;
                  view.drafts.error = None;
                  view.focus_player(window, cx);
                  cx.notify();
                }
              }))
          },
          |item| item.opacity(0.4).cursor_default(),
        )
    };
    Some(
      div()
        .h(px(35.))
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .border_t_1()
        .border_color(rgb(BORDER))
        .bg(rgb(PANEL))
        .child(div().flex_1().text_color(rgb(MUTED)).child("Saved edits"))
        .child(step(false))
        .child(timecode(format!("v{version}")).text_center().min_w(px(38.)))
        .child(step(true))
        .child(
          button(
            "open-edit",
            if self.drafts.busy() {
              "Working…"
            } else {
              "Open edit"
            },
            false,
          )
          .h(px(23.))
          .w(px(82.))
          .ml_1()
          .text_color(rgb(ACCENT))
          .tooltip(hint(
            "Open this version paused, with its saved trims and music    Shift-P",
          ))
          .when_else(
            available,
            |item| item.on_click(cx.listener(|view, _, window, cx| view.open_edit(window, cx))),
            |item| item.opacity(0.45).cursor_default(),
          ),
        ),
    )
  }

  pub(in crate::review) fn edit_notice(&self, cx: &Context<Self>) -> Option<Div> {
    let message = self.drafts.error.as_ref()?;
    Some(
      div()
        .flex()
        .flex_none()
        .gap_2()
        .items_center()
        .h(px(30.))
        .px_3()
        .bg(rgb(0x492d24))
        .text_color(rgb(0xffc4a4))
        .child(div().truncate().min_w(px(0.)).child(message.clone()))
        .child(
          button("dismiss-edit", "Dismiss", false)
            .h(px(22.))
            .flex_none()
            .on_click(cx.listener(|view, _, _, cx| {
              view.drafts.error = None;
              cx.notify();
            })),
        ),
    )
  }
}
