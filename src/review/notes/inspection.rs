//! A note can temporarily frame its layer while the inspector replaces
//! the list. Keep that view local to this tape and never store it as a pan.
use super::*;

pub(in crate::review) struct NoteInspection {
  id: String,
  // Freeze the temporary framing across an edit so releasing the mouse
  // doesn't pan back over the exact distance the reviewer just dragged.
  anchor: scene::ProjectedPoint,
}

impl Review {
  pub(super) fn can_inspect_note(&self) -> bool {
    self.preview.is_some()
      && self.note_available()
      && !self.comparing_versions()
      && !self.comparison.active()
      && self.scene_entry.is_none()
      && self.viewer.slide.is_none()
      && self.mesh.is_none()
  }

  pub(super) fn inspect_note(
    &mut self,
    index: usize,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Position, String> {
    if !self.can_inspect_note() {
      return Err("Open a timeline and finish the current operation to inspect a note.".into());
    }
    let item = self
      .notes
      .records
      .get(index)
      .ok_or("The note is unavailable.")?;
    let at = item
      .position(index, &self.tape, self.note_scope())
      .ok_or("This frame is missing or ambiguous in the current sequence.")?;
    let entry = NoteInspection {
      id: item.note.id.clone(),
      anchor: at
        .point
        .ok_or("Choose a note with a point on a current layer.")?,
    };
    self.notes.all |= !item.in_scope(&self.tape, self.note_scope());
    self.close_outputs(cx);
    self.jump_note(at, w, cx);
    self.tape.layers.inspected_note = Some(entry);
    self.set_panels(None, Some(true));
    cx.notify();
    Ok(at)
  }

  // The regular Layers button is also an entry point after a note jump.
  // Only transfer a point on the exact frame the user is reviewing.
  pub(in crate::review) fn show_selected_note_layer(
    &mut self,
    w: &mut Window,
    cx: &mut Context<Self>,
  ) -> bool {
    if self.notes.open
      && self.note_marker().is_some()
      && let Some(index) = self.notes.selected
    {
      return self.inspect_note(index, w, cx).is_ok();
    }
    false
  }

  pub(super) fn inspected_note(&self) -> Option<(&Record, scene::ProjectedPoint)> {
    let inspection = self.tape.layers.inspected_note.as_ref()?;
    if self.notes.open
      || !self.active_panels().inspector
      || self.transport_rate() != 0.
      || self.monitor_view() != crate::render::View::Program
      || self.layer_comparison().is_some()
      || self.output_comparison().is_some()
    {
      return None;
    }
    let index = self.notes.selected?;
    let record = self.notes.records.get(index)?;
    if record.note.id != inspection.id || record.point()?.placement_id != self.scene_target()? {
      return None;
    }
    let pos = record.position(index, &self.tape, self.note_scope())?;
    if pos.point.is_none() || pos.tape_ms != self.scene_time() {
      return None;
    }
    Some((record, inspection.anchor))
  }

  pub(in crate::review) fn inspected_note_point(&self) -> Option<scene::ProjectedPoint> {
    Some(self.inspected_note()?.1)
  }

  pub(in crate::review) fn note_inspector_bar(&self, cx: &Context<Self>) -> Option<Div> {
    let (record, _) = self.inspected_note()?;
    let back = icon_button(
      "note-inspector-return",
      Icon::Notes,
      true,
      "Return to the selected note",
    )
    .relative()
    .on_click(cx.listener(|v, _, w, cx| {
      if let Some(index) = v.notes.selected
        && v.inspected_note().is_some()
      {
        v.tape.layers.move_id = None;
        v.toggle_notes(w, cx);
        v.reveal_note(index);
      }
    }));
    let dismiss = icon_button(
      "note-inspector-dismiss",
      Icon::Close,
      false,
      "Dismiss note and restore the viewer position",
    )
    .relative()
    .on_click(cx.listener(|v, _, _, cx| {
      v.tape.layers.inspected_note = None;
      cx.notify();
    }));
    #[cfg(feature = "visual-tests")]
    let (back, dismiss) = (
      back.child(self.measure_monitor("note-inspector-return")),
      dismiss.child(self.measure_monitor("note-inspector-dismiss")),
    );
    Some(
      div()
        .flex()
        .items_center()
        .flex_none()
        .gap_1()
        .h(px(28.))
        .bg(rgb(RAISED))
        .child(back)
        .child(
          div()
            .id("inspected-note")
            .min_w(px(0.))
            .flex_1()
            .truncate()
            .text_size(px(11.))
            .text_color(rgb(view::GOLD))
            .tooltip(hint(record.note.text.clone()))
            .child(record.note.text.clone()),
        )
        .child(dismiss),
    )
  }
}
