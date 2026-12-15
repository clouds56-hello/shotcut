//! A skim is a temporary picture. It never seeks the transport or changes
//! which clip owns the inspector, marks, or copied references.
use super::*;
use serde_json::{Value, json};

impl Review {
  fn tape_skim_point(&self, tape_ms: u64) -> Option<(usize, u64)> {
    if !self.tape.enabled
      || self.files.active()
      || self.preview.is_some()
      || tape_ms >= self.tape.map.duration_ms()
    {
      return None;
    }
    let (row, at) = self.tape.map.at(tape_ms)?;
    Some((*self.visible.get(row)?, at))
  }

  pub(super) fn skim_tape(
    &mut self,
    time: Option<u64>,
    agent: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if !agent && self.skim.pinned() {
      return Ok(());
    }
    let Some(time) = time else {
      if self.skim.tape_target().is_some() {
        self.clear_skim(cx);
      }
      return Ok(());
    };
    let (index, at) = self
      .tape_skim_point(time)
      .ok_or("Choose a time inside the Clips tape.")?;
    self.start_tape_skim(skim::Item::Tape(index), at, agent, cx)
  }

  pub(in crate::review) fn tape_skim_at_pointer(&self) -> bool {
    self
      .tape
      .hover
      .map(Hover::time)
      .and_then(|t| self.tape_skim_point(t))
      == self.skim.tape_target()
  }

  pub(super) fn tape_skim_time(&self) -> Option<u64> {
    let (index, source_ms) = self.skim.tape_target()?;
    let row = self.tape.map.row(index)?;
    self.tape.map.position(row, source_ms)
  }

  pub(in crate::review) fn tape_skim_state(&self) -> Value {
    let Some((index, requested)) = self.skim.tape_target() else {
      return Value::Null;
    };
    let map = &self.tape.map;
    let Some(row) = map.row(index) else {
      return Value::Null;
    };
    let clip = self.clip_at(index);
    let frame = self
      .viewer_skim()
      .filter(|f| f.item == skim::Item::Tape(index));
    json!({
      "tape_ms":map.position(row, requested),
      "displayed_tape_ms":frame.and_then(|p| map.position(row, p.source_ms)),
      "section":map.recording_section(row).map(|s|s.number),
      "clip_id":clip.segment_id, "source_file":clip.recording_name(),
      "requested_ms":requested, "source_ms":frame.map(|f|f.source_ms),
      "pending":self.skim.busy(), "ready":frame.is_some(),
      "error":self.skim.failed(), "pinned":self.skim.pinned(),
    })
  }

  pub(in crate::review) fn tape_skim_caption(
    &self,
    index: usize,
    source_ms: u64,
    cx: &Context<Self>,
  ) -> Div {
    let Some(row) = self.tape.map.row(index) else {
      return div();
    };
    let time = self.tape.map.position(row, source_ms).unwrap_or_default();
    let Some(section) = self.tape.map.recording_section(row) else {
      return div();
    };
    let clip = self.clip_at(index);
    div()
      .flex_none()
      .flex()
      .items_center()
      .h(px(40.))
      .px_2()
      .gap_2()
      .bg(rgb(SELECTED))
      .child(Icon::MatchFile.glyph(ACCENT).size(px(15.)))
      .child(
        div()
          .flex_none()
          .text_color(rgb(ACCENT))
          .child(format!("{} / {}", section.number, section.count)),
      )
      .child(Icon::Filmstrip.glyph(ACCENT).size(px(15.)))
      .child(div().flex_none().text_color(rgb(ACCENT)).child(format!(
        "{} / {}",
        row + 1,
        self.visible.len()
      )))
      .child(
        div()
          .flex_1()
          .min_w(px(0.))
          .truncate()
          .child(clip.description.clone()),
      )
      .when(self.skim.pinned(), |bar| {
        bar
          .child(
            icon_button(
              "open-tape-skim",
              Icon::OpenVersion,
              false,
              "Go to the preview frame",
            )
            .map(|button| {
              #[cfg(feature = "visual-tests")]
              let button = button.when(self.offscreen, |b| {
                b.child(self.measure_file_button(control::FileButton::OpenTapeSkim, 0))
              });
              button
            })
            .on_click(cx.listener(move |v, _, window, cx| {
              if v.skim.pinned()
                && v
                  .viewer_skim()
                  .is_some_and(|f| f.item == skim::Item::Tape(index) && f.source_ms == source_ms)
              {
                v.clear_skim(cx);
                v.seek_tape(time, 0., cx);
                v.focus_player(window, cx);
              }
            })),
          )
          .child(
            icon_button(
              "end-tape-skim",
              Icon::Close,
              false,
              "Return to the playhead    Esc",
            )
            .map(|button| {
              #[cfg(feature = "visual-tests")]
              let button = button.when(self.offscreen, |b| {
                b.child(self.measure_file_button(control::FileButton::EndTapeSkim, 0))
              });
              button
            })
            .on_click(cx.listener(|v, _, _, cx| v.clear_skim(cx))),
          )
      })
  }
}
