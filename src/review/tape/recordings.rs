//! Jump between adjacent recordings in the current filtered clip order.
use super::{map::RecordingSection, *};
use serde_json::{Value, json};

#[derive(serde::Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::review) enum SourceRequest {
  Overview {
    offset: Option<usize>,
    limit: Option<usize>,
  },
  Skim {
    tape_ms: Option<u64>,
  },
  #[cfg(feature = "visual-tests")]
  TestPointer {
    anchor: Option<f32>,
    click: Option<bool>,
  },
  FrameRecording {
    section: usize,
  },
}

impl Review {
  fn source_overview(&self, window: &Window) -> Option<density::Overview> {
    if !self.tape.enabled || self.current_recording().is_none() {
      return None;
    }
    let size = window.viewport_size();
    let pool = self.panel_layout(size.width).media_pool;
    Some(density::Overview::new(
      &self.tape.map,
      self.projected_viewport(),
      (f32::from(size.width) - f32::from(pool) - 36.).max(1.),
      size.height < px(650.),
      !self.waveforms.hidden && self.source_dir.is_some(),
    ))
  }

  pub(in crate::review) fn source_overview_state(&self, window: &Window) -> Value {
    let Some(overview) = self.source_overview(window) else {
      return Value::Null;
    };
    json!({
      "detail":overview.detail, "lane":overview.lane,
      "visible_clips":overview.rows.len(), "visible_sections":overview.sections.len(),
      "first_section":overview.sections.into_iter().next(),
    })
  }

  pub(super) fn frame_recording(
    &mut self,
    number: usize,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if self.loading || self.scrub.is_some() || self.tape.dragging() {
      return Err("Finish loading or dragging before framing a recording.".into());
    }
    if !self.tape.enabled || self.current_recording().is_none() {
      return Err("Open Source Tape in Clips first.".into());
    }
    let map = &self.tape.map;
    let section = map.recording(number).ok_or("Unknown recording section.")?;
    let range = map.recording_range(&section);
    self.clear_skim(cx);
    self.tape.viewport.focus(range.start, range.end);
    self.tape.detached = !self.tape.viewport.contains(self.tape_position());
    self.tape.hover_ms = None;
    self.focus_player(window, cx);
    cx.notify();
    Ok(())
  }

  pub(in crate::review) fn agent_source_tape(
    &mut self,
    request: SourceRequest,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    match request {
      SourceRequest::Skim { tape_ms } => {
        if !self.tape.enabled || self.current_recording().is_none() {
          return Err("Open Source Tape in Clips first.".into());
        }
        self.skim_tape(tape_ms, true, cx)?;
        Ok(self.tape_skim_state())
      }
      #[cfg(feature = "visual-tests")]
      SourceRequest::TestPointer { anchor, click } => {
        self.test_tape_pointer(anchor, click.unwrap_or(false), window, cx)?;
        Ok(Value::Null)
      }
      SourceRequest::FrameRecording { section } => {
        self.frame_recording(section, window, cx)?;
        Ok(self.source_overview_state(window))
      }
      SourceRequest::Overview { offset, limit } => {
        let overview = self
          .source_overview(window)
          .ok_or("Open Source Tape in Clips first.")?;
        let offset = offset.unwrap_or(0);
        let limit = limit.unwrap_or(100);
        if !(1..=500).contains(&limit) {
          return Err("Use a page size of 1 to 500 sections.".into());
        }
        let map = &self.tape.map;
        let total = map.recording_count();
        let sections: Vec<_> = (offset..total)
          .take(limit)
          .filter_map(|index| {
            let section = map.recording(index + 1)?;
            let clip = self.clip_at(self.visible[section.first]);
            Some(json!({
              "section":section.number, "source_file":clip.recording_name(),
              "first_clip_id":clip.segment_id,
              "clip_count":section.next.unwrap_or(self.visible.len()) - section.first,
              "tape_range":map.recording_range(&section),
              "visible":overview.sections.contains(&section.number),
            }))
          })
          .collect();
        let samples: Vec<_> = overview
          .bands(map)
          .into_iter()
          .flat_map(|band| band.tiles)
          .filter_map(|tile| {
            let (row, source_ms) = map.at(tile.source_ms)?;
            Some(json!({
              "tape_ms":tile.source_ms, "source_ms":source_ms,
              "clip_id":self.clip_at(self.visible[row]).segment_id,
              "section":map.recording_section(row)?.number,
            }))
          })
          .collect();
        Ok(json!({
          "total":total, "offset":offset, "sections":sections, "samples":samples,
          "overview":self.source_overview_state(window),
        }))
      }
    }
  }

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
