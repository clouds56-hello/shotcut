use super::pool::POOL_WIDTH;
use super::*;
use crate::session::Layout;
use std::collections::HashMap;

const INSPECTOR_WIDTH: f32 = 250.;

#[derive(Default)]
struct Visit {
  layout: Layout,
  position: Option<(String, u64)>,
}

// Other folders opened in this window do not opt into saving sessions to disk.
#[derive(Default)]
pub(super) struct FolderViews(HashMap<PathBuf, Visit>);

impl FolderViews {
  fn switch(&mut self, current: PathBuf, visit: Visit, next: &std::path::Path) -> Visit {
    self.0.insert(current, visit);
    self.0.remove(next).unwrap_or_default()
  }
}

pub(super) struct Panels {
  pub(super) pool: bool,
  pub(super) filmstrips: bool,
  pub(super) inspector: bool,
  pub(super) prefer_inspector: bool,
  pub(super) cinema: bool,
}

impl Default for Panels {
  fn default() -> Self {
    Self {
      pool: true,
      filmstrips: false,
      inspector: true,
      prefer_inspector: false,
      cinema: false,
    }
  }
}

impl Panels {
  pub(super) fn show_pool(&mut self) {
    self.pool = true;
    self.prefer_inspector = false;
    self.cinema = false;
  }

  fn visible(&self, width: Pixels) -> (bool, bool) {
    if self.cinema {
      return (false, false);
    }
    if width < px(POOL_WIDTH + INSPECTOR_WIDTH + 476.) && self.pool && self.inspector {
      return (!self.prefer_inspector, self.prefer_inspector);
    }
    (self.pool, self.inspector)
  }
}

impl Review {
  pub(super) fn open_clip_folder(&mut self, path: PathBuf, cx: &mut Context<Self>) {
    if self.notes.composing() || self.notes.saving() {
      return;
    }
    if let Err(message) = self.check_reset() {
      self.drafts.error = Some(message);
      cx.notify();
      return;
    }
    self.tabs.clear();
    if self.clips_dir != path {
      let leaving = Visit {
        layout: self.layout(),
        position: self
          .resume_position()
          .map(|(id, ms)| (id.to_owned(), ms))
          .or_else(|| self.restore.take()),
      };
      let next = self.visits.switch(self.clips_dir.clone(), leaving, &path);
      self.project = None;
      self.sequence_positions.clear();
      self.clips_dir = path;
      self.music = Default::default();
      self.sync_music(cx);
      self.restore_layout(next.layout);
      self.restore = next.position;

      // Detach the outgoing library immediately. Its selection, player and
      // filters must not affect a folder that happens to reuse a segment ID.
      self.selected = None;
      self.point_index = None;
      self.load_media(cx);
      self.flags.finish();
      self.flags = flags::Store::default();
      self.visible.clear();
      self.library.clips.clear();
      self.library.errors.clear();
      self.search_index.clear();
      self.tape.rebuild(&[], &[]);
      self.usage = Usage::All;
      self.score = None;
      self.flag_filter = flags::Filter::Any;
      self.search.update(cx, |search, cx| search.clear(cx));
      self.scroll = UniformListScrollHandle::new();
    }
    self.reload(cx);
  }

  pub(super) fn active_panels(&self) -> &Panels {
    if self.preview.is_some() {
      &self.studio.panels
    } else {
      &self.panels
    }
  }

  pub(super) fn panel_visibility(&self, width: Pixels) -> (bool, bool) {
    let sequence = self.preview.is_some();
    let panels = self.active_panels();
    let (mut pool, mut inspector) = if sequence {
      let pool = studio::LIBRARY_WIDTH;
      let right = studio::INSPECTOR_WIDTH;
      if panels.cinema || self.comparison.active() || width < px(470. + pool) {
        (false, false)
      } else if panels.pool && panels.inspector && width < px(pool + right + 485.) {
        (!panels.prefer_inspector, panels.prefer_inspector)
      } else {
        (panels.pool, panels.inspector)
      }
    } else {
      panels.visible(width)
    };
    if self.notes.open && !self.comparison.playing() {
      inspector = false;
      if width < px(POOL_WIDTH + notes::PANEL_WIDTH + 476.) {
        pool = false;
      }
    }
    (pool, inspector)
  }

  pub(super) fn set_panels(&mut self, pool: Option<bool>, inspector: Option<bool>) {
    let panels = if self.preview.is_some() {
      &mut self.studio.panels
    } else {
      &mut self.panels
    };
    if let Some(pool) = pool {
      panels.pool = pool;
      panels.prefer_inspector = !pool;
    }
    if let Some(inspector) = inspector {
      panels.inspector = inspector;
      panels.prefer_inspector = inspector;
    }
    if inspector == Some(true) || pool == Some(true) {
      panels.cinema = false;
      self.notes.open = false;
    }
  }

  pub(super) fn toggle_cinema(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.scrub.is_some() || self.tape.dragging() {
      return;
    }
    self.notes.open = false;
    let panels = if self.preview.is_some() {
      &mut self.studio.panels
    } else {
      &mut self.panels
    };
    panels.cinema = !panels.cinema;
    self.focus_player(window, cx);
    cx.notify();
  }

  pub(super) fn panel_buttons(&self, pool: bool, inspector: bool, cx: &Context<Self>) -> Div {
    let toggle = |id: &'static str, label: &'static str, left: bool, active: bool| {
      icon_button(
        id,
        if left {
          Icon::PanelLeft
        } else {
          Icon::PanelRight
        },
        active,
        format!("{} {label}", if active { "Hide" } else { "Show" }),
      )
      .on_click(cx.listener(move |v, _, w, cx| {
        v.set_panels(left.then_some(!active), (!left).then_some(!active));
        v.focus_player(w, cx);
        cx.notify();
      }))
    };
    div()
      .flex()
      .gap_1()
      .flex_none()
      .child(toggle("media-pool-toggle", "Media Pool", true, pool))
      .child(toggle("inspector-toggle", "Inspector", false, inspector))
  }

  fn folder_toolbar(&self, pool: bool, inspector: bool, cx: &Context<Self>) -> Div {
    // Let the folder labels absorb a narrow window. Keep every action readable.
    let folder = |id: &'static str, label: String, missing| {
      button(id, label.clone(), missing)
        .min_w(px(100.))
        .max_w(px(260.))
        .tooltip(hint(label))
    };
    div()
      .flex()
      .items_center()
      .h(px(42.))
      .flex_none()
      .px_2()
      .gap_1()
      .bg(rgb(PANEL))
      .border_b_1()
      .border_color(rgb(0x08090a))
      .child(
        folder(
          "clips-dir",
          format!("Clips   {}", folder_name(&self.clips_dir)),
          false,
        )
        .on_click(cx.listener(|view, _, _, cx| view.choose_dir(Directory::Clips, cx))),
      )
      .child(
        folder(
          "source-dir",
          self.source_dir.as_ref().map_or_else(
            || "Choose source".to_owned(),
            |dir| format!("Media   {}", folder_name(dir)),
          ),
          self.source_dir.is_none(),
        )
        .on_click(cx.listener(|view, _, _, cx| view.choose_dir(Directory::Source, cx))),
      )
      .child(div().flex_1())
      .child(self.library_tools(pool, inspector, cx))
  }

  pub(super) fn library_tools(&self, pool: bool, inspector: bool, cx: &Context<Self>) -> Div {
    div()
      .flex_none()
      .flex()
      .items_center()
      .gap_1()
      .child(
        icon_button(
          "refresh",
          Icon::Refresh,
          false,
          "Reload clips and flags    ⌘R",
        )
        .on_click(cx.listener(|view, _, _, cx| view.refresh_library(cx))),
      )
      .child(div().mx_1().w(px(1.)).h(px(18.)).bg(rgb(BORDER)))
      .child(self.history_controls(cx))
      .child(div().mx_1().w(px(1.)).h(px(18.)).bg(rgb(BORDER)))
      .child(
        button("tape", "Source Tape", self.tape.enabled)
          .flex_none()
          .tooltip(hint("Play filtered clips in sequence    T"))
          .on_click(cx.listener(|view, _, window, cx| view.toggle_tape(window, cx))),
      )
      .child(
        icon_button(
          "cinema",
          Icon::Cinema,
          self.panels.cinema,
          "Toggle cinema view    F",
        )
        .on_click(cx.listener(|view, _, window, cx| view.toggle_cinema(window, cx))),
      )
      .child(self.panel_buttons(pool, inspector, cx))
  }

  fn inspector(&self, clip: &Clip, cx: &mut Context<Self>) -> Div {
    let usage = if clip.used_in.is_empty() {
      "Unused".into()
    } else {
      clip
        .used_in
        .iter()
        .map(|name| name.replace('_', " "))
        .collect::<Vec<_>>()
        .join(" · ")
    };
    let markers = clip.time_points.iter().enumerate().map(|(index, point)| {
      let selected = self.point_index == Some(index);
      let time = match point.end_ms {
        Some(end) => format!("{} – {}", format_time(point.time_ms), format_time(end)),
        None => format_time(point.time_ms),
      };
      div()
        .id(("time-point", index))
        .flex()
        .flex_col()
        .flex_none()
        .gap_1()
        .cursor_pointer()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(rgb(BORDER))
        .when(selected, |row| row.bg(rgb(SELECTED)))
        .hover(|row| row.bg(rgb(0x30373f)))
        .child(
          div()
            .flex()
            .gap_2()
            .items_center()
            .child(div().size(px(7.)).rounded(px(1.)).bg(rgb(ACCENT)))
            .child(timecode(time).text_color(rgb(ACCENT))),
        )
        .child(
          div()
            .line_height(px(19.))
            .pl(px(15.))
            .child(point.description.clone()),
        )
        .when_some(self.playable_marker(point), |row, range| {
          let marked = self.selection().as_ref() == Some(&range);
          row.child(
            div()
              .flex()
              .items_center()
              .justify_between()
              .pl(px(15.))
              .child(timecode(format_time(range.end - range.start)).text_color(rgb(MUTED)))
              .child(
                button(("mark-range", index), "Mark range  X", marked).on_click(cx.listener(
                  move |view, _, window, cx| {
                    cx.stop_propagation();
                    view.use_marker_range(index, window, cx);
                  },
                )),
              ),
          )
        })
        .on_click(cx.listener(move |view, _, window, cx| view.set_point(Some(index), window, cx)))
    });
    let quality = &clip.image_quality;
    div()
      .w(px(INSPECTOR_WIDTH))
      .flex_none()
      .flex()
      .flex_col()
      .border_l_1()
      .border_color(rgb(0x08090a))
      .bg(rgb(PANEL))
      .child(section_header("Inspector").child(
        icon_button("show-json", Icon::Folder, false, "Show clip JSON in Finder").on_click(
          cx.listener(|view, _, _, cx| {
            if let Some(clip) = view.current() {
              cx.reveal_path(&clip.metadata_path);
            }
          }),
        ),
      ))
      .child(
        div()
          .id(SharedString::from(format!("notes-{}", clip.segment_id)))
          .track_scroll(&self.inspector_scroll)
          .flex_1()
          .min_h(px(0.))
          .overflow_y_scroll()
          .child(
            div()
              .p_3()
              .flex()
              .flex_col()
              .gap_2()
              .child(
                div()
                  .text_size(px(14.))
                  .line_height(px(21.))
                  .child(clip.description.clone()),
              )
              .child(div().text_color(rgb(MUTED)).child(usage))
              .child(
                div()
                  .flex()
                  .justify_between()
                  .child(timecode(format_time(clip.start_ms)))
                  .child(div().text_color(rgb(MUTED)).child("–"))
                  .child(timecode(format_time(clip.end_ms))),
              ),
          )
          .when(!clip.time_points.is_empty(), |panel| {
            panel
              .child(section_header("Markers").child(clip.time_points.len().to_string()))
              .children(markers)
          })
          .child(
            section_header("Image quality").child(
              div()
                .text_color(rgb(ACCENT))
                .child(format!("{} / 5", quality.score)),
            ),
          )
          .child(
            div()
              .p_3()
              .line_height(px(19.))
              .text_color(rgb(MUTED))
              .child(quality.reason.clone()),
          )
          .when_some(clip.editorial_note.as_ref(), |this, note| {
            this.child(section_header("Editorial note")).child(
              div()
                .p_3()
                .line_height(px(19.))
                .text_color(rgb(MUTED))
                .child(note.clone()),
            )
          })
          .when(!self.library.errors.is_empty(), |this| {
            this.child(self.clip_errors().p_3())
          }),
      )
  }
}

impl Render for Review {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.control.rendered(self.agent_pending());
    let trial = self.comparison.playing();
    if !trial {
      self.follow_tape_view();
    }
    self.request_audio(cx);
    let viewport = window.viewport_size();
    let preview = self.preview.is_some();
    let composing = self.notes.composing() || self.clock.editing(window);
    let notes_open = self.notes.open && !trial;
    let narrow_notes = notes_open && preview && viewport.width < px(820. + notes::PANEL_WIDTH);
    let (pool, inspector) = self.panel_visibility(viewport.width);
    self.check_skim(!preview && pool, window, cx);
    let width = if pool && !preview {
      viewport.width - px(POOL_WIDTH)
    } else {
      viewport.width
    };
    let viewer_width = width
      - px(if pool && preview {
        studio::LIBRARY_WIDTH
      } else {
        0.
      })
      - px(match (inspector, preview) {
        (true, true) => studio::INSPECTOR_WIDTH,
        (true, false) => INSPECTOR_WIDTH,
        _ => 0.,
      })
      - px(if notes_open && !narrow_notes {
        notes::PANEL_WIDTH
      } else {
        0.
      });
    div()
      .id("clip-review")
      .track_focus(&self.focus)
      .key_context("ClipReview")
      .capture_key_down(cx.listener(|view, _, _, cx| view.clear_skim(cx)))
      .when(!composing && !self.comparison.active(), |root| {
        root
          .on_action(cx.listener(|view, _: &FocusSearch, window, cx| view.focus_search(window, cx)))
      })
      .when(!preview && !composing, |root| {
        root
          .on_action(cx.listener(|view, _: &ReloadClips, _, cx| view.refresh_library(cx)))
          .on_action(cx.listener(|view, _: &UndoReview, window, cx| {
            view.revisit_flag(flags::Step::Undo, window, cx)
          }))
          .on_action(cx.listener(|view, _: &RedoReview, window, cx| {
            view.revisit_flag(flags::Step::Redo, window, cx)
          }))
          .on_action(cx.listener(|view, _: &LoopRange, window, cx| {
            view.preview_range(Audition::Loop, window, cx)
          }))
      })
      .when(!composing, |root| {
        root.on_action(
          cx.listener(|view, _: &TogglePlayback, window, cx| view.toggle_playback(window, cx)),
        )
      })
      .when(preview && !composing, |root| {
        root
          .on_action(cx.listener(|view, _: &SaveEdit, window, cx| view.save_edit(window, cx)))
          .on_action(cx.listener(|view, _: &UndoReview, _, cx| view.undo_order(cx)))
          .on_action(cx.listener(|view, _: &RedoReview, _, cx| view.redo_order(cx)))
      })
      .on_key_down(cx.listener(Self::review_key))
      .on_key_up(cx.listener(|v, e: &gpui::KeyUpEvent, _, cx| {
        if e.keystroke.key == "b" {
          v.hold_original(false, cx)
        }
      }))
      .size_full()
      .flex()
      .flex_col()
      .bg(rgb(BASE))
      .text_color(rgb(TEXT))
      .text_size(px(12.))
      .child(
        div()
          .relative()
          .flex()
          .flex_col()
          .flex_1()
          .min_h(px(0.))
          .children(self.project_bar(pool, inspector, viewport.width, cx))
          .children(self.history_panel(cx))
          .when(!preview && self.project.is_none(), |root| {
            root.child(self.folder_toolbar(pool, inspector, cx))
          })
          .children(self.music_notice(cx))
          .children(self.edit_notice(cx))
          .children(self.order_notice(cx))
          .when_some(self.flag_error(), |root, message| {
            root.child(
              div()
                .flex_none()
                .px_3()
                .py_1()
                .bg(rgb(0x492d24))
                .text_color(rgb(0xffc4a4))
                .child(message),
            )
          })
          .child(
            div()
              .flex_1()
              .min_h(px(0.))
              .flex()
              .overflow_hidden()
              .when(pool && !preview, |this| this.child(self.media_pool(cx)))
              .child(
                div()
                  .flex()
                  .flex_col()
                  .flex_1()
                  .min_w(px(0.))
                  .min_h(px(0.))
                  .map(|main| match self.current() {
                    Some(clip) => main
                      .child(
                        div()
                          .flex()
                          .flex_1()
                          .min_h(px(0.))
                          .when(pool && preview, |this| {
                            this.child(self.sequence_library(cx))
                          })
                          .child(self.viewer(clip, inspector, viewer_width, window, cx))
                          .when(inspector && !preview, |this| {
                            this.child(self.inspector(clip, cx))
                          })
                          .when(inspector && preview, |this| {
                            this.child(self.shot_inspector(cx))
                          })
                          .when(notes_open && !narrow_notes, |this| {
                            this.child(self.note_panel(false, cx))
                          }),
                      )
                      .when(narrow_notes, |this| this.child(self.note_panel(true, cx)))
                      .when(!trial && !self.active_panels().cinema, |this| {
                        // Give the current clip first use of the shared decoder.
                        let detail = (!preview)
                          .then(|| self.timeline(clip, width, viewport.height, window, cx));
                        this
                          .when(self.tape.enabled, |stack| {
                            stack.child(self.tape_overview(width, viewport.height, window, cx))
                          })
                          .children(detail)
                      }),
                    None => main.child(
                      div()
                        .id("empty")
                        .flex_1()
                        .overflow_y_scroll()
                        .child(self.empty_detail(cx)),
                    ),
                  }),
              ),
          )
          .when(composing, |body| body.child(self.note_shield(cx))),
      )
      .children(self.note_notice(cx))
      .children(self.note_editor(cx))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn changing_folders_keeps_each_layout_and_playhead_separate() {
    let mut views = FolderViews::default();
    let a = PathBuf::from("first");
    let b = PathBuf::from("second");
    let prior = Visit {
      layout: Layout {
        source_tape: true,
        filmstrips: true,
        hide_waveforms: true,
        waveform_scale: crate::session::WaveformScale::Quadruple,
      },
      position: Some(("same-id".into(), 1234)),
    };
    let mut other = views.switch(a.clone(), prior, &b);
    assert!(other.position.is_none());
    assert_eq!(other.layout, Layout::default());
    other.position = Some(("same-id".into(), 5678));
    let restored = views.switch(b.clone(), other, &a);
    assert_eq!(restored.position.as_ref().unwrap().1, 1234);
    assert!(restored.layout.source_tape && restored.layout.filmstrips);
    assert!(restored.layout.hide_waveforms);
    let other = views.switch(a, restored, &b);
    assert_eq!(other.position.unwrap().1, 5678);
    assert_eq!(other.layout, Layout::default());
  }
}
