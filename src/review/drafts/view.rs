use super::*;

impl Review {
  pub(in crate::review) fn edit_title(&self) -> Stateful<Div> {
    let id = self.tape.sequence_id.as_deref();
    let version = self.preview.as_ref().and_then(|p| p.version);
    let name = match id {
      Some(id) => self.sequence(id).map_or(id, |s| &s.name),
      None if self.preview.is_none() => "Source Tape",
      None if version.is_some() => "Edit",
      None => "Picks",
    };
    let shown = self.displayed_revision();
    let badge = shown
      .map(|r| format!("r{}", r.revision))
      .or_else(|| version.map(|v| format!("v{v}")));
    let dirty = self.sequence_changed();
    let mut tip = name.to_owned();
    if let Some(id) = id.filter(|id| *id != name) {
      tip.push_str(&format!("  ·  {id}"));
    }
    if let Some(r) = shown {
      tip.push_str(&format!("  ·  {}", r.label()));
    } else if let Some(v) = version {
      tip.push_str(&format!("  ·  v{v}"));
    }
    if dirty {
      tip.push_str("  ·  Unsaved changes");
    }
    // Keep the revision and working state legible when a long name shrinks.
    div()
      .id("timeline-title")
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .flex()
      .items_center()
      .min_w(px(0.))
      .max_w(px(145.))
      .gap_1()
      .font_weight(gpui::FontWeight::SEMIBOLD)
      .child(
        div()
          .min_w(px(0.))
          .truncate()
          .text_ellipsis_middle()
          .child(name.to_owned()),
      )
      .when_some(badge, |d, value| {
        d.child(div().flex_none().text_color(rgb(MUTED)).child(value))
      })
      .when(dirty, |d| d.child(projects::unsaved_dot()))
  }

  pub(in crate::review) fn edit_controls(&self, cx: &Context<Self>) -> Div {
    let save = self.can_save_edit();
    let play = self.can_play_edit();
    let copied = self.drafts.feedback.visible();
    div()
      .flex_none()
      .flex()
      .gap_1()
      .items_center()
      .when(!self.comparing_versions(), |bar| {
        bar
          .child(self.order_controls(cx))
          .children(self.remove_shot_button(cx))
      })
      .child(
        icon_button(
          "play-edit",
          Icon::PlayFromStart,
          false,
          if self.comparison.adjusted() {
            "Apply or reset the cut before playing the whole edit"
          } else {
            "Play the sequence from the beginning    Shift-P"
          },
        )
        .when_else(
          play,
          |item| item.on_click(cx.listener(|view, _, window, cx| view.play_edit(window, cx))),
          |item| item.opacity(0.4).cursor_default(),
        ),
      )
      .when(!self.comparing_versions(), |bar| {
        bar.child(
          icon_button(
            "save-edit",
            if self.drafts.pending.is_some() {
              Icon::Pending
            } else {
              Icon::Save
            },
            self.drafts.pending.is_some(),
            if self.drafts.pending.is_some() {
              "Saving version…"
            } else {
              "Save as a new version    ⌘S"
            },
          )
          .when_else(
            save,
            |item| item.on_click(cx.listener(|view, _, window, cx| view.save_edit(window, cx))),
            |item| item.opacity(0.45).cursor_default(),
          ),
        )
      })
      .child(
        icon_button(
          "copy-edit",
          if copied { Icon::Check } else { Icon::Copy },
          copied,
          if copied {
            "Copied edit"
          } else {
            "Copy edit as JSON    ⇧⌘C"
          },
        )
        .when_else(
          save,
          |item| item.on_click(cx.listener(|view, _, _, cx| view.copy_edit(cx))),
          |item| item.opacity(0.4).cursor_default(),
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
          icon_button("dismiss-edit", Icon::Close, false, "Dismiss edit message").on_click(
            cx.listener(|view, _, _, cx| {
              view.drafts.error = None;
              cx.notify();
            }),
          ),
        ),
    )
  }
}
