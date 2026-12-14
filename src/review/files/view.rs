use super::super::transport::Transport;
use super::*;
use gpui::{Focusable, KeyDownEvent, ObjectFit, img};

fn size_label(file: &SourceFile) -> String {
  match file.bytes {
    Some(n) if n >= 1_000_000_000 => format!("{:.2} GB", n as f64 / 1e9),
    Some(n) => format!("{:.1} MB", n as f64 / 1e6),
    None if file.path.is_none() => "Offline".into(),
    None => "Unknown size".into(),
  }
}

pub(in crate::review) fn count_label(n: usize) -> String {
  match n {
    0 => "No clips".into(),
    1 => "1 clip".into(),
    _ => format!("{n} clips"),
  }
}

impl Review {
  fn finish_navigation(
    &mut self,
    result: Result<(), String>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    match result {
      Ok(()) => self.focus_player(window, cx),
      Err(message) => self.drafts.error = Some(message),
    }
    cx.notify();
  }

  fn show_clips(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let allowed = self.can_navigate_project();
    if allowed.is_ok() {
      self.show_library(cx);
      self.panels.show_pool();
      self.notes.open = false;
    }
    self.finish_navigation(allowed, window, cx);
  }

  pub(in crate::review) fn library_tabs(&self, compact: bool, cx: &Context<Self>) -> Div {
    let tab = |id: &'static str, label: &'static str, count: usize, active: bool| {
      tab_button(
        id,
        if compact {
          label.into()
        } else {
          format!("{label}   {count}")
        },
        active,
      )
      .h(px(37.))
      .flex_none()
    };
    div()
      .flex_none()
      .flex()
      .items_center()
      .gap(px(2.))
      .child(
        tab(
          "project-files",
          "Files",
          self.files.count(),
          self.files.active(),
        )
        .tooltip(hint("Browse full source recordings"))
        .on_click(cx.listener(|v, _, w, cx| {
          let result = v.open_files(None, cx);
          if result.is_ok() {
            v.panels.show_pool()
          }
          v.finish_navigation(result, w, cx);
        })),
      )
      .child(
        tab(
          "project-library",
          "Clips",
          self.library.clips.len(),
          self.preview.is_none() && !self.files.active(),
        )
        .tooltip(hint("Browse selected ranges from source files"))
        .on_click(cx.listener(|v, _, w, cx| v.show_clips(w, cx))),
      )
  }

  pub(in crate::review) fn file_match_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    self.current()?;
    Some(
      icon_button(
        "match-file",
        Icon::MatchFile,
        false,
        "Show this frame in the full recording",
      )
      .on_click(cx.listener(|v, _, w, cx| {
        if let Some((i, t)) = v.matched_file() {
          let result = v.open_files(Some((i, Some(t))), cx);
          v.finish_navigation(result, w, cx);
        }
      })),
    )
  }

  pub(in crate::review) fn file_tools(
    &self,
    pool: bool,
    inspector: bool,
    cx: &Context<Self>,
  ) -> Div {
    div()
      .flex()
      .items_center()
      .flex_none()
      .gap_1()
      .child(
        icon_button(
          "refresh-files",
          Icon::Refresh,
          self.loading,
          "Rescan source folder    ⌘R",
        )
        .on_click(cx.listener(|v, _, _, cx| v.refresh_files(cx))),
      )
      .child(
        icon_button(
          "cinema",
          Icon::Cinema,
          self.panels.cinema,
          "Toggle cinema view    F",
        )
        .on_click(cx.listener(|v, _, w, cx| v.toggle_cinema(w, cx))),
      )
      .child(self.panel_buttons(pool, inspector, cx))
  }

  pub(in crate::review) fn file_key(
    &mut self,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let key = &event.keystroke;
    if self
      .file_search
      .read(cx)
      .focus_handle(cx)
      .is_focused(window)
    {
      if self.file_search.read(cx).is_composing() || event.is_held {
        return;
      }
      match key.key.as_str() {
        "escape" => self.clear_file_query(cx),
        "enter" => {}
        _ => return,
      }
      self.focus_player(window, cx);
    } else if !self.viewer_shortcut(event, cx) && !self.source_shortcut(event, window, cx) {
      let m = &key.modifiers;
      if m.control || m.platform {
        return;
      }
      let zoom = match (key.key.as_str(), m.shift, m.alt) {
        ("+" | "=", _, false) => Some(tape::Zoom::In),
        ("-", false, false) => Some(tape::Zoom::Out),
        ("z", true, false) => Some(tape::Zoom::Fit),
        ("z", false, true) => Some(tape::Zoom::Frames),
        ("z", false, false) => Some(tape::Zoom::Clip),
        _ => None,
      };
      if let Some(zoom) = zoom {
        self.zoom_file(zoom, window, cx);
        cx.stop_propagation();
        return;
      }
      if m.alt || m.shift {
        return;
      }
      match key.key.as_str() {
        "escape" if self.panels.cinema => self.toggle_cinema(window, cx),
        "escape" => self.show_clips(window, cx),
        "up" => self.move_file(-1, cx),
        "down" => self.move_file(1, cx),
        "left" => self.transport(Transport::StepBack, window, cx),
        "right" => self.transport(Transport::StepForward, window, cx),
        "j" if !event.is_held => self.transport(Transport::Reverse, window, cx),
        "k" => self.transport(Transport::Stop, window, cx),
        "l" if !event.is_held => self.transport(Transport::Forward, window, cx),
        "home" | "end" => {
          let _ = self.seek_file(
            if key.key == "home" {
              self.snapshot.start_ms
            } else {
              self.snapshot.end_ms
            },
            cx,
          );
        }
        "f" if !event.is_held => self.toggle_cinema(window, cx),
        _ => return,
      }
    }
    cx.stop_propagation();
  }

  pub(in crate::review) fn file_header(&self, inspector: bool, cx: &Context<Self>) -> Div {
    section_header("Source")
      .when_some(self.files.selected(), |bar, file| {
        bar
          .child(source_label(&file.name).flex_1().text_color(rgb(MUTED)))
          .when(!inspector && !file.clips.is_empty(), |bar| {
            bar.child(
              icon_button(
                "show-file-clips",
                Icon::List,
                false,
                format!("Show {} in this file", count_label(file.clips.len())),
              )
              .on_click(cx.listener(|v, _, w, cx| {
                v.set_panels(None, Some(true));
                v.focus_player(w, cx);
                cx.notify();
              })),
            )
          })
      })
      .when(self.snapshot.ready, |bar| {
        bar.child(timecode(format_time(self.file_time())).text_color(rgb(ACCENT)))
      })
  }

  pub(in crate::review) fn file_pool(&self, width: u16, cx: &Context<Self>) -> Div {
    let entity = cx.entity();
    let rows = uniform_list(
      "source-files",
      self.files.visible_count(),
      move |range, window, cx| {
        let state = entity.read(cx);
        range
          .filter_map(|row| {
            let &i = state.files.visible.get(row)?;
            let file = state.files.sources.items.get(i)?;
            let selected = state.files.selected == Some(i);
            let picture = file
              .path
              .as_deref()
              .and_then(|p| state.thumbnails.file_poster(p, window, cx));
            let weak = entity.downgrade();
            let generation = state.load_generation;
            Some(
              div()
                .id(("source-file", i))
                .h(px(64.))
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .border_b_1()
                .border_color(rgb(BASE))
                .cursor_pointer()
                .bg(rgb(if selected { SELECTED } else { PANEL }))
                .hover(|d| d.bg(rgb(if selected { 0x2b5151 } else { RAISED })))
                .tooltip(hint(file.name.clone()))
                .child(
                  div()
                    .flex_none()
                    .relative()
                    .w(px(84.))
                    .h(px(48.))
                    .bg(rgb(BASE))
                    .overflow_hidden()
                    .when_some(picture, |d, p| {
                      d.child(img(p).size_full().object_fit(ObjectFit::Cover))
                    })
                    .when(state.files.selections.contains_key(&file.name), |d| {
                      d.child(
                        div()
                          .absolute()
                          .bottom_0()
                          .left_0()
                          .right_0()
                          .h(px(3.))
                          .bg(rgb(ACCENT)),
                      )
                    }),
                )
                .child(
                  div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(source_label(&file.name).text_color(rgb(if selected {
                      ACCENT
                    } else {
                      TEXT
                    })))
                    .child(
                      div()
                        .text_size(px(11.))
                        .text_color(rgb(if file.path.is_none() {
                          TRANSITION
                        } else {
                          MUTED
                        }))
                        .truncate()
                        .child(format!(
                          "{}   ·   {}",
                          size_label(file),
                          count_label(file.clips.len())
                        )),
                    ),
                )
                .on_click(move |_, w, cx| {
                  let _ = weak.update(cx, |v, cx| {
                    if v.load_generation != generation
                      || !v.files.active()
                      || v.files.visible.get(row) != Some(&i)
                    {
                      return;
                    }
                    let result = v.open_files(Some((i, None)), cx);
                    v.finish_navigation(result, w, cx);
                  });
                }),
            )
          })
          .collect()
      },
    )
    .track_scroll(&self.files.scroll)
    .flex_1()
    .min_h(px(0.));
    let scope = |id: &'static str, label: String, empty: bool| {
      tab_button(id, label, self.files.unclipped == empty)
        .flex_1()
        .on_click(cx.listener(move |v, _, w, cx| {
          v.files.unclipped = empty;
          v.filter_files(cx);
          v.focus_player(w, cx);
        }))
    };
    div()
      .flex_none()
      .w(px(f32::from(width)))
      .bg(rgb(PANEL))
      .border_r_1()
      .border_color(rgb(BASE))
      .flex()
      .flex_col()
      .overflow_hidden()
      .child(
        section_header("Source Files").child(
          div()
            .text_color(rgb(MUTED))
            .child(self.files.visible_count().to_string()),
        ),
      )
      .child(
        div()
          .flex()
          .items_center()
          .gap_1()
          .px_2()
          .my_2()
          .flex_none()
          .child(div().flex_1().min_w(px(0.)).child(self.file_search.clone()))
          .when(!self.file_search.read(cx).query().is_empty(), |d| {
            d.child(
              icon_button("clear-file-query", Icon::Close, false, "Clear file search").on_click(
                cx.listener(|v, _, w, cx| {
                  v.clear_file_query(cx);
                  v.focus_player(w, cx);
                }),
              ),
            )
          }),
      )
      .child(
        div()
          .flex()
          .flex_none()
          .border_b_1()
          .border_color(rgb(BASE))
          .child(scope(
            "all-files",
            format!("All   {}", self.files.count()),
            false,
          ))
          .child(scope(
            "unclipped",
            format!("No clips   {}", self.files.unclipped_count()),
            true,
          )),
      )
      .when_some(self.files.sources.error.as_ref(), |d, e| {
        d.child(div().p_2().text_color(rgb(TRANSITION)).child(e.clone()))
      })
      .when(self.files.visible.is_empty(), |d| {
        d.child(
          div()
            .p_3()
            .text_color(rgb(MUTED))
            .child(if self.files.count() == 0 {
              "No video files in the media folder."
            } else {
              "No matching files."
            }),
        )
      })
      .child(rows)
  }

  pub(in crate::review) fn file_inspector(&self, width: u16, cx: &Context<Self>) -> Div {
    let panel = div()
      .flex_none()
      .flex()
      .flex_col()
      .w(px(f32::from(width)))
      .overflow_hidden()
      .bg(rgb(PANEL))
      .border_l_1()
      .border_color(rgb(BASE))
      .child(section_header("File Inspector"));
    let Some(file) = self.files.selected() else {
      return panel;
    };
    let n = file.clips.len();
    let at = self.file_time();
    let active = file.clips.iter().position(|&i| {
      let c = &self.library.clips[i];
      self.snapshot.ready && (c.start_ms..c.end_ms).contains(&at)
    });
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
          let start = clip.start_ms;
          let generation = state.media_generation;
          Some(
            div()
              .w_full()
              .h(px(72.))
              .flex()
              .items_center()
              .gap_1()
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
                  .tooltip(hint(format!("Open clip · {}", clip.description)))
                  .child(div().truncate().child(clip.segment_id.clone()))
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
                      .child(clip.description.clone()),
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
                    "Seek to clip start in this file",
                  )
                  .on_click(move |_, w, cx| {
                    let _ = jump.update(cx, |v, cx| {
                      if v.media_generation != generation {
                        return;
                      }
                      let result = v.seek_file(start, cx);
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
      .child(
        div()
          .flex()
          .flex_col()
          .flex_none()
          .p_3()
          .gap_1()
          .child(source_label(&file.name))
          .child(
            div()
              .flex()
              .gap_2()
              .text_color(rgb(MUTED))
              .child(size_label(file))
              .when_some(self.files.dimensions, |d, [w, h]| {
                d.child(format!("{w} × {h}"))
              })
              .when(self.snapshot.ready, |d| {
                d.child(format_time(self.snapshot.end_ms - self.snapshot.start_ms))
              }),
          ),
      )
      .child(section_header("Clips").child(div().text_color(rgb(MUTED)).child(n.to_string())))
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
