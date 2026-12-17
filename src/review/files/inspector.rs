//! Navigate the ranges linked to a full recording without leaving Files.
use super::{view::size_label, *};
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Inspector {
  #[default]
  Clips,
  Shots,
  Markers,
}

impl Review {
  pub(in crate::review) fn select_file_inspector(
    &mut self,
    panel: Inspector,
    cx: &mut Context<Self>,
  ) {
    self.files.inspector = panel;
    self.files.shot_focus.set(None);
    self.files.marker_focus.set(None);
    self.files.focus.set(None);
    cx.notify();
  }

  fn file_inspector_tabs(&self, file: &SourceFile, cx: &Context<Self>) -> Div {
    let tab = |id: &'static str, panel: Inspector, title: &str, count: usize, tip: &'static str| {
      let active = self.files.inspector == panel;
      let color = match panel {
        Inspector::Clips => ACCENT,
        Inspector::Shots => projects::USED,
        Inspector::Markers => TRANSITION,
      };
      let label = format!("{tip} · {count}");
      let button = tab_button(id, format!("{title}  {count}"), active)
        .when(active, |d| {
          d.border_color(rgb(color)).text_color(rgb(color))
        })
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .tooltip(hint(label))
        .flex_1()
        .px(px(2.))
        .h_full()
        .on_click(cx.listener(move |v, _, w, cx| {
          v.select_file_inspector(panel, cx);
          v.focus_player(w, cx);
        }));
      #[cfg(feature = "visual-tests")]
      let button = button.when(self.offscreen && panel == Inspector::Markers, |d| {
        d.child(self.measure_file_button(control::FileButton::MarkerTab, 0))
      });
      button
    };
    div()
      .flex()
      .flex_none()
      .h(px(34.))
      .border_b_1()
      .border_color(rgb(BASE))
      .child(tab(
        "file-inspector-clips",
        Inspector::Clips,
        "Clips",
        file.clips.len(),
        "Show saved ranges",
      ))
      .when(self.project.is_some(), |bar| {
        bar.child(tab(
          "file-inspector-uses",
          Inspector::Shots,
          if self.files.layers().is_empty() {
            "Shots"
          } else {
            "Uses"
          },
          self.files.use_count(),
          "Show shots and layers in working timelines",
        ))
      })
      .child(tab(
        "file-inspector-markers",
        Inspector::Markers,
        "Markers",
        file.markers.len(),
        "Show clip markers in recording order",
      ))
  }

  pub(in crate::review) fn linked_index(&self, id: &str) -> Result<usize, String> {
    self
      .files
      .selected()
      .and_then(|file| {
        file
          .clips
          .iter()
          .copied()
          .find(|&i| self.library.clips[i].segment_id == id)
      })
      .ok_or_else(|| "The selected file does not contain that clip.".into())
  }

  // An exact mark wins. Otherwise prefer the most specific action over a
  // longer take containing it. A newly saved alternative wins equal spans.
  pub(in crate::review) fn file_clip_at(&self, file: &SourceFile, at: u64) -> Option<usize> {
    let marked = self.files.marked_range(file);
    let saved = self
      .files
      .creation
      .as_ref()
      .filter(|c| !c.pending && c.error.is_none());
    file
      .clips
      .iter()
      .copied()
      .filter(|&i| {
        let c = &self.library.clips[i];
        (c.start_ms..c.end_ms).contains(&at)
      })
      .min_by_key(|&i| {
        let c = &self.library.clips[i];
        (
          marked != Some(&(c.start_ms..c.end_ms)),
          c.end_ms - c.start_ms,
          saved.is_none_or(|job| job.clip_id != c.segment_id),
        )
      })
  }

  pub(super) fn clip_at_marks(&self) -> Option<usize> {
    let file = self.files.selected()?;
    let range = self.files.marked_range(file)?;
    let i = self.file_clip_at(file, range.start)?;
    let c = &self.library.clips[i];
    (c.start_ms == range.start && c.end_ms == range.end).then_some(i)
  }

  pub(in crate::review) fn active_file_clip(&self) -> Option<usize> {
    if !self.snapshot.ready {
      return None;
    }
    self.file_clip_at(self.files.selected()?, self.file_time())
  }

  pub(super) fn mark_file_clip(
    &mut self,
    index: usize,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let clip = self.linked_clip(index)?;
    self.mark_file_range(clip.start_ms..clip.end_ms, cx)
  }

  pub(super) fn mark_file_range(
    &mut self,
    range: Range<u64>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if !self.snapshot.ready || self.scrub.is_some() {
      return Err("Wait for a playable recording.".into());
    }
    let start = self.snapshot.start_ms.max(range.start);
    let end = self.snapshot.end_ms.min(range.end);
    if start >= end {
      return Err("This range falls outside the loaded video track.".into());
    }
    self.replace_source_marks(
      marks::Marks {
        start: Some(start),
        end: Some(end),
      },
      cx,
    );
    Ok(())
  }

  fn file_details(&self, file: &SourceFile, height: Pixels) -> Stateful<Div> {
    let filename_time = file
      .filename_time
      .as_ref()
      .map(|date| format!("Filename time   {date}"));
    let created = file
      .path
      .as_deref()
      .and_then(|p| self.thumbnails.file_info(p))
      .and_then(columns::created)
      .map(|date| format!("Created   {date} UTC"));
    let dates = [filename_time, created].into_iter().flatten();
    let mut info = vec![size_label(file)];
    if let Some([w, h]) = self.files.dimensions {
      info.push(format!("{w} × {h}"));
    }
    if self.snapshot.ready {
      info.push(format_time(self.snapshot.end_ms - self.snapshot.start_ms));
    }
    let info = info.join("   ");
    let details = div().id("file-details").flex().flex_col().flex_none();
    // On a short screen the filename is already visible above the viewer.
    // Keep the list usable with File Tape and the waveform both open.
    let compact = height
      < px(if self.files.file_tape_enabled() {
        775.
      } else {
        665.
      });
    let details = if compact {
      let text = std::iter::once(file.name.clone())
        .chain(dates)
        .chain(std::iter::once(info.clone()))
        .collect::<Vec<_>>()
        .join("\n");
      details
        .aria_label(text.clone())
        .tooltip(hint(text))
        .px_3()
        .py_1()
    } else {
      details
        .p_3()
        .gap_1()
        .child(source_label(&file.name))
        .children(dates.map(|line| {
          div()
            .truncate()
            .text_color(rgb(MUTED))
            .text_size(px(11.))
            .child(line)
        }))
    };
    details.child(div().truncate().text_color(rgb(MUTED)).child(info))
  }

  pub(in crate::review) fn file_inspector(
    &self,
    width: u16,
    window: &Window,
    cx: &Context<Self>,
  ) -> Div {
    let panel = div()
      .flex_none()
      .flex()
      .flex_col()
      .w(px(f32::from(width)))
      .overflow_hidden()
      .bg(rgb(PANEL))
      .border_l_1()
      .border_color(rgb(BASE));
    if let Some(form) = self.files.form() {
      return panel.child(self.clip_form_panel(form, window, cx));
    }
    let panel = panel.child(
      section_header("File Inspector").child(self.review_clips_button(ReviewScope::Current, cx)),
    );
    let Some(file) = self.files.selected() else {
      return panel;
    };
    let n = file.clips.len();
    let panel = panel
      .child(self.file_details(file, window.viewport_size().height))
      .children(self.clip_creation_notice(file, cx))
      .child(self.file_inspector_tabs(file, cx));
    if self.files.inspector == Inspector::Markers {
      return self.file_marker_list(file, panel, cx);
    }
    if self.files.inspector == Inspector::Shots && self.project.is_some() {
      return self.file_use_list(panel, cx);
    }
    let active = self
      .active_file_clip()
      .and_then(|index| file.clips.iter().position(|&i| i == index));
    if self.files.focus.replace(active) != active
      && let Some(row) = active
    {
      self
        .files
        .segments
        .scroll_to_item(row, ScrollStrategy::Nearest);
    }
    let entity = cx.entity();
    let rows = uniform_list("file-clips", n, move |range, _, cx| {
      let state = entity.read(cx);
      range
        .filter_map(|row| {
          let index = *state.files.selected()?.clips.get(row)?;
          let clip = &state.library.clips[index];
          let selected = active == Some(row);
          let weak = entity.downgrade();
          let jump = weak.clone();
          let mark = weak.clone();
          let marked = state.files.marked_range(state.files.selected()?)
            == Some(&(clip.start_ms..clip.end_ms));
          let quality = clip.reviewed_quality()?;
          let start = clip.start_ms;
          let generation = state.media_generation;
          Some(
            div()
              .w_full()
              .h(px(72.))
              .flex()
              .items_center()
              .gap(px(2.))
              .px_2()
              .border_b_1()
              .border_color(rgb(BASE))
              .bg(rgb(if selected { SELECTED } else { PANEL }))
              .child(
                div()
                  .id(("file-clip", index))
                  .flex_1()
                  .min_w(px(0.))
                  .flex()
                  .flex_col()
                  .gap(px(1.))
                  .cursor_pointer()
                  .hover(|d| d.text_color(rgb(ACCENT)))
                  .role(gpui::Role::Button)
                  .aria_label(format!("Open clip · {}", clip.description))
                  .tooltip(hint(format!(
                    "Open clip · {}\n{} · {}/5 · {}",
                    clip.description, clip.segment_id, quality.score, quality.reason
                  )))
                  .child(div().truncate().child(clip.description.clone()))
                  .child(
                    timecode(format!(
                      "{} – {}",
                      format_time(start),
                      format_time(clip.end_ms)
                    ))
                    .text_size(px(10.))
                    .text_color(rgb(ACCENT)),
                  )
                  .child(
                    div()
                      .truncate()
                      .text_color(rgb(MUTED))
                      .text_size(px(11.))
                      .child(format!("{}/5  ·  {}", quality.score, clip.segment_id)),
                  )
                  .on_click(move |_, w, cx| {
                    let _ = weak.update(cx, |v, cx| {
                      if v.media_generation != generation {
                        return;
                      }
                      let result = v.clip_from_file(index, cx);
                      v.finish_navigation(result, w, cx);
                    });
                  }),
              )
              .when(state.snapshot.ready, |d| {
                d.child(
                  icon_button(
                    ("locate-clip", index),
                    Icon::Match,
                    false,
                    "Show this range in the recording and seek to its start",
                  )
                  .w(px(25.))
                  .on_click(move |_, w, cx| {
                    let _ = jump.update(cx, |v, cx| {
                      if v.media_generation != generation {
                        return;
                      }
                      let result = v.locate_file_clip(index, cx);
                      v.finish_navigation(result, w, cx);
                    });
                  }),
                )
                .child(
                  icon_button(
                    ("mark-file-clip", index),
                    Icon::MarkRange,
                    marked,
                    if selected {
                      "Use clip as source In and Out    X"
                    } else {
                      "Use clip as source In and Out"
                    },
                  )
                  .w(px(25.))
                  .on_click(move |_, w, cx| {
                    let _ = mark.update(cx, |v, cx| {
                      if v.media_generation != generation {
                        return;
                      }
                      let result = v.mark_file_clip(index, cx);
                      v.finish_navigation(result, w, cx);
                    });
                  }),
                )
              }),
          )
        })
        .collect()
    })
    .track_scroll(&self.files.segments)
    .flex_1()
    .min_h(px(0.));
    panel
      .when(n == 0, |p| {
        p.child(
          div()
            .p_3()
            .text_color(rgb(MUTED))
            .child("No clips from this recording."),
        )
      })
      .child(rows)
  }
}
