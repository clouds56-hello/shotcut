use super::*;
use crate::session::{Layout, PanelWidths};
use std::collections::HashMap;

mod panels;
pub(super) use panels::{Panel, PanelDrag};

/// Paint above a list without adding a scrollable item or intercepting input.
/// The handle owns the viewport, including any header or footer exclusions.
pub(super) fn scroll_indicator(scroll: &gpui::ScrollHandle) -> impl IntoElement + use<> {
  let handle = scroll.clone();
  scroll_thumb(move || (handle.bounds(), handle.max_offset().y, handle.offset().y))
}

pub(super) fn list_indicator(scroll: &gpui::ListState) -> impl IntoElement + use<> {
  let handle = scroll.clone();
  scroll_thumb(move || {
    (
      handle.viewport_bounds(),
      handle.max_offset_for_scrollbar().y,
      handle.scroll_px_offset_for_scrollbar().y,
    )
  })
}

fn scroll_thumb(
  metrics: impl Fn() -> (Bounds<Pixels>, Pixels, Pixels) + 'static,
) -> impl IntoElement {
  canvas(
    |_, _, _| {},
    move |_, (), window, _| {
      let (bounds, travel, offset) = metrics();
      let height = bounds.size.height;
      if travel <= px(0.5) || height < px(16.) {
        return;
      }
      let thumb = (height * (height / (height + travel))).max(px(14.));
      let position = (-offset / travel).clamp(0., 1.);
      window.paint_quad(gpui::fill(
        Bounds::new(
          gpui::point(
            bounds.right() - px(3.),
            bounds.top() + (height - thumb) * position,
          ),
          gpui::size(px(2.), thumb),
        ),
        rgb(0x71818c),
      ));
    },
  )
  .absolute()
  .inset_0()
  .size_full()
}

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
  pub(super) viewer: viewer::Settings,
  pub(super) viewer_tools: bool,
  pub(super) widths: PanelWidths,
  pub(super) pool: bool,
  pub(super) filmstrips: bool,
  pub(super) inspector: bool,
  pub(super) prefer_inspector: bool,
  pub(super) cinema: bool,
}

impl Default for Panels {
  fn default() -> Self {
    Self {
      viewer: viewer::Settings::default(),
      viewer_tools: false,
      widths: PanelWidths::default(),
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
    self.close_tabs();
    if self.clips_dir != path {
      let leaving = Visit {
        layout: self.layout(),
        position: self
          .resume_position()
          .map(|(id, ms)| (id.to_owned(), ms))
          .or_else(|| self.restore.take()),
      };
      let next = self.visits.switch(self.clips_dir.clone(), leaving, &path);
      self.mesh_path = path
        .join(".clip-review/mesh.json")
        .is_file()
        .then(|| path.join(".clip-review/mesh.json"));
      self.project = None;
      self.project_tabs = Default::default();
      self.project_start = None;
      self.resume_workspace = None;
      self.library_uses = Default::default();
      self.sequence_bookmarks.clear();
      self.layer_bookmarks.clear();
      self.prepare_monitor_view(crate::render::View::Program);
      self.reset_source_folder(cx);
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
      self.reset_library_filters(cx);
      self.flag_counts = flags::Counts::default();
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

  pub(super) fn set_panels(&mut self, pool: Option<bool>, inspector: Option<bool>) {
    if pool == Some(false) {
      self.assets.close_dock();
      if self.board_lookup() {
        self.studio.set_pool_scope(studio::Scope::Program);
      }
    }
    if inspector == Some(false) && self.preview.is_some() {
      self.tape.layers.picker = Default::default();
    }
    let panels = self.active_panels_mut();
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
    let panels = self.active_panels_mut();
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
      .when(self.preview.is_some(), |bar| {
        bar.child(self.timeline_panel_button(cx))
      })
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
      .child(self.library_tabs(true, cx))
      .children(self.mesh_button(cx))
      .children(self.scene_button(inspector, cx))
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
    if self.files.active() {
      return self.file_tools(pool, inspector, cx);
    }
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
      .children(self.file_match_button(cx))
      .child(self.history_controls(cx))
      .child(div().mx_1().w(px(1.)).h(px(18.)).bg(rgb(BORDER)))
      .child(
        icon_button(
          "tape",
          Icon::SourceTape,
          self.tape.enabled,
          if self.tape.enabled {
            "Disable Source Tape    T · Stop at each clip boundary"
          } else {
            "Enable Source Tape    T · Play filtered clips in sequence"
          },
        )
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

  // The viewer can temporarily show a different frame. Keep the owner
  // of the marks and inspector explicit, even with the media pool hidden.
  pub(super) fn selected_clip_label(&self) -> Option<Div> {
    let row = self.current_row()?;
    (self.tape.enabled && self.preview.is_none() && !self.files.active() && self.visible.len() > 1)
      .then(|| {
        div()
          .flex()
          .flex_none()
          .items_center()
          .gap_1()
          .text_color(rgb(MUTED))
          .child(Icon::Filmstrip.glyph(MUTED).size(px(15.)))
          .child(format!("{} / {}", row + 1, self.visible.len()))
      })
  }

  fn inspector(&self, clip: &Clip, width: u16, cx: &mut Context<Self>) -> Div {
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
                icon_button(
                  ("mark-range", index),
                  Icon::MarkRange,
                  marked,
                  format!(
                    "Mark range for marker {}    X · Set both in and out points",
                    index + 1
                  ),
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                  cx.stop_propagation();
                  view.use_marker_range(index, window, cx);
                })),
              ),
          )
        })
        .on_click(cx.listener(move |view, _, window, cx| view.set_point(Some(index), window, cx)))
    });
    let quality = clip.reviewed_quality();
    div()
      .w(px(f32::from(width)))
      .flex_none()
      .flex()
      .flex_col()
      .border_l_1()
      .border_color(rgb(0x08090a))
      .bg(rgb(PANEL))
      .child(
        section_header("Inspector")
          .when(width >= 238, |bar| bar.children(self.selected_clip_label()))
          .child(
            icon_button("show-json", Icon::Folder, false, "Show clip JSON in Finder").on_click(
              cx.listener(|view, _, _, cx| {
                if let Some(clip) = view.current() {
                  cx.reveal_path(&clip.metadata_path);
                }
              }),
            ),
          ),
      )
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
              .child(self.placement_list(clip, cx))
              .child(if clip.image_sha256.is_some() {
                div()
                  .flex()
                  .justify_between()
                  .text_color(rgb(MUTED))
                  .child("Maximum hold")
                  .child(timecode(format_time(library::inputs::HOLD_MS)))
              } else {
                div()
                  .flex()
                  .justify_between()
                  .child(timecode(format_time(clip.start_ms)))
                  .child(div().text_color(rgb(MUTED)).child("–"))
                  .child(timecode(format_time(clip.end_ms)))
              }),
          )
          .when(!clip.time_points.is_empty(), |panel| {
            panel
              .child(section_header("Markers").child(clip.time_points.len().to_string()))
              .children(markers)
          })
          .child(
            section_header("Image quality").child(
              div()
                .text_color(rgb(if quality.is_some() { ACCENT } else { MUTED }))
                .child(
                  quality.map_or_else(|| "Unrated".to_owned(), |q| format!("{} / 5", q.score)),
                ),
            ),
          )
          .when_some(quality, |panel, q| {
            panel.child(
              div()
                .p_3()
                .line_height(px(19.))
                .text_color(rgb(MUTED))
                .child(q.reason.clone()),
            )
          })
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
    if let Some(source) = self.resume_source.take() {
      self.restore_source_viewer(source, window, cx);
    }
    self.viewer.clear_frame();
    self.request_input_scan(cx);
    self.pump_checks(cx);
    if self.mesh.is_some() {
      self.control.rendered(self.agent_pending());
      return self.mesh_page(window, cx);
    }
    if !self.offscreen && !window.is_window_active() {
      self.cancel_observer_drag();
      self.tape.cancel_shot_scrub();
      if self.dragged_mark().is_some() {
        self.cancel_mark_drag(cx);
      }
      self.jog = None;
      self.preview_drag = None;
      self.tape.music_drag = None;
      self.tape.transition_drag = None;
      self.tape.video_drag = None;
      self.tape.gain_drag = None;
      self.tape.mixer_drag = None;
    }
    self.check_marked_playback(cx);
    self.check_audio_entry(window);
    self.check_transition_entry(window);
    self.check_transition_trim(window);
    self.check_video_entry(window);
    self.check_scene_entry(window);
    self.check_scene_move(window, cx);
    self.update_video_preview(cx);
    self.request_meters(cx);
    self.control.rendered(self.agent_pending());
    if self.assets.docked() && !self.can_dock_assets() {
      self.assets.close_dock();
    }
    if self.assets.open() && !self.assets.docked() {
      return self.asset_browser(cx);
    }
    let trial = self.comparison.playing();
    if self.files.active() {
      self.follow_file_view();
      if self.files.file_tape_enabled() {
        self.follow_tape_view();
      }
    } else if !trial || self.fixed_playhead() {
      self.follow_tape_view();
    }
    let files = self.files.active();
    self.request_audio(cx);
    let viewport = window.viewport_size();
    let preview = self.preview.is_some();
    let composing = self.notes.composing()
      || self.clock.editing(window)
      || self.audio_entry.is_some()
      || self.transition_entry.is_some()
      || self.transition_trim.is_some()
      || self.scene_entry.is_some()
      || self.video_entry.is_some();
    let notes_open = self.notes.open && !trial;
    self.prepare_storyboard(window, cx);
    let layout = self.panel_layout(viewport.width);
    let pool = layout.media_pool > 0;
    if !pool {
      self.files.sort_open = false;
    }
    let inspector = layout.inspector > 0;
    self.check_skim(pool, window, cx);
    self.check_source_menu(window, cx);
    self.check_sequence_menu(window);
    self.check_match_menu(window, cx);
    let width = if preview {
      viewport.width
    } else {
      viewport.width - px(f32::from(layout.media_pool))
    };
    let viewer_width = px(f32::from(layout.viewer));
    div()
      .id("clip-review")
      .track_focus(&self.focus)
      .capture_any_mouse_up(cx.listener(Self::finish_preview_drag))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_preview_drag))
      .capture_any_mouse_up(cx.listener(Self::finish_jog))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_jog))
      .capture_any_mouse_up(cx.listener(Self::finish_wipe))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_wipe))
      .capture_any_mouse_up(cx.listener(Self::finish_view_pan))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_view_pan))
      .on_mouse_up_out(MouseButton::Middle, cx.listener(Self::finish_view_pan))
      .capture_any_mouse_up(cx.listener(Self::finish_mark_drag))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_mark_drag))
      .capture_any_mouse_up(cx.listener(Self::finish_fader))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_fader))
      .capture_any_mouse_up(cx.listener(Self::finish_transition_drag))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_transition_drag))
      .capture_any_mouse_up(cx.listener(Self::finish_video_drag))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_video_drag))
      .capture_any_mouse_up(cx.listener(Self::finish_audio_drag))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_audio_drag))
      .capture_any_mouse_up(cx.listener(Self::finish_resize))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_resize))
      .key_context("ClipReview")
      .capture_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, w, cx| {
        if view.preview_drag.is_some() {
          if event.keystroke.key == "escape" {
            view.preview_drag = None;
            cx.notify();
          }
          cx.stop_propagation();
          return;
        }
        if view.jog.is_some() {
          if event.keystroke.key == "escape" {
            view.cancel_jog(w, cx);
          }
          cx.stop_propagation();
          return;
        }
        if view.transition_trim.is_some() {
          view.transition_trim_key(event, cx);
          cx.stop_propagation();
          return;
        }
        if view.match_menu_key(event, w, cx)
          || view.sequence_menu_key(event, w, cx)
          || view.source_menu_key(event, w, cx)
        {
          cx.stop_propagation();
          return;
        }
        if view.skim.active() && event.keystroke.key == "escape" {
          cx.stop_propagation()
        }
        view.clear_skim(cx)
      }))
      .when(!composing && !self.comparison.active(), |root| {
        root
          .on_action(cx.listener(|view, _: &FocusSearch, window, cx| view.focus_search(window, cx)))
      })
      .when(files && !composing, |root| {
        root.on_action(cx.listener(|view, _: &ReloadClips, _, cx| view.refresh_files(cx)))
      })
      .when(!preview && !files && !composing, |root| {
        root
          .on_action(cx.listener(|view, _: &ReloadClips, _, cx| view.refresh_library(cx)))
          .on_action(cx.listener(|view, _: &UndoReview, window, cx| {
            view.revisit_flag(flags::Step::Undo, window, cx)
          }))
          .on_action(cx.listener(|view, _: &RedoReview, window, cx| {
            view.revisit_flag(flags::Step::Redo, window, cx)
          }))
      })
      .when(!composing && !self.comparison.active(), |root| {
        root.on_action(cx.listener(|view, _: &LoopRange, window, cx| view.loop_key(window, cx)))
      })
      .when(!composing, |root| {
        root
          .on_action(cx.listener(|view, _: &TogglePlayback, window, cx| view.play_key(window, cx)))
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
              .relative()
              .overflow_hidden()
              .when(pool && !preview, |this| {
                if files {
                  this.child(self.file_pool(layout.media_pool, cx))
                } else {
                  this.child(self.media_pool(layout.media_pool, cx))
                }
              })
              .child(
                div()
                  .flex()
                  .flex_col()
                  .flex_1()
                  .min_w(px(0.))
                  .min_h(px(0.))
                  .map(|main| match self.current() {
                    clip if clip.is_some() || files => main
                      .child(
                        div()
                          .flex()
                          .flex_1()
                          .min_h(px(0.))
                          .relative()
                          .when(pool && preview, |this| {
                            this.child(if self.showing_storyboard() {
                              self.shot_inputs(layout.media_pool, cx)
                            } else if self.assets.docked() {
                              self.asset_pool(layout.media_pool, cx)
                            } else {
                              self.sequence_library(layout.media_pool, cx)
                            })
                          })
                          .child(self.viewer(clip, inspector, viewer_width, window, cx))
                          .when(inspector && !preview, |this| match clip {
                            Some(clip) => this.child(self.inspector(clip, layout.inspector, cx)),
                            None => this.child(self.file_inspector(layout.inspector, window, cx)),
                          })
                          .when(inspector && preview, |this| {
                            this.child(self.timeline_input(
                              self.shot_inspector(layout.inspector, viewport.height, cx),
                              cx,
                            ))
                          })
                          .when(notes_open && !layout.notes_below, |this| {
                            this.child(self.note_panel(false, layout.notes, cx))
                          })
                          .when(pool && preview, |row| {
                            row.child(self.divider(Panel::MediaPool, layout, cx))
                          })
                          .when(inspector, |row| {
                            row.child(self.divider(Panel::Inspector, layout, cx))
                          })
                          .when(layout.notes > 0, |row| {
                            row.child(self.divider(Panel::Notes, layout, cx))
                          }),
                      )
                      .when(layout.notes_below, |this| {
                        this.child(self.note_panel(true, 0, cx))
                      })
                      .when(!trial && !self.active_panels().cinema, |this| {
                        // Give the current clip first use of the shared decoder.
                        let detail = (!preview).then(|| match clip {
                          Some(clip) => self.timeline(clip, width, viewport.height, window, cx),
                          None => self.file_timeline(width, viewport.height, window, cx),
                        });
                        this
                          .when(self.tape.enabled, |stack| {
                            if self.showing_storyboard_grid() {
                              return stack
                                .child(self.timeline_input(self.compact_timeline(width, cx), cx))
                                .child(self.storyboard_panel(width, viewport.height, cx));
                            }
                            if self.timeline_collapsed() {
                              return stack
                                .child(self.timeline_input(self.compact_timeline(width, cx), cx));
                            }
                            let tape = self.tape_overview(width, viewport.height, window, cx);
                            let tape = self.timeline_input(tape, cx);
                            stack.child(self.comparison_tracks(
                              tape,
                              viewport.height,
                              viewer_width,
                              layout.notes_below,
                            ))
                          })
                          .children(detail)
                      }),
                    _ => main.child(
                      div()
                        .id("empty")
                        .flex_1()
                        .overflow_y_scroll()
                        .child(self.empty_detail(pool, cx)),
                    ),
                  }),
              )
              .when(pool && !preview, |row| {
                row.child(self.divider(Panel::MediaPool, layout, cx))
              }),
          )
          .when(self.viewer.dragging(), |body| {
            body.child(self.pan_layer(cx))
          })
          .when(self.tape.mixer_drag.is_some(), |body| {
            body.child(self.fader_layer(cx))
          })
          .when(self.tape.transition_drag.is_some(), |body| {
            body.child(self.transition_drag_layer(cx))
          })
          .when(self.tape.video_drag.is_some(), |body| {
            body.child(self.video_drag_layer(cx))
          })
          .when(self.horizontal_audio_drag(), |body| {
            body.child(self.audio_drag_layer(cx))
          })
          .when(self.dragging_wipe(), |body| body.child(self.wipe_layer(cx)))
          .when(self.preview_drag.is_some(), |body| {
            body.child(self.preview_drag_layer(cx))
          })
          .when(self.jog.is_some(), |body| body.child(self.jog_layer(cx)))
          .when(self.dragged_mark().is_some(), |body| {
            body.child(self.mark_drag_layer(cx))
          })
          .when(self.panel_drag.is_some(), |body| {
            body.child(self.resize_layer(cx))
          })
          .when(self.notes.composing(), |body| {
            body.child(self.note_shield(cx))
          }),
      )
      .children(self.note_notice(cx))
      .children(self.note_editor(cx))
      .children(self.match_menu_overlay(window, cx))
      .children(self.source_menu_overlay(window, cx))
      .children(self.sequence_menu_overlay(window, cx))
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
        ..Layout::default()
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
