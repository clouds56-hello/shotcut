//! Jump between adjacent recordings in the current filtered clip order.
use super::{map::RecordingSection, *};
use serde_json::{Value, json};

impl Review {
  fn current_recording(&self) -> Option<RecordingSection> {
    if self.preview.is_some() || self.files.active() {
      return None;
    }
    self.tape.map.recording_section(self.current_row()?)
  }

  pub(in crate::review) fn recording_state(&self) -> Value {
    let Some(section) = self.current_recording() else {
      return Value::Null;
    };
    let clip = |row: usize| self.clip_at(self.visible[row]);
    let id = |row| &clip(row).segment_id;
    json!({
      "source_file":clip(section.first).recording_name(),
      "section":section.number, "section_count":section.count,
      "tape_range":self.tape.map.recording_range(&section),
      "first_clip_id":id(section.first),
      "previous_clip_id":section.previous.map(id),
      "next_clip_id":section.next.map(id),
    })
  }

  pub(in crate::review) fn jump_recording(
    &mut self,
    forward: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if self.loading || self.scrub.is_some() || self.tape.dragging() {
      return Err("Finish loading or dragging before changing recordings.".into());
    }
    let section = self
      .current_recording()
      .ok_or("Select a clip in Clips first.")?;
    let row = if forward {
      section.next
    } else {
      section.previous
    }
    .ok_or("No adjacent recording in the filtered clips.")?;
    let start = self.clip_at(self.visible[row]).start_ms;
    self.focus_player(window, cx);
    self.seek_row(row, start, 0., cx);
    Ok(())
  }

  pub(in crate::review) fn recording_controls(
    &self,
    width: Pixels,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let section = self.current_recording().filter(|s| s.count > 1)?;
    let button = |forward: bool, target: Option<usize>| {
      let (id, icon, title, key) = if forward {
        ("next-recording", Icon::Next, "Next recording", "⌥↓")
      } else {
        (
          "previous-recording",
          Icon::Previous,
          "Previous recording",
          "⌥↑",
        )
      };
      let tip = match target {
        Some(row) => format!(
          "{title}    {key}  ·  {}",
          self.clip_at(self.visible[row]).recording_name()
        ),
        None => format!("{title}    {key}"),
      };
      let enabled = target.is_some() && !self.loading;
      let button = icon_button(id, icon, false, tip).w(px(22.)).when_else(
        enabled,
        |b| {
          b.on_click(cx.listener(move |v, _, w, cx| {
            let _ = v.jump_recording(forward, w, cx);
          }))
        },
        |b| b.opacity(0.35).cursor_default(),
      );
      #[cfg(feature = "visual-tests")]
      let button = button.when(self.offscreen && enabled, |b| {
        let control = if forward {
          control::FileButton::NextRecording
        } else {
          control::FileButton::PreviousRecording
        };
        b.child(self.measure_file_button(control, 0))
      });
      button
    };
    let name = self.current()?.recording_name();
    let tip = format!(
      "Frame this recording on the Source Tape    {} of {}  ·  {name}",
      section.number, section.count
    );
    let wide = width >= px(590.) || (section.count < 100 && self.visible.len() < 1000);
    let counter = icon_button("recording-counter", Icon::MatchFile, false, tip)
      .w_auto()
      .px(px(2.))
      .gap(px(2.))
      .text_size(px(11.))
      .when(wide, |d| {
        d.child(format!("{}/{}", section.number, section.count))
      })
      .on_click(cx.listener(|v, _, window, cx| {
        if !v.tape.enabled {
          v.toggle_tape(window, cx);
        }
        v.zoom_tape(Zoom::Recording, window, cx)
      }));
    #[cfg(feature = "visual-tests")]
    let counter = counter.when(self.offscreen, |b| {
      b.child(self.measure_file_button(control::FileButton::ZoomRecording, 0))
    });
    Some(
      div()
        .flex()
        .flex_none()
        .items_center()
        .child(button(false, section.previous))
        .child(counter)
        .child(button(true, section.next))
        .child(div().h(px(15.)).w(px(1.)).bg(rgb(BORDER))),
    )
  }
}
