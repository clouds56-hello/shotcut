//! Temporary visibility and the optional, separate change to the cut.
use super::*;

impl PreviewVisibility {
  fn summary(&self, stage: &Stage) -> String {
    let mut groups = Vec::new();
    for (visible, word) in [(false, "off"), (true, "on")] {
      let ids = std::iter::once("primary").chain(stage.tracks.iter().map(|t| t.id.as_str()));
      let tracks = ids
        .enumerate()
        .filter(|(_, id)| self.tracks.get(*id) == Some(&visible))
        .map(|(i, _)| format!("V{}", i + 1))
        .collect::<Vec<_>>();
      if !tracks.is_empty() {
        groups.push(format!("{} {word}", tracks.join(", ")));
      }
      let n = self.placements.values().filter(|v| **v == visible).count();
      if n > 0 {
        let unit = if n == 1 { "placement" } else { "placements" };
        groups.push(format!("{n} {unit} {word}"));
      }
    }
    groups.join(" · ")
  }

  fn detail(&self, summary: &str) -> String {
    let mut result = summary.to_owned();
    for (id, visible) in self.placements.iter().take(6) {
      let action = if *visible { "Show" } else { "Hide" };
      result.push_str(&format!("\n{action} {id}"));
    }
    if self.placements.len() > 6 {
      result.push_str(&format!("\n+ {} more", self.placements.len() - 6));
    }
    result
  }
}

impl Review {
  pub(in crate::review) fn exit_visibility_preview(&mut self, cx: &mut Context<Self>) {
    if std::mem::take(&mut self.tape.layers.confirm_visibility) {
      cx.notify();
    } else {
      self.set_visibility_preview(PreviewVisibility::default(), cx);
    }
  }

  fn can_apply_visibility(&self) -> bool {
    self.can_trim()
      && self.can_solo()
      && self.tape.historical.is_none()
      && !self.visibility_preview().is_empty()
      && self.visibility_preview().len() <= MAX_SCENE_EDITS
  }

  fn apply_visibility(&mut self, cx: &mut Context<Self>) {
    if !std::mem::take(&mut self.tape.layers.confirm_visibility) || !self.can_apply_visibility() {
      cx.notify();
      return;
    }
    let edits = self.visibility_preview().edits();
    // Applying the recipe refreshes the filter against the new stage. If the
    // operation fails, keep the preview so the reviewer can inspect or exit.
    self.tape.layers.error = self.edit_scene(None, edits, false, cx).err();
    cx.notify()
  }

  pub(in crate::review) fn visibility_controls(&self, space: f32, cx: &Context<Self>) -> Div {
    let preview = self.visibility_preview();
    let confirming = self.tape.layers.confirm_visibility;
    let allow_edit = self.can_apply_visibility();
    let count = preview.len();
    let Some(stage) = self.tape.recipe.scene.as_deref() else {
      return div();
    };
    let summary = preview.summary(stage);
    let detail = preview.detail(&summary);
    let label = if confirming {
      format!("Apply to edit? · {summary}")
    } else if space < 142. {
      format!("Preview ×{count}")
    } else if self.program_hidden() {
      "Preview · All hidden".into()
    } else if space < 174. || space < (128 + summary.len() * 6) as f32 {
      format!("Preview only · {count}")
    } else {
      format!("Preview only · {summary}")
    };
    let (id, tip) = if confirming {
      (
        "visibility-cancel",
        "Cancel applying visibility    Esc · Keep previewing",
      )
    } else {
      (
        "visibility-reset",
        "Restore edited visibility    Esc · End preview",
      )
    };
    let close = icon_button(id, Icon::Close, !confirming, tip)
      .size(px(23.))
      .on_click(cx.listener(|v, _, w, cx| {
        v.exit_visibility_preview(cx);
        v.focus_player(w, cx);
      }));
    let caption = if confirming {
      format!("The checkmark changes the edit and exports in one undo step.\n{detail}")
    } else {
      format!("Preview only. Exports use the edit.\n{detail}")
    };
    let row = div()
      .flex()
      .items_center()
      .flex_1()
      .min_w(px(0.))
      .gap(px(3.))
      .child(measured(self, id, close))
      .child(
        div()
          .id("visibility-summary")
          .flex_1()
          .min_w(px(0.))
          .text_size(px(11.))
          .text_color(rgb(if confirming { GOLD } else { ACCENT }))
          .truncate()
          .tooltip(hint(caption))
          .child(label),
      );
    if !allow_edit {
      return row;
    }
    // Leave the pencil's old position inert. Double-clicking it, the
    // message, or the close button can never commit a change.
    if confirming {
      let action = "visibility-apply";
      let tip =
        format!("Apply visibility to the edit    Changes exports · One undo step\n{detail}");
      let check = icon_button(action, Icon::Check, true, tip)
        .size(px(23.))
        .on_click(cx.listener(|v, _, w, cx| {
          v.apply_visibility(cx);
          v.focus_player(w, cx);
        }));
      row
        .child(measured(self, action, check))
        .child(div().w(px(23.)).flex_none())
    } else {
      let action = "visibility-edit";
      let tip = format!("Review visibility before applying to the edit    Preview only\n{detail}");
      let pencil = icon_button(action, Icon::Edit, false, tip)
        .size(px(23.))
        .on_click(cx.listener(|v, _, w, cx| {
          v.tape.layers.confirm_visibility = v.can_apply_visibility();
          v.focus_player(w, cx);
          cx.notify();
        }));
      row.child(measured(self, action, pencil))
    }
  }
}
