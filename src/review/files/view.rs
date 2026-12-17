use super::super::transport::Transport;
use super::*;
use gpui::{Focusable, KeyDownEvent};

pub(in crate::review) fn byte_label(n: u64) -> String {
  match n {
    0..1000 => format!("{n} B"),
    1000..1_000_000 => format!("{:.1} KB", n as f64 / 1e3),
    1_000_000..1_000_000_000 => format!("{:.1} MB", n as f64 / 1e6),
    _ => format!("{:.2} GB", n as f64 / 1e9),
  }
}

pub(in crate::review) fn size_label(file: &SourceFile) -> String {
  match file.bytes {
    Some(n) => byte_label(n),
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
  pub(in crate::review) fn finish_navigation(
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
      .child(self.assets_button(cx))
  }

  pub(in crate::review) fn file_match_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    if self.current()?.image_sha256.is_some() {
      return None;
    }
    Some(
      icon_button(
        "match-file",
        Icon::MatchFile,
        false,
        "Match this frame and show its range in the full recording    ⌥F",
      )
      .on_click(cx.listener(|v, _, w, cx| {
        let result = v.match_file(cx);
        v.finish_navigation(result, w, cx);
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
          "file-tape",
          Icon::SourceTape,
          self.files.file_tape_enabled(),
          if self.files.file_tape_enabled() {
            "Hide File Tape    T · Stop playback at recording boundaries"
          } else {
            "Show File Tape    T · Play whole recordings in the filtered list"
          },
        )
        .map(|button| {
          #[cfg(feature = "visual-tests")]
          let button = button.when(self.offscreen, |b| {
            b.child(self.measure_file_button(control::FileButton::FileTape, 0))
          });
          button
        })
        .on_click(cx.listener(|v, _, w, cx| {
          v.set_file_tape(!v.files.file_tape_enabled(), cx);
          v.focus_player(w, cx);
        })),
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
    if self.files.sort_open && event.keystroke.key == "escape" {
      self.files.sort_open = false;
      cx.stop_propagation();
      cx.notify();
      return;
    }
    if self.clip_form_key(event, window, cx) {
      return;
    }
    let key = &event.keystroke;
    if self
      .file_marker_search
      .read(cx)
      .focus_handle(cx)
      .is_focused(window)
    {
      if self.file_marker_search.read(cx).is_composing() || event.is_held {
        return;
      }
      match key.key.as_str() {
        "escape" => self.set_file_marker_query(String::new(), cx),
        "enter" => {
          if !self.file_marker_search.read(cx).query().trim().is_empty()
            && let Some(index) = self.file_marker_rows(cx).get(0)
          {
            let _ = self.seek_file_marker(index, false, cx);
          }
        }
        _ => return,
      }
      self.focus_player(window, cx);
      cx.stop_propagation();
      return;
    }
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
    } else if !self.viewer_shortcut(event, window, cx) && !self.source_shortcut(event, window, cx) {
      let m = &key.modifiers;
      if m.control || m.platform {
        return;
      }
      if key.key == "w" && !m.alt {
        if !event.is_held {
          self.toggle_waveforms(m.shift, window, cx);
        }
        cx.stop_propagation();
        return;
      }
      if key.key == "f" && m.shift && !m.alt && !event.is_held {
        self.match_shortcut(window, cx);
        cx.stop_propagation();
        return;
      }
      if m.shift && !m.alt && matches!(key.key.as_str(), "up" | "down") {
        if self.step_file_marker(key.key == "down", window, cx).is_ok() {
          self.focus_player(window, cx);
        }
        cx.stop_propagation();
        return;
      }
      if key.key == "x" && m.shift && !m.alt && self.files.view.origin.is_some() {
        if !event.is_held {
          let result = self.mark_match(cx);
          self.finish_navigation(result, window, cx);
        }
        cx.stop_propagation();
        return;
      }
      if key.key == "b" && m.alt && !m.shift && !event.is_held {
        self.open_marked_clip(window, cx);
        cx.stop_propagation();
        return;
      }
      let zoom = match (key.key.as_str(), m.shift, m.alt) {
        ("+" | "=", _, false) => Some(tape::Zoom::In),
        ("-", false, false) => Some(tape::Zoom::Out),
        ("z", true, false) if !event.is_held => Some(tape::Zoom::ToggleFit),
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
        "x" if !event.is_held => {
          if let Some(index) = self.active_file_clip() {
            let result = self.mark_file_clip(index, cx);
            self.finish_navigation(result, window, cx);
          }
        }
        "t" if !event.is_held => self.set_file_tape(!self.files.file_tape_enabled(), cx),
        "s" if !event.is_held => self.toggle_skim(window, cx),
        "v" if !event.is_held => self.set_file_mode(self.files.mode.other(), cx),
        "up" => self.move_file(-1, cx),
        "down" => self.move_file(1, cx),
        "left" => self.transport(Transport::StepBack, window, cx),
        "right" => self.transport(Transport::StepForward, window, cx),
        "j" if !event.is_held => self.transport(Transport::Reverse, window, cx),
        "k" => self.transport(Transport::Stop, window, cx),
        "l" if !event.is_held => self.transport(Transport::Forward, window, cx),
        "home" | "end" if self.files.file_tape_enabled() => {
          self.file_tape_edge(key.key == "end", cx);
        }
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

  pub(in crate::review) fn file_header(
    &self,
    inspector: bool,
    window: &Window,
    cx: &Context<Self>,
  ) -> Div {
    if let Some(preview) = self.viewer_skim()
      && let skim::Item::File(i) | skim::Item::FileTape(i) = preview.item
      && let Some(file) = self.files.sources.items.get(i)
    {
      return section_header("Skim")
        .bg(rgb(SELECTED))
        .text_color(rgb(ACCENT))
        .child(source_label(&file.name).flex_1())
        .child(timecode(format_time(preview.source_ms)));
    }
    section_header("Source")
      .when_some(self.files.selected(), |bar, file| {
        bar
          .when(self.source_proxy(), |bar| bar.child(proxy_label()))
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
                v.select_file_inspector(Inspector::Clips, cx);
                v.focus_player(w, cx);
              })),
            )
          })
      })
      .when(self.snapshot.ready, |bar| {
        bar
          .children(self.file_timeline_button(cx))
          .child(self.new_clip_button(cx))
          .child(self.viewer_clock(playhead::Target::Primary, window, cx))
      })
  }

  pub(in crate::review) fn file_pool(&self, width: u16, cx: &Context<Self>) -> Div {
    let rows = self.file_rows(width, cx);
    let scope = |id: &'static str, name: &'static str, count: usize, filter: Scope| {
      let tip = format!("{name}  ·  {count} recordings");
      let label = if count > 99 && width < 345 {
        name.to_owned()
      } else {
        format!("{name}  {count}")
      };
      tab_button(id, label, self.files.scope == filter)
        .role(gpui::Role::Button)
        .aria_label(tip.clone())
        .tooltip(hint(tip))
        .text_size(px(if width < 345 { 11. } else { 12. }))
        .px(px(2.))
        .flex_1()
        .on_click(cx.listener(move |v, _, w, cx| {
          v.files.scope = filter;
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
      .relative()
      .child(self.file_pool_header(width, cx))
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
          })
          .child(self.review_clips_button(ReviewScope::Visible, cx)),
      )
      .child(
        div()
          .flex()
          .flex_none()
          .border_b_1()
          .border_color(rgb(BASE))
          .child(scope("all-files", "All", self.files.count(), Scope::All))
          .child(scope(
            "clipped",
            "Has clips",
            self.files.clipped_count(),
            Scope::Clipped,
          ))
          .child(scope(
            "unclipped",
            "No clips",
            self.files.unclipped_count(),
            Scope::Unclipped,
          ))
          .child(scope(
            "marked-files",
            "Marked",
            self.files.marked_count(),
            Scope::Marked,
          )),
      )
      .child(self.file_usage_controls(cx))
      .when(
        self.files.mode == Mode::Grid && !grid::Pool::Files.fits_header(width),
        |d| d.child(self.grid_control(grid::Pool::Files, width, cx)),
      )
      .when(self.files.mode == Mode::List, |d| {
        d.child(self.file_columns(width, cx))
      })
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
            } else if self.files.scope == Scope::Marked && self.files.marked_count() == 0 {
              "Press I or O in a recording to mark a range for this session."
            } else {
              match self.files.usage {
                Usage::Used => "No used recordings match these filters.",
                Usage::Unused => "No unused recordings match these filters.",
                Usage::All => "No matching files.",
              }
            }),
        )
      })
      .child(rows)
      .when(self.files.sort_open, |d| d.child(self.file_sort_menu(cx)))
  }
}
