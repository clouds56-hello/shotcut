//! Local commands run on the same Review instance that owns the player.
//! Socket workers never touch GPUI or the native decoders.
mod fingerprint;
mod frames;
#[cfg(feature = "visual-tests")]
mod gestures;
#[cfg(feature = "visual-tests")]
pub(super) use gestures::{FileButton, MotionCenters, RulerGesture};
mod playback;
mod review;
mod target;
pub(super) use target::EditView;
mod timeline;
mod watch;

use super::*;
use crate::agent::Server;
pub(super) use fingerprint::{TimelineHash, fingerprint, hex};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Instant;

fn draw_offscreen(window: &mut Window, cx: &mut App) {
  window.refresh();
  window.draw(cx).clear(cx);
}

#[derive(Default)]
pub(super) struct Connection {
  #[cfg(feature = "visual-tests")]
  mark_centers: [gestures::Center; 2],
  #[cfg(feature = "visual-tests")]
  file_buttons: gestures::ButtonCenters,
  #[cfg(feature = "visual-tests")]
  pool_thumbnails: gestures::PoolThumbnails,
  #[cfg(feature = "visual-tests")]
  shot_cells: gestures::ShotCells,
  #[cfg(feature = "visual-tests")]
  pub(super) gain_lines: gestures::ShotCells,
  #[cfg(feature = "visual-tests")]
  pub(super) gain_badges: gestures::ShotCells,
  #[cfg(feature = "visual-tests")]
  clip_fades: [gestures::ShotCells; 2],
  #[cfg(feature = "visual-tests")]
  video_fades: [gestures::ShotCells; 2],
  #[cfg(feature = "visual-tests")]
  clip_curves: [gestures::ShotCells; 2],
  #[cfg(feature = "visual-tests")]
  monitor_buttons: gestures::MonitorCenters,
  #[cfg(feature = "visual-tests")]
  pub(super) motion_keys: MotionCenters,
  #[cfg(feature = "visual-tests")]
  pub(super) grid_slider: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
  #[cfg(feature = "visual-tests")]
  pub(super) volume_chart: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
  #[cfg(feature = "visual-tests")]
  pub(super) tape_strip: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
  #[cfg(feature = "visual-tests")]
  pub(super) file_ruler: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
  #[cfg(feature = "visual-tests")]
  pub(super) still: Option<std::sync::Arc<gpui::RenderImage>>,
  #[cfg(feature = "visual-tests")]
  pub(super) source_still: Option<std::sync::Arc<gpui::RenderImage>>,
  worker: Option<Task<()>>,
  watching: bool,
  frame_import: Option<frames::Progress>,
  agent_sequence: Option<String>,
  background_revision: u64,
  revision: u64,
  rendered: u64,
}

enum Execution {
  Ready(Value),
  Import(frames::Import),
}

impl Connection {
  pub(super) fn rendered(&mut self, pending: bool) {
    #[cfg(feature = "visual-tests")]
    {
      self.file_ruler.set(None);
      self.grid_slider.set(None);
      self.volume_chart.set(None);
      self.tape_strip.set(None);
      self.file_buttons.borrow_mut().clear();
      self.pool_thumbnails.borrow_mut().clear();
      self.shot_cells.borrow_mut().clear();
      self.gain_lines.borrow_mut().clear();
      self.gain_badges.borrow_mut().clear();
      for centers in self
        .clip_fades
        .iter()
        .chain(&self.clip_curves)
        .chain(&self.video_fades)
      {
        centers.borrow_mut().clear();
      }
      self.monitor_buttons.borrow_mut().clear();
      self.motion_keys.borrow_mut().clear();
      for center in &self.mark_centers {
        center.set(None);
      }
    }
    if !pending {
      self.rendered = self.revision;
    }
  }
}

const OPS: &[&str] = &[
  #[cfg(feature = "visual-tests")]
  "window_frame",
  #[cfg(feature = "visual-tests")]
  "test_grid_slider",
  #[cfg(feature = "visual-tests")]
  "test_monitor",
  #[cfg(feature = "visual-tests")]
  "test_motion_key",
  #[cfg(feature = "visual-tests")]
  "test_volume",
  "capabilities",
  "scene",
  "mesh",
  "assets",
  "camera",
  "shot",
  "transition",
  "speed",
  "effects",
  "render",
  "project",
  "history",
  "state",
  "session",
  "wait",
  "watch",
  "clips",
  "files",
  "source_tape",
  "source_viewer",
  "media_pool",
  "timeline",
  "edit_index",
  "timeline_snap",
  "reference",
  "picks",
  "cut_reference",
  "reload",
  "filter",
  "flag",
  "view",
  "marks",
  "timeline_marks",
  "preview_marks",
  "viewer_durations",
  "sequence",
  "trim",
  "move",
  "remove",
  "undo",
  "redo",
  "seek",
  "transport",
  "cut",
  "notes",
  "edit",
  "music",
];

fn read_only(command: &Value) -> bool {
  let action = command.get("action").and_then(Value::as_str);
  match command.get("op").and_then(Value::as_str) {
    Some(
      "state" | "session" | "wait" | "capabilities" | "clips" | "timeline" | "edit_index"
      | "reference" | "picks" | "cut_reference",
    ) => true,
    #[cfg(feature = "visual-tests")]
    Some("window_frame") => true,
    Some("transition") if action == Some("inspect") => true,
    Some("camera") if action == Some("recommend") => true,
    Some("effects") if matches!(action, Some("list" | "sample" | "keys" | "inspect")) => true,
    Some("render") => action == Some("status"),
    Some("shot" | "speed" | "transition" | "effects" | "camera") => {
      command["dry_run"] == true
        && matches!(
          action,
          Some(
            "patch"
              | "fade_to_playhead"
              | "set_curve"
              | "set"
              | "standard"
              | "align"
              | "apply"
              | "bypass"
              | "replace"
          )
        )
    }
    Some("source_tape") => action == Some("overview"),
    Some("source_viewer") => matches!(action, Some("reference" | "matches")),
    Some("scene") => {
      matches!(
        action,
        Some("list" | "placements" | "sample" | "visibility" | "continuity" | "assets" | "pin")
      ) || command["dry_run"] == true && action == Some("apply")
    }
    Some("mesh") => action == Some("state"),
    Some("assets") => matches!(action, Some("list" | "state")),
    Some("timeline_snap") => command["seek"] != true,
    Some("timeline_marks" | "preview_marks" | "viewer_durations") => action == Some("state"),
    Some("files") => matches!(action, Some("list" | "markers" | "waveform")),
    Some("history") => matches!(action, Some("get" | "list" | "diff" | "outputs")),
    Some("project") => action == Some("list"),
    Some("storyboard") => {
      matches!(
        action,
        Some("list" | "inspect" | "guide" | "check" | "checks" | "stop_checks" | "clear_checks")
      ) || (action == Some("set_guide") && command["dry_run"] == true)
    }
    Some("trim") => command["dry_run"] == true,
    Some("edit") => matches!(action, Some("list" | "export" | "changes")),
    Some("notes") => matches!(action, Some("list" | "export")),
    Some("music") => {
      matches!(
        action,
        None | Some("state" | "hits" | "tracks" | "sample" | "keys")
      ) || (matches!(action, Some("place" | "clip" | "volume")) && command["dry_run"] == true)
    }
    _ => false,
  }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
  #[cfg(feature = "visual-tests")]
  WindowFrame {
    // Consumed by the offscreen draw loop before dispatch.
    #[serde(rename = "wait_previews")]
    _wait_previews: Option<bool>,
  },
  #[cfg(feature = "visual-tests")]
  TestMotionKey(gestures::MotionGesture),
  #[cfg(feature = "visual-tests")]
  TestVolume(gestures::VolumeGesture),
  #[cfg(feature = "visual-tests")]
  TestMonitor {
    control: String,
    down: Option<bool>,
    drag_px: Option<i16>,
  },
  #[cfg(feature = "visual-tests")]
  TestGridSlider {
    start: f32,
    end: Option<f32>,
    #[serde(default)]
    reset: bool,
  },
  Capabilities {},
  State {},
  Session {},
  Wait {
    rendered: Option<bool>,
  },
  Clips {
    offset: Option<usize>,
    limit: Option<usize>,
    visible: Option<bool>,
    pool: Option<bool>,
  },
  SourceTape(tape::SourceRequest),
  SourceViewer(source_viewer::Request),
  MediaPool(studio::PoolRequest),
  Timeline {},
  TimelineSnap {
    tape_ms: u64,
    tolerance_ms: Option<u64>,
    #[serde(default)]
    seek: bool,
  },
  EditIndex {
    offset: Option<usize>,
    limit: Option<usize>,
    pool: Option<bool>,
    filter: Option<studio::IndexFilter>,
  },
  Reference {},
  Picks {},
  CutReference {},
  Reload {},
  Filter(review::Filter),
  Flag {
    segment_id: String,
    decision: review::Flag,
  },
  View(review::View),
  Marks(review::Marks),
  TimelineMarks(tape::TimelineMarks),
  PreviewMarks(source_viewer::PreviewAction),
  ViewerDurations(source_viewer::DurationAction),
  Sequence {
    shots: Vec<drafts::ShotInput>,
  },
  Trim {
    shots: Vec<drafts::ShotInput>,
    #[serde(default)]
    dry_run: bool,
  },
  Move {
    #[serde(alias = "clip_id")]
    segment_id: Option<String>,
    shot_id: Option<String>,
    to_shot: usize,
  },
  Remove {
    #[serde(alias = "clip_id")]
    segment_id: Option<String>,
    shot_id: Option<String>,
  },
  Undo {},
  Redo {},
  Seek(playback::Seek),
  Transport(playback::Transport),
  Cut(playback::Cut),
}

impl Review {
  pub(crate) fn connect_agent(
    &mut self,
    server: Server,
    tracks: Vec<PathBuf>,
    window: &Window,
    cx: &mut Context<Self>,
  ) {
    self.agent_tracks = tracks;
    let folder = self.clips_dir.clone();
    let offscreen = self.offscreen;
    self.control.worker = Some(cx.spawn_in(window, async move |view, cx| {
      loop {
        cx.background_executor()
          .timer(Duration::from_millis(16))
          .await;
        let Some(mut request) = server.try_recv() else {
          continue;
        };
        // A waiting observer must leave the command queue free for edits.
        if request.command["op"] == "watch" {
          let result = cx.update(|window, cx| {
            view.update(cx, |view, cx| {
              view.start_watch(&folder, request, window, cx)
            })
          });
          if !matches!(result, Ok(Ok(()))) {
            break;
          }
          continue;
        }
        let command = request.command.take();
        let deadline = Instant::now() + Duration::from_secs(3);
        if command["op"] == "wait" {
          let rendered = command["rendered"].as_bool();
          while Instant::now() < deadline
            && cx
              .update(|window, cx| {
                view
                  .update(cx, |view, cx| {
                    if offscreen && view.studio.mixer.open {
                      // A hidden window may not have drawn since the edit.
                      // Start and settle its meter pass before the final draw.
                      view.request_meters(cx);
                    }
                    !view
                      .agent_settled(!offscreen && rendered.unwrap_or_else(|| window.is_visible()))
                  })
                  .unwrap_or(false)
              })
              .unwrap_or(false)
          {
            cx.background_executor()
              .timer(Duration::from_millis(16))
              .await;
          }
        }
        // A hidden window has no display ticks. Thumbnail and waveform jobs
        // load one item per surface per draw. Only a paused screenshot needs
        // those extra frames. Bound the work well below the socket deadline.
        #[cfg(feature = "visual-tests")]
        if offscreen && command["op"] == "window_frame" {
          // A native AVPlayerView is outside the GPUI scene. Decode the
          // paused sample on demand from the exact asset in the player.
          let still = view
            .read_with(cx, |v, _| {
              if v.mesh.is_some()
                || v.transport_rate() != 0.
                || v.viewer_skim().is_some()
                || v.snapshot.seeking
                || !v.snapshot.ready
                || v.monitor_position().is_some()
                || v.comparison.active()
              {
                return None;
              }
              Some((
                v.player.as_ref().ok()?.loaded_asset()?,
                v.snapshot.source_ms,
                v.viewer.readback_extent(source_viewer::Pane::Timeline),
              ))
            })
            .ok()
            .flatten();
          if let Some((asset, at, extent)) = still {
            let image = cx
              .background_executor()
              .spawn(async move { asset.viewer_still(at, extent) })
              .await;
            if let Some(frame) = image {
              let _ = view.update(cx, |v, _| {
                v.control.still = Some(std::sync::Arc::new(gpui::RenderImage::new([frame])))
              });
            }
          }
          let source = view
            .read_with(cx, |v, _| v.source_viewer_still())
            .ok()
            .flatten();
          if let Some((asset, at, extent)) = source {
            let image = cx
              .background_executor()
              .spawn(async move { asset.viewer_still(at, extent) })
              .await;
            if let Some(frame) = image {
              let _ = view.update(cx, |v, _| {
                v.control.source_still = Some(std::sync::Arc::new(gpui::RenderImage::new([frame])))
              });
            }
          }
          let until = Instant::now() + Duration::from_secs(2);
          while command["wait_previews"] != false
            && Instant::now() < until
            && cx
              .update(|window, cx| {
                draw_offscreen(window, cx);
                view
                  .read_with(cx, |v, _| v.transport_rate() == 0. && v.previews_pending())
                  .unwrap_or(false)
              })
              .unwrap_or(false)
          {
            cx.background_executor()
              .timer(Duration::from_millis(20))
              .await;
          }
        }
        let result = cx.update(|window, cx| {
          // Draw outside the Review borrow. Never present this scene.
          // A just-finished thumbnail may have freed a slot after the
          // bounded wait. Schedule the next visible tile before reporting
          // that the readback is settled.
          if offscreen
            && (command["op"] == "window_frame"
              || (command["op"] == "wait" && command["rendered"] != false))
          {
            draw_offscreen(window, cx);
          }
          view.update(cx, |view, cx| {
            if view.clips_dir != folder {
              return request
                .respond(json!({"ok":false, "error":"The window switched clip folders."}));
            }
            let write = !read_only(&command);
            let binding = view.next_binding(&command);
            let background = command["background"] == true
              || command["target_sequence"]
                .as_str()
                .is_some_and(|id| view.tabs.contains_key(id) || view.reviewing_revision(id));
            if write {
              view.flush_history(cx);
            }
            let mut target = command["target_sequence"].as_str().map(str::to_owned);
            if matches!(command["op"].as_str(), Some("project" | "history")) {
              target = command["sequence_id"].as_str().map(str::to_owned);
            }
            let op = command["op"].as_str().unwrap_or_default();
            let project = op == "project";
            let operation = command["action"]
              .as_str()
              .map_or_else(|| op.into(), |action| format!("{op}.{action}"));
            let view_transition = matches!(
              operation.as_str(),
              "transition.select" | "transition.preview_trim" | "transition.cancel_trim"
            );
            let record = write
              && !view_transition
              && (matches!(
                op,
                "trim"
                  | "move"
                  | "remove"
                  | "undo"
                  | "redo"
                  | "shot"
                  | "transition"
                  | "speed"
                  | "camera"
                  | "music"
                  | "cut"
              ) || matches!(
                operation.as_str(),
                "project.replace"
                  | "scene.apply"
                  | "mesh.apply"
                  | "effects.patch"
                  | "effects.replace"
                  | "effects.bypass"
                  | "assets.insert_image"
                  | "assets.set_music"
              ));
            let local_view = matches!(op, "timeline_marks" | "preview_marks" | "viewer_durations")
              || view_transition
              || operation == "effects.view";
            let update_uses = write && !local_view && (background || target.is_some());
            let working = target.as_deref().filter(|_| {
              target::supports_target(&command) || (background && operation == "project.replace")
            });
            view.drafts.book.agent = true;
            let ready = working.map_or(Ok(()), |id| view.ensure_review_head(id, cx));
            let response = ready.and_then(|()| {
              view.with_working_tab(working, cx, |view, cx| {
                let data = view.execute(command, write, window, cx)?;
                if record && let Some(id) = target.clone().or_else(|| view.tape.sequence_id.clone())
                {
                  view.record_cut(&id, Some(&operation)).map_err(|e| {
                    view.drafts.error = Some(format!("Could not record draft. {e}"));
                    "The edit is in memory but the draft write failed.".to_owned()
                  })?;
                }
                Ok(data)
              })
            });
            #[cfg(feature = "visual-tests")]
            if let Some(frame) = view.control.still.take() {
              cx.drop_image(frame, Some(window));
            }
            #[cfg(feature = "visual-tests")]
            if let Some(frame) = view.control.source_still.take() {
              cx.drop_image(frame, Some(window));
            }
            view.drafts.book.agent = false;
            if update_uses {
              view.refresh_library_uses(cx);
            }
            let response = match response {
              Ok(Execution::Import(import)) => {
                return view.start_frame_import(import, request, binding.flatten(), window, cx);
              }
              Ok(Execution::Ready(data)) => {
                // Summarize after the revision was recorded and any historical
                // preview has been put back, just like a project.list read.
                let data = if project {
                  view.project_summary()
                } else {
                  data
                };
                if write {
                  if let Some(next) = binding {
                    view.control.agent_sequence = next;
                  }
                  view.control.revision += 1;
                  if background && !local_view {
                    view.control.background_revision = view.control.revision;
                  }
                  window.refresh();
                  cx.notify();
                }
                json!({"ok":true, "data":data, "state":view.agent_state(window,cx)})
              }
              Err(error) => json!({"ok":false,"error":error,"state":view.agent_state(window,cx)}),
            };
            request.respond(response);
          })
        });
        let Ok(Ok(())) = result else { break };
      }
    }));
  }

  pub(super) fn agent_pending(&self) -> bool {
    self.loading
      || self
        .mesh
        .as_ref()
        .is_some_and(|m| m.waiting() && !m.playing())
      || self.assets.pending()
      || self.outputs_pending()
      || self.video_preview_pending()
      || self.source_viewer_pending()
      || self.tape.handoff_pending()
      || self.tape.wheel_seek.is_some()
      || self.drafts.busy()
      || self.files.saving()
      || self.files.reading_headers()
      || self.flags.saving()
      || self.notes.saving()
      || self.any_music_loading()
      || self.transport_rate() == 0. && self.studio.mixer.pending()
      || self.skim.pending()
      || self.offscreen && self.skim.active() && self.skim.busy()
      || self.comparison.decoding()
      || self.snapshot.seeking
      || matches!(self.media, MediaState::Loading)
      || (matches!(self.media, MediaState::Loaded { .. })
        && !self.snapshot.ready
        && self.snapshot.error.is_none())
  }

  fn agent_settled(&self, rendered: bool) -> bool {
    !self.agent_pending() && (!rendered || self.control.rendered == self.control.revision)
  }

  fn agent_view_state(&self, window: &Window, cx: &Context<Self>) -> Value {
    let layout = self.panel_layout(window.viewport_size().width);
    let pool_width = if self.showing_storyboard_grid() {
      f32::from(window.viewport_size().width) as u16
    } else {
      layout.media_pool
    };
    let inspector = layout.inspector > 0;
    let panels = self.active_panels();
    let zoom_return = if self.files.active() {
      self.recording_zoom_return()
    } else {
      self.tape_zoom_return()
    };
    let (viewport, span) = if self.files.active() {
      let span = self.file_view_span();
      (span.start..span.end, span.end - span.start)
    } else {
      self.viewport_state()
    };
    let mut view = json!({
      "page":self.viewer_page(), "layout":self.layout(), "viewport":viewport, "viewport_span_ms":span,
      "zoom_return":zoom_return.map(viewport::Viewport::zoom_return),
      "fixed_playhead":self.preview.as_ref().map(|_|self.studio.fixed_playhead),
      "filmstrips":self.panels.filmstrips,"waveforms":!self.waveforms.hidden,
      "waveform_scale":self.waveforms.scale,
      "source_tape":self.tape.enabled, "cinema":panels.cinema, "skim":!self.skim.disabled,
      "media_pool":panels.pool, "inspector":panels.inspector,
      "visible_panels":{"media_pool":layout.media_pool > 0,"inspector":inspector},
      "media_pool_width":panels.widths.media_pool, "inspector_width":panels.widths.inspector,
      "viewer_guides":panels.viewer.guides, "viewer_guide_region":self.guide_region(),
      "viewer_zoom":panels.viewer.zoom, "viewer_center":panels.viewer.center,
      "viewer_tools":panels.viewer_tools, "viewer_region":self.viewer.region(),
      "notes_width":panels.widths.notes, "panel_widths":layout,
      "library_columns":self.preview.as_ref().filter(|_|pool_width>0 && !self.assets.open()).map(|_|self.shot_pool_columns(pool_width)),
      "curves":self.preview.as_ref().map(|_| !self.studio.hide_curves),
      "timeline_thumbnails":self.preview.as_ref().map(|_| self.studio.tracks.thumbnails),
      "video_height":self.preview.as_ref().map(|_| self.studio.tracks.video_height),
      "audio_height":self.preview.as_ref().map(|_| self.studio.tracks.audio_height),
      "track_heights":self.preview.as_ref().map(|_| self.track_heights(window.viewport_size())) ,
      "timecode_entry":self.clock.editing(window),
      "clock_input":self.clock_input(window),
      "first_visible_key":self.first_visible_key(inspector),
      "inspector_section":self.preview.as_ref().map(|_|self.studio.section),
      "query":self.search.read(cx).query(), "usage":self.usage, "score":self.score,
      "decision":self.flag_filter, "flag_counts":self.preview.is_none().then_some(self.flag_counts),
    });
    let sequence = self.preview.is_some();
    view["scene_inspector"] = json!(self.scene_target());
    view["scene_stack_expanded"] =
      json!(self.inspecting_layers() && self.tape.layers.stack_expanded);
    view["scene_properties"] = json!(self.tape.layers.properties && self.scene_target().is_some());
    view["scene_input"] = self.scene_input_state();
    view["scene_move"] = self.scene_move_state();
    view["layer_navigation"] = json!(self.layer_navigation());
    view["revision_details"] = json!(self.revision_details_state());
    view["output_history"] = self.output_history_state();
    view["output_comparison"] = self.output_comparison_state();
    view["return_target"] = self.return_target().map_or(Value::Null, |t| t.state(self));
    view["media_pool_origin"] = self.media_pool_origin().map_or(Value::Null, |o| o.state());
    view["layer_picker"] = json!(self.picking_layer());
    view["layer_pick"] = json!(self.pick_state());
    view["layer_comparison"] = json!(self.layer_comparison());
    view["preview_visibility"] = json!(self.visibility_preview());
    view["solo_tracks"] = json!(self.solo_tracks());
    view["solo_gap"] = json!(self.solo_gap());
    view["layer_contribution"] = json!(self.layer_contribution());
    view["layer_background"] = self.layer_background_state();
    self.input_scan_state(&mut view);
    view["pin_preview"] = json!(self.pin_preview_state());
    view["frame_difference"] = json!(self.frame_difference());
    view["volume_curve"] = json!(sequence.then_some(self.studio.volume_curve));
    view["audio_input"] = self.audio_input_state();
    view["video_input"] = self.video_input_state();
    view["timeline_options"] = json!(sequence.then_some(self.studio.timeline_options));
    view["storyboard"] = self.storyboard_state(cx);
    self.describe_observer(&mut view);
    view["timeline_collapsed"] = json!(sequence.then_some(self.timeline_collapsed()));
    view["playback_options"] = json!(sequence.then_some(self.studio.playback_options));
    view["playback_resolution"] = json!(sequence.then_some(self.studio.playback_resolution));
    view["transition_input"] = self.transition_input_state();
    view["transition_curve"] = json!(sequence.then(|| {
      inspector
        && self
          .current_edit()
          .is_some_and(|e| self.show_transition_curve(e))
    }));
    view["clip_gain"] = json!(sequence.then_some(self.studio.clip_gain));
    view["mixer"] = json!(sequence.then_some(self.studio.mixer.open));
    view["hovered_key"] = json!(self.hovered_key_state());
    view["sequence_tabs"] = self.sequence_tab_state();
    view["monitor_sections"] = json!(self.monitor_sections(layout.viewer, inspector));
    view["tape_overview"] = self.source_overview_state(window);
    view["file_mode"] = json!(self.files.mode);
    view["file_grid_columns"] = json!(self.files.grid_columns);
    view["library_grid_columns"] = json!(sequence.then_some(self.studio.grid_columns));
    view["grid_max_columns"] = json!(
      (layout.media_pool > 0 && (sequence || self.files.active()))
        .then(|| grid::Columns::max_for(layout.media_pool))
    );
    view["file_sort"] = json!(self.files.sort);
    view["file_sort_menu"] = json!(self.files.sort_open);
    view["file_rows"] = json!(self.files.drawn_rows(layout.media_pool));
    view["library_rows"] = if self.assets.open() {
      Value::Null
    } else {
      json!(self.drawn_library_rows(pool_width))
    };
    view["file_list_columns"] = json!(self.files.list_columns(layout.media_pool));
    view["file_sort_pending"] = json!(self.files.sorting_files());
    view["file_tape"] = json!(self.files.file_tape_enabled());
    view["file_tape_id"] = json!(self.files.file_tape_id());
    view["file_inspector"] = json!(self.files.inspector);
    view["file_markers"] = json!(self.files.active().then_some(!self.files.hide_markers));
    view["file_columns"] = json!((self.files.active() && layout.media_pool > 0).then(|| {
      self
        .files
        .mode
        .columns(layout.media_pool, self.files.grid_columns)
    }));
    view["file_count"] = json!(self.files.count());
    view["file_query"] = json!(self.file_search.read(cx).query());
    view["file_marker_query"] = json!(self.file_marker_search.read(cx).query());
    view["file_scope"] = json!(self.files.scope);
    view["file_review"] = self.file_review_state();
    view["file_usage"] = json!(self.files.usage);
    view["file_usage_counts"] = json!(self.files.counts);
    view["file_marked_count"] = json!(self.files.marked_count());
    view["files_unclipped"] = json!(self.files.scope == files::Scope::Unclipped);
    view["library_mode"] = json!(sequence.then_some(self.studio.pool_mode));
    view["library_source_file"] = json!(sequence.then_some(&self.studio.pool_recording));
    view["library_scope"] = json!(sequence.then_some(self.studio.scope));
    view["library_query"] = json!(sequence.then(|| self.pool_search.read(cx).query()));
    view["library_reveal"] = self.pool_lookup_state(cx);
    view["source_menu"] = self.source_menu_state();
    view["source_match_menu"] = self.match_menu_state();
    view["index_filter"] = json!(sequence.then_some(self.studio.index_filter));
    view["timeline_markers"] = json!(sequence.then_some(!self.studio.tracks.hide_clip_markers));
    view["preload_indicators"] = json!(!self.studio.hide_preload_indicators);
    view["preview_marks"] = json!(sequence.then_some(!self.studio.hide_preview_marks));
    view["snapping"] = json!(sequence.then(|| self.snapping()));
    view["snap_target"] = json!(self.snap_target());
    view["timeline_occupied_only"] = json!(sequence.then_some(self.studio.tracks.occupied_only));
    view["timeline_layer_rows"] = json!(sequence.then(|| self.timeline_layer_rows()));
    view["timeline_reuse"] = json!(sequence.then_some(!self.studio.tracks.hide_reuse));
    view["reuse_count"] = json!(sequence.then(|| self.reuses().items.len()));
    view["index_reuse"] = json!(sequence.then(|| self.current_reuse().map(|i| i + 1)));
    view["viewer_markers"] = json!(panels.viewer.markers);
    view["source_monitor"] = self.source_monitor_state();
    view["viewer_tools_target"] =
      json!((self.show_viewer_tools() && self.source_viewer_visible()).then(|| self.tool_pane()));
    view["viewer_marker"] = json!(self.viewer_marker());
    view["index_marker"] = json!(sequence.then(|| self.current_index_marker().map(|i| i + 1)));
    view
  }

  fn agent_state(&self, window: &Window, cx: &Context<Self>) -> Value {
    let media = match self.media {
      MediaState::Empty => "empty",
      MediaState::Loading => "loading",
      MediaState::Loaded { .. } if self.snapshot.error.is_some() => "failed",
      MediaState::Loaded { .. } if self.snapshot.ready => "ready",
      MediaState::Loaded { .. } => "preparing",
      MediaState::Failed(_) => "failed",
    };
    let shot = self.current_row().map(|row| row + 1);
    let tape_ms = self.tape_position();
    let mut state = json!({
      "revision":self.control.revision, "rendered_revision":self.control.rendered,
      "offscreen":self.offscreen,"window_active":window.is_window_active(),
      "window_visible":window.is_visible(), "settled":self.agent_settled(false), "loading":self.loading, "load_failed":self.load_error.is_some(),
      "clip_count":self.library.clips.len(), "unreadable_clips":self.library.errors.len(),
      "visible_count":self.visible.len(), "shot":shot, "segment_id":self.current().map(|c| &c.segment_id),
      "sequence_id":self.tape.sequence_id,
      "project":self.project.as_ref().map(|p| &p.name),
      "shot_id":self.selected.filter(|_| self.preview.is_some()).map(|key| self.shot_id(key)),
      "clip_id":self.current().map(|c| &c.segment_id),
      "flag":self.selected.and_then(|index|self.flags.get(self.tape.placements.source(index))), "flag_error":self.flags.error().is_some(),
      "flags_pending":self.flags.saving(),
      "media":media, "playing":self.snapshot.playing, "rate":self.transport_rate(), "muted":self.muted,
      "handoff_pending":self.tape.handoff_pending(),
      "seeking":self.snapshot.seeking, "source_ms":self.snapshot.ready.then_some(self.snapshot.source_ms),
      "tape_ms":tape_ms, "duration_ms":self.tape_duration(),
      "timecode":self.preview.as_ref().map(|_| playhead::format(tape_ms)),
      "source_time":self.snapshot.ready.then(||format_time(self.snapshot.source_ms)),
      "range":self.selection(), "mark_drag": self.dragged_mark(), "marker":self.point_index.map(|index|index+1),
      "edit":self.agent_edit_state(),"cut":self.comparison.agent_cut_state(),
      "music":self.agent_music_state(),"notes":self.agent_notes_state(),
      "view":self.agent_view_state(window, cx),
      "effects":self.effects_state(),"render":self.render_state(),
    });
    state["frame_import"] = self
      .control
      .frame_import
      .as_ref()
      .map(frames::Progress::state)
      .into();
    state["source_proxy"] = self.source_proxy().into();
    state["edit_points"] = self.edit_points_state();
    state["jog"] = self.jog.map(playhead::Jog::state).unwrap_or(Value::Null);
    state["preload"] = self.preload_state();
    state["playback_stats"] = self.playback_stats().into();
    state["playback_preview"] = self.playback_preview().into();
    state["play_around"] = self.active_play_around().map_or(Value::Null, |p| {
      json!({
        "clock":if self.preview.is_some() { "timeline" } else { "source" },
        "anchor_ms":p.anchor_ms,"start_ms":p.start_ms,"end_ms":p.end_ms
      })
    });
    state["version_view"] = self.version_view_state().unwrap_or(Value::Null);
    state["mixer"] = self.mixer_state();
    state["files"] = self.file_state(cx);
    state["preview_marks"] = self.preview_marks_state();
    state["viewer_durations"] = self.viewer_durations_state();
    state["timeline_marks"] = self.timeline_marks_state(None);
    state["recording"] = self.recording_state();
    state["tape_skim"] = self.tape_skim_state();
    state["pool_skim"] = self.pool_skim_state();
    state["source_viewer"] = self.source_viewer_state().unwrap_or(Value::Null);
    state["source_matches"] = self.source_match_state();
    state["assets"] = self.asset_state();
    state["mesh"] = self.mesh_state(false);
    if self.mesh.is_some() {
      state["view"]["page"] = json!("mesh");
    }
    if self.files.active() {
      state["duration_ms"] = json!(self.snapshot.end_ms.saturating_sub(self.snapshot.start_ms));
      state["tape_ms"] = Value::Null;
    }
    state
  }

  fn execute(
    &mut self,
    mut command: Value,
    write: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Execution, String> {
    let target = command
      .as_object_mut()
      .and_then(|fields| fields.remove("target_sequence"));
    let parked = self.resolve_target(&command, target.as_ref(), write)?;
    if let Some(expected) = command
      .as_object_mut()
      .and_then(|f| f.remove("if_revision"))
    {
      let id = if matches!(command["op"].as_str(), Some("project" | "history")) {
        command["sequence_id"].as_str()
      } else {
        self.edit_view(parked).tape.sequence_id.as_deref()
      };
      self.check_revision(id, &expected)?;
    }
    if write
      && let Some(expected) = command
        .as_object_mut()
        .and_then(|m| m.remove("if_file_tape"))
    {
      let id = self
        .files
        .file_tape_id()
        .ok_or("Wait for the File Tape in Files.")?;
      if expected.as_str() != Some(id) {
        return Err("The file list changed. Read the File Tape again.".into());
      }
    }
    if (write || command["dry_run"] == true || command["op"] == "trim")
      && let Some(expected) = command
        .as_object_mut()
        .and_then(|fields| fields.remove("if_timeline"))
    {
      let guarded = if command["op"] == "project" && command["background"] == true {
        let id = command["sequence_id"]
          .as_str()
          .ok_or("Specify a sequence ID.")?;
        if self.tabs.contains_key(id) {
          Some(id)
        } else if self.tape.sequence_id.as_deref() == Some(id) && !self.comparing_versions() {
          None
        } else {
          return Err("Open the named sequence before checking its timeline.".into());
        }
      } else {
        parked
      };
      self.edit_view(guarded).check_timeline(&expected)?;
    }
    if write && let Some(id) = parked {
      let tab = &self.tabs[id];
      if self.loading || self.drafts.busy() || tab.comparison.active() || tab.music.loading() {
        return Err(
          "Finish the target sequence's pending operation or cut adjustment first.".into(),
        );
      }
    }
    if write
      && self.files.saving()
      && (command["op"] == "reload"
        || matches!(command["op"].as_str(), Some("project" | "files"))
          && matches!(command["action"].as_str(), Some("refresh" | "reload")))
    {
      return Err("Wait for the new clip before reloading the library.".into());
    }
    if self.mesh.is_some()
      && write
      && parked.is_none()
      && command["op"] != "mesh"
      && !(target.is_some() && command["op"] == "scene" && command["action"] == "apply")
      && !(command["op"] == "project" && command["action"] == "focus")
      && !(cfg!(feature = "visual-tests") && self.offscreen && command["op"] == "test_monitor")
    {
      return Err("Close motion review before changing the underlying viewer.".into());
    }
    if write && parked.is_none() {
      let test_input =
        cfg!(feature = "visual-tests") && self.offscreen && command["op"] == "test_monitor";
      #[cfg(feature = "visual-tests")]
      let finish_test_drag = test_input
        && command["drag_px"].is_null()
        && (self.tape.ruler_drag_x().is_some()
          && command["control"] == "timeline-ruler"
          && command["down"] == false
          || self.tape.music_drag.as_ref().is_some_and(|drag| {
            command["control"] == "key-escape"
              || command["control"] == drag.control() && command["down"] == false
          })
          || self.tape.mixer_drag.is_some_and(|drag| {
            command["control"] == "key-escape"
              || command["control"] == drag.control() && command["down"] == false
          })
          || self.tape.transition_drag.is_some_and(|drag| {
            command["control"] == "key-escape"
              || command["control"] == drag.control() && command["down"] == false
          })
          || self.tape.video_drag.is_some_and(|drag| {
            command["control"] == "key-escape"
              || command["control"] == drag.control() && command["down"] == false
          })
          || self.tape.gain_drag.is_some_and(|drag| {
            command["control"] == "key-escape"
              || command["control"] == drag.control() && command["down"] == false
          }));
      #[cfg(not(feature = "visual-tests"))]
      let finish_test_drag = false;
      #[cfg(feature = "visual-tests")]
      let test_preview = test_input
        && self.preview_drag.as_ref().is_some_and(|drag| {
          command["control"] == "key-escape" && command["drag_px"].is_null()
            || command["control"] == drag.control && command["down"] == false
        });
      #[cfg(not(feature = "visual-tests"))]
      let test_preview = false;
      #[cfg(feature = "visual-tests")]
      let test_jog = test_input
        && self.jog.is_some_and(|j| {
          command["control"] == "key-escape" && command["drag_px"].is_null()
            || command["control"] == j.control() && command["down"].is_boolean()
        });
      #[cfg(not(feature = "visual-tests"))]
      let test_jog = false;
      let finish_test_move = test_input
        && self.viewer.slide.is_some()
        && command["drag_px"].is_null()
        && (command["control"] == "key-escape"
          || command["control"] == "primary-picture" && command["down"] == false);
      if self.transition_trim.is_some()
        && !test_input
        && !(command["op"] == "transition"
          && matches!(
            command["action"].as_str(),
            Some("preview_trim" | "commit_trim" | "cancel_trim")
          ))
        && command["op"] != "project"
      {
        return Err("Apply or cancel the pending transition trim first.".into());
      }
      if self.transition_entry.is_some() && !test_input {
        return Err("Finish entering the transition duration with Enter or Esc.".into());
      }
      if self.scene_entry.is_some() && !test_input {
        return Err("Finish entering the scene value with Enter or Esc.".into());
      }
      if self.video_entry.is_some() && !test_input {
        return Err("Finish entering clip video settings with Enter or Esc.".into());
      }
      if self.audio_entry.is_some() && !test_input {
        return Err("Finish entering clip audio with Enter or Esc.".into());
      }
      if self.clock.editing(window)
        && !test_input
        && !(command["op"] == "project" && command["action"] == "focus")
      {
        return Err("Finish entering the viewer time with Enter or Esc.".into());
      }
      if self.loading
        || self.scrub.is_some()
        || self.tape.dragging() && !finish_test_drag
        || self.panel_drag.is_some()
        || self.jog.is_some() && !test_jog
        || self.preview_drag.is_some() && !test_preview
        || self.viewer.dragging() && !finish_test_move
        || self.source_viewer_dragging()
        || self.dragging_wipe()
        || self.notes.composing()
          && !(test_input
            && matches!(
              command["control"].as_str(),
              Some("key-escape" | "detach-point")
            ))
        || self.notes.saving()
        || self.search.read(cx).is_composing()
        || self.pool_search.read(cx).is_composing()
        || self.file_search.read(cx).is_composing()
        || self.file_marker_search.read(cx).is_composing()
        || self.files.composing(cx)
      {
        return Err("Finish loading, dragging or writing before changing the viewer.".into());
      }
      let navigate = command["op"] == "files"
        || command["op"] == "project"
          && matches!(
            command["action"].as_str(),
            Some(
              "library" | "source" | "open" | "match_frame" | "open_layer" | "next" | "previous"
            )
          );
      if self.drafts.busy()
        && !(navigate && !self.drafts.blocks_navigation())
        && !(command["op"] == "edit" && command["action"] == "cancel_compare")
      {
        return Err("An edit operation is in progress.".into());
      }
      if self.comparison.playing()
        && !(command["op"] == "transport" && command["action"] == "pause")
      {
        return Err("Pause the cut trial first.".into());
      }
    }
    if write
      && parked.is_none()
      && self.files.active()
      && !matches!(
        command["op"].as_str(),
        Some(
          "files"
            | "mesh"
            | "scene"
            | "assets"
            | "marks"
            | "storyboard"
            | "view"
            | "transport"
            | "seek"
            | "project"
            | "history"
            | "reload"
            | "test_grid_slider"
            | "test_monitor"
        )
      )
    {
      return Err("Return to Clips or open a sequence before changing clip decisions.".into());
    }
    if command.get("if_return_target").is_some() {
      if target.is_some()
        || self
          .return_target()
          .is_none_or(|t| t.request(self) != command)
      {
        return Err("The return target changed. Read view.return_target again.".into());
      }
      let resume = command["op"] == "history";
      command.as_object_mut().unwrap().remove("if_return_target");
      let result = self.execute_now(None, command, window, cx)?;
      if resume {
        self.close_outputs(cx);
      }
      return Ok(Execution::Ready(result));
    }
    if crate::agent::imports_frames(&command) {
      return frames::Import::parse(command).map(Execution::Import);
    }
    self
      .execute_now(parked, command, window, cx)
      .map(Execution::Ready)
  }

  fn execute_now(
    &mut self,
    parked: Option<&str>,
    command: Value,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    match command["op"].as_str() {
      Some("storyboard") => return self.agent_storyboard(parked, command, cx),
      Some("scene") => return self.agent_scene(parked, command, cx),
      Some("mesh") => return self.agent_mesh(command, window, cx),
      Some("assets") => return self.agent_assets(parked, command, window, cx),
      Some("files") => return self.agent_files(command, window, cx),
      Some("effects" | "camera" | "shot" | "transition" | "speed") => {
        return self.agent_effects(parked, command, cx);
      }
      Some("render") => return self.render_target(parked, command, cx),
      Some("history") => return self.agent_revisions(command, cx),
      Some("project") => {
        self.agent_project(command, window, cx)?;
        return Ok(Value::Null);
      }
      Some("edit") => return self.agent_edit(parked, command, window, cx),
      Some("notes") => return self.agent_notes(command, window, cx),
      Some("music") => return self.agent_music(parked, command, window, cx),
      _ => {}
    }
    let request = serde_json::from_value::<Command>(command)
      .map_err(|error| format!("Invalid command. {error}"))?;
    match request {
      Command::Capabilities {} => {
        use workspace::Panel::*;
        let widths = |sequence| {
          json!({
            "media_pool":MediaPool.bounds(sequence),"inspector":Inspector.bounds(sequence),"notes":Notes.bounds(sequence)
          })
        };
        let mut capabilities = json!({
          "panel_widths":{"auto":0,"library":widths(false),"sequence":widths(true)},
          "watch_topics":watch::TOPICS, "max_watch_ms":watch::MAX_WAIT_MS,
          "schema_version":1,"operations":OPS, "time_unit":"ms", "shot_base":1,
          "effects_actions":["list","sample","keys","inspect","hold","patch","replace","bypass","view","loop_join"],
          "camera_actions":["recommend","apply"],"shot_actions":["patch","fade_to_playhead"],"speed_actions":["set_curve"],
          "transition_actions":["inspect","select","standard","set","set_curve","align","preview_trim","commit_trim","cancel_trim"],"render_actions":["frame","range","export","status","cancel"],
          "render_status":{"timeout_status_request":true,"audio":true,"is_current":true,"changed_inputs":["timeline","music"],"kind":["frame","range","export"],"range_unit":"ms","dimensions":true,"view":true},
          "timecode":{"format":"HH:MM:SS:FF","fps":crate::render::FPS,"drop_frame":false,"relative":true},
          "source_time":{"format":"[H:]MM:SS.mmm","relative":true},
          "play_around":{"before_ms":transport::DEFAULT_ROLL_MS,"after_ms":transport::DEFAULT_ROLL_MS},
          "zoom":["fit","toggle_fit","clip","recording","center","frames","in","out"],"min_viewport_span_ms":tape::MIN_VIEWPORT_SPAN,
          "library_modes":["grid","list","index"],"pool_search":true,
          "storyboard_actions":["list","inspect","guide","set_guide","check","checks","stop_checks","clear_checks"],"storyboard_filters":studio::ShotFilter::ALL,
          "timeline_thumbnails":["filmstrip","head_tail","none"],
          "track_heights":{"auto":0, "video":tape::Track::Video.bounds(),"audio":tape::Track::Audio.bounds()},
          "timeline_lanes":["video","source_audio","camera","scene_camera","speed","music"],"curves":true,
          "monitor_views":["program","source","framing","source_incoming","framing_incoming","source_follow","framing_follow"],
          "target_sequence":true,"background_sequences":true,
          "history_actions":["list","get","diff","outputs","preview_output","compare_output","verify","preview","resume","branch","checkout","restore","discard","panel"],"if_revision":true,
          "project_actions":["list","library","open","source","match_frame","open_layer","replace","focus","reload","snapshot","preview_snapshot","menu","previous","next"],
          "edit_actions":["list","picks","select","open","compare","compare_timeline","cancel_compare","changes","locate_change","switch","edit_active","save","export","keep_editing","return","discard"],
          "notes_actions":["list","add","update","resolve","jump","original","inspect","previous","next","panel","export"],
          "marks_actions":["in","out","go_in","go_out","adjust","clear","set","marker","next","previous","play","loop"],
          "transport_actions":playback::TRANSPORT, "cut_actions":playback::CUTS,
        });
        capabilities["if_return_target"] = json!(true);
        capabilities["preview_visibility"] = json!(true);
        capabilities["layer_alpha"] = json!(true);
        capabilities["layer_continuity"] = json!(true);
        capabilities["solo_tracks"] = json!(true);
        capabilities["export_audio"] = json!(["mix", "copy_music"]);
        capabilities["scene_actions"] = json!([
          "list",
          "visibility",
          "continuity",
          "placements",
          "sample",
          "assets",
          "pin",
          "import_frames",
          "export_png",
          "apply"
        ]);
        capabilities["scene_auto_holds"] = json!(true);
        capabilities["scene_placement_filters"] = json!(["track", "query", "same_input_as"]);
        capabilities["scene_sample_point"] = json!({"coordinates":"normalized","order":"front_to_back","coverage":["surface","texture"]});
        capabilities["scene_adjust_fields"] = scene::adjust_fields();
        capabilities["scene_move_point"] =
          json!({"space":"normalized_program","axes":["x","y"],"time":"output_ms"});
        capabilities["scene_edits"] = json!([
          "replace_shot",
          "adjust",
          "move_point",
          "key",
          "replace",
          "camera",
          "primary",
          "track",
          "insert",
          "patch",
          "remove",
          "remove_track",
          "reorder",
          "move",
          "clear"
        ]);
        capabilities["scene_sources"] = json!([
          "clip",
          "animation",
          "frames",
          "text",
          "light",
          "solid",
          "sequence"
        ]);
        capabilities["mesh_scene_versions"] = json!(crate::mesh::SCENE_VERSIONS);
        capabilities["mesh_inspect_program_point"] = json!(true);
        capabilities["mesh_actions"] = json!([
          "state",
          "pick",
          "pick_mode",
          "select_part",
          "find_part",
          "clear_exposure",
          "backdrop",
          "frame_artwork",
          "frame_part",
          "follow_part",
          "highlight_part",
          "fit",
          "rebase",
          "inspect",
          "locate",
          "apply",
          "open",
          "close",
          "shot",
          "seek",
          "order_change",
          "mode",
          "wire",
          "loop",
          "play",
          "pause",
          "parameter",
          "layer",
          "solo",
          "reset"
        ]);
        capabilities["comparison_layouts"] = json!(["split", "single", "wipe"]);
        capabilities["comparison_references"] =
          json!(["reference", "reference_revision", "reference_sequence"]);
        capabilities["music_actions"] = json!([
          "state", "tracks", "load", "set", "hits", "place", "clip", "keys", "volume", "sample",
          "align", "undo", "remove"
        ]);
        capabilities["music_place"] = json!({"source":["source_ms","hit"],"target":["tape_ms","shot_id"],"default_target":"playhead","dry_run":true});
        let fade_curves = json!({
          "fields":["fade_in_midpoint_pct","fade_out_midpoint_pct"],
          "range":[crate::fades::FadeCurve::MIN, crate::fades::FadeCurve::MAX],
          "linear":crate::fades::FadeCurve::default(),"interpolation":"rational_amplitude"
        });
        capabilities["music_clip"] = json!({
          "curves":fade_curves,
          "source":["in_ms","out_ms"],"placement":"tape_ms",
          "linear_fades":["fade_in_ms","fade_out_ms"],"reset":true,"dry_run":true
        });
        capabilities["music_volume"] = json!({
          "actions":["keys","set","remove_source_ms","duck"],"dry_run":true,
          "max_keys":crate::soundtrack::VolumeCurve::MAX_KEYS,
          "gain_percent":[0,crate::soundtrack::VolumeCurve::MAX_GAIN],
          "interpolation":"linear_amplitude"
        });
        capabilities["playback_stats"] = Self::playback_capabilities();
        capabilities["playback_resolution"] = json!(["auto", "full", "half", "quarter"]);
        capabilities["perspectives"] = json!(["camera", "canvas", "scene"]);
        capabilities["timeline_modes"] = json!(["tracks", "shots", "shot"]);
        capabilities["observer"] = json!({"zoom":[0.15,10],"pan":[-4,4],"pitch_deg":[-89,89],"yaw_deg":true,"spread":true,"camera_inset":true,"guides":true,"reset":true});
        capabilities["timeline_options"] = true.into();
        capabilities["shot_ms"] =
          json!({"origin":"dominant_start","end":"exclusive","shot_id":"optional"});
        capabilities["timeline_collapsed"] = true.into();
        capabilities["fixed_playhead"] = true.into();
        capabilities["playback_options"] = true.into();
        capabilities["transition"] = json!({
          "kinds":["cut","dissolve","fade","whip","blur"],"duration_units":["duration_ms","duration_frames"],
          "fps":crate::render::FPS,"standard_ms":1000,"timing":"overlap","inspect_after_edit":true,
          "alignments":["overlap","start","center","end"],"handles":"clip_bounds",
          "positions":["start","first_third","middle","last_third","end"],
          "curve":{"action":"set_curve","select":"show_curve","track":"v1",
            "presets":["linear","ease_in","ease_out","ease_in_out"],
            "custom":["start_slope_pct","end_slope_pct"],"slope_pct":[0,crate::timing::TransitionCurve::MAX]},
          "trim":{"action":"set","field":"trim","preview":"preview_trim","commit":"commit_trim","cancel":"cancel_trim"}
        });
        capabilities["clip_video"] = json!({
          "op":"shot","action":"patch","field":"video","inspector_section":"video",
          "opacity_pct":[0,100],"stills":true,
          "fades":{"fields":["fade_in_ms","fade_out_ms"],"timebase":"shot_output_ms",
            "interpolation":"linear_opacity","track":"v1","to_playhead":["in","out"]}
        });
        capabilities["clip_audio"] = json!({
          "op":"shot","action":"patch","field":"audio","muted":true,
          "balance":[-crate::effects::ClipAudio::MAX_BALANCE,crate::effects::ClipAudio::MAX_BALANCE],
          "inspector_section":"audio", "channels":["left","right"],
          "fades":{"fields":["fade_in_ms","fade_out_ms"],"timebase":"shot_output_ms",
            "interpolation":"linear_amplitude","curves":fade_curves,"to_playhead":["in","out"]},
          "gain_db":[crate::effects::AudioGain::MIN_DB,crate::effects::AudioGain::MAX_DB]
        });
        capabilities["mixer"] = Self::mixer_capabilities();
        capabilities["assets_actions"] = json!(assets::ACTIONS);
        capabilities["assets_layouts"] = json!(["dock", "browser"]);
        capabilities["assets_align_playheads"] = json!(true);
        capabilities["assets_reposition"] = json!(true);
        capabilities["image_max_ms"] = json!(library::inputs::HOLD_MS);
        capabilities["comparison_wipe_axes"] = json!(["vertical", "horizontal"]);
        capabilities["resume_comparison"] = json!(true);
        capabilities["sequence_monitors"] = json!(true);
        capabilities["preload_indicators"] = true.into();
        capabilities["preview_marks"] = json!(true);
        capabilities["viewer_durations_actions"] = json!(["state", "match"]);
        capabilities["preview_marks_actions"] = json!(["state", "go", "adopt", "fit", "adjust"]);
        capabilities["timeline_marks_actions"] = json!([
          "state",
          "in",
          "out",
          "go_in",
          "go_out",
          "clear_in",
          "clear_out",
          "clear",
          "set",
          "adjust",
          "shot",
          "play",
          "loop",
          "zoom"
        ]);
        capabilities["index_filters"] = json!(["all", "transitions", "markers", "reused"]);
        capabilities["event_base"] = json!(1);
        capabilities["index_marker_base"] = json!(1);
        capabilities["index_reuse_base"] = json!(1);
        capabilities["snapping"] = json!(true);
        capabilities["timeline_occupied_only"] = json!(true);
        capabilities["timeline_reuse"] = json!(true);
        capabilities["timeline_markers"] = json!(true);
        capabilities["viewer_markers"] = json!(true);
        capabilities["library_source_file"] = json!(true);
        capabilities["library_scopes"] = json!(["in_cut", "all", "files", "layers", "program"]);
        capabilities["media_pool_actions"] = json!([
          "storyboard",
          "shot_inputs",
          "skim",
          "open_skim",
          "reveal",
          "track",
          "input_uses",
          "back",
          "menu"
        ]);
        capabilities["source_viewer_actions"] = json!([
          "load",
          "match",
          "matches",
          "reverse_match",
          "mark_match",
          "match_menu",
          "load_skim",
          "reference",
          "focus",
          "hide",
          "show",
          "seek",
          "go_start",
          "go_end",
          "jog",
          "play",
          "pause",
          "reverse",
          "forward",
          "step_back",
          "step_forward",
          "in",
          "out",
          "mark_all",
          "adjust",
          "go_in",
          "go_out",
          "clear_in",
          "clear_out",
          "clear",
          "play_range",
          "loop",
          "play_around",
          "mute",
          "close"
        ]);
        capabilities["source_viewer_focus"] = json!(["source", "timeline"]);
        capabilities["source_viewer_seek"] = json!(["source_ms", "source_time"]);
        capabilities["jog"] =
          json!({"min_frames":i16::MIN,"max_frames":i16::MAX,"allow_zero":false});
        capabilities["timecode"]["compact"] = json!(true);
        capabilities["source_time"]["compact"] = json!(true);
        capabilities["seek_key_base"] = json!(1);
        capabilities["source_tape_actions"] = json!(["overview", "frame_recording", "skim"]);
        capabilities["file_tape"] = json!(true);
        capabilities["file_tape_zoom"] =
          json!(["fit", "toggle_fit", "recording", "center", "in", "out"]);
        capabilities["if_file_tape"] = json!(true);
        capabilities["file_viewport_start_ms"] = json!(true);
        capabilities["tape_viewport_start_ms"] = json!(true);
        capabilities["viewport_center_ms"] = json!(true);
        capabilities["file_tape_center_ms"] = json!(true);
        capabilities["file_scopes"] = json!(["all", "clipped", "unclipped", "marked"]);
        capabilities["file_review_scopes"] = json!(["visible", "current"]);
        capabilities["file_usage"] = json!(["all", "used", "unused"]);
        capabilities["file_modes"] = json!(["list", "grid"]);
        capabilities["grid_column_range"] = json!([0, grid::MAX_COLUMNS]);
        capabilities["file_sort_by"] = json!(files::order::Field::ALL);
        capabilities["file_sort_directions"] = json!(["asc", "desc"]);
        capabilities["file_inspectors"] = json!(["clips", "shots", "markers"]);
        capabilities["file_marker_base"] = json!(1);
        capabilities["file_markers"] = json!(true);
        capabilities["file_marker_query"] = json!(true);
        capabilities["files_actions"] = json!([
          "sort",
          "reveal",
          "tape_view",
          "list",
          "markers",
          "open",
          "match",
          "match_layer",
          "focus_match",
          "mark_match",
          "clear_match",
          "filter",
          "clips",
          "review_clips",
          "end_review",
          "refresh",
          "skim",
          "waveform",
          "locate",
          "show_shots",
          "locate_shot",
          "mark_clip",
          "create_clip",
          "compose_clip",
          "form_frame",
          "save_clip",
          "cancel_clip"
        ]);
        capabilities["flag_filters"] = json!(flags::Filter::ALL);
        capabilities["viewer_zoom"] = json!([1., viewer::MAX_ZOOM]);
        capabilities["viewer_center"] = json!([0., 1.]);
        capabilities["viewer_tools"] = json!(true);
        capabilities["source_monitor"] = json!(["zoom", "center", "guides", "markers"]);
        capabilities["viewer_guides"] = json!({
          "aspect": std::iter::once(viewer::Aspect::Original).chain(viewer::Aspect::OPTIONS).collect::<Vec<_>>(),
          "enabled":true, "thirds":true, "center":true, "action_safe":true, "title_safe":true
        });
        return Ok(capabilities);
      }
      #[cfg(feature = "visual-tests")]
      Command::TestMotionKey(gesture) => self.test_motion_key(gesture, window, cx)?,
      #[cfg(feature = "visual-tests")]
      Command::TestVolume(gesture) => self.test_volume(gesture, window, cx)?,
      #[cfg(feature = "visual-tests")]
      Command::TestMonitor {
        control,
        down,
        drag_px,
      } => self.test_monitor(&control, down, drag_px, window, cx)?,
      #[cfg(feature = "visual-tests")]
      Command::TestGridSlider { start, end, reset } => {
        self.test_grid_slider(start, end, reset, window, cx)?
      }
      #[cfg(feature = "visual-tests")]
      Command::WindowFrame { .. } => {
        if !(self.offscreen || window.is_visible()) || !self.agent_settled(true) {
          return Err("Wait for a settled visible or offscreen viewer.".into());
        }
        return self.capture_scene(window);
      }
      Command::State {} => {}
      Command::Session {} => return crate::session::snapshot(self, window, cx),
      Command::Wait { rendered } => {
        if !self.agent_settled(rendered.unwrap_or_else(|| self.offscreen || window.is_visible())) {
          return Err("Still waiting on the viewer. Check state or wait again.".into());
        }
      }
      Command::SourceTape(request) => return self.agent_source_tape(request, window, cx),
      Command::SourceViewer(source_viewer::Request::Reference {}) => {
        return self.source_viewer_reference();
      }
      Command::SourceViewer(source_viewer::Request::Matches {}) => {
        return self.source_match_details();
      }
      Command::SourceViewer(request) => self.source_viewer_action(request, window, cx)?,
      Command::MediaPool(request) => self.agent_media_pool(request, window, cx)?,
      Command::Timeline {} => return Ok(self.edit_view(parked).agent_timeline()),
      Command::EditIndex {
        offset,
        limit,
        pool,
        filter,
      } => {
        return self.agent_index(
          parked,
          offset.unwrap_or(0),
          limit.unwrap_or(100),
          pool.unwrap_or(false),
          filter,
          cx,
        );
      }
      Command::Clips {
        offset,
        limit,
        visible,
        pool,
      } => {
        return self.agent_clips(
          offset.unwrap_or(0),
          limit.unwrap_or(100),
          visible.unwrap_or(false),
          pool.unwrap_or(false),
          cx,
        );
      }
      Command::Reference {} => return self.agent_reference(),
      Command::Picks {} | Command::CutReference {} => {
        let json = if matches!(request, Command::Picks {}) {
          self
            .pick_reference()
            .ok_or("No shareable picks are ready.")?
        } else {
          self
            .cut_reference()
            .ok_or("Open a cut and wait for both frames.")?
        };
        return serde_json::from_str(&json).map_err(|_| "Unable to prepare the reference.".into());
      }
      Command::Reload {} => {
        if self.files.active() {
          self.refresh_files(cx);
        } else if self.project.is_some() {
          self.require_review()?;
          self.reload_project(cx)?;
        } else {
          self.require_review()?;
          self.reload(cx);
        }
      }
      Command::Sequence { shots } => {
        self.require_review()?;
        if self.source_dir.is_none() {
          return Err("Choose source media first.".into());
        }
        let sequence = drafts::Sequence::assemble(&self.library.clips, shots)?;
        self.focus_player(window, cx);
        self.park_review(sequence.indices, None, cx);
        self.set_edit_tape(&sequence.trims, sequence.placements, sequence.effects);
        self.tape.mark_new_sequence();
        self.seek_tape(0, 0., cx);
        return Ok(self.edit_view(None).agent_timeline());
      }
      Command::Trim { shots, dry_run } => return self.agent_trim(parked, shots, dry_run, cx),
      Command::Move {
        segment_id,
        shot_id,
        to_shot,
      } => {
        let row = self
          .edit_view(parked)
          .locate(segment_id.as_deref(), shot_id.as_deref())?;
        let to = Some(to_shot.checked_sub(1).ok_or("Shot numbers start at one.")?);
        self.change_shot(parked, row, to, cx)?;
      }
      Command::Remove {
        segment_id,
        shot_id,
      } => {
        let row = self
          .edit_view(parked)
          .locate(segment_id.as_deref(), shot_id.as_deref())?;
        self.change_shot(parked, row, None, cx)?;
      }
      Command::Undo {} | Command::Redo {} => {
        let redo = matches!(request, Command::Redo {});
        if let Some(id) = parked {
          self.parked_history(id, redo, cx)?;
        } else {
          self.agent_history(redo, window, cx)?;
        }
      }
      Command::Filter(filter) => self.agent_filter(filter, cx)?,
      Command::Flag {
        segment_id,
        decision,
      } => self.agent_flag(&segment_id, decision, window, cx)?,
      Command::View(view) => self.agent_view(view, window, cx)?,
      Command::Marks(action) => self.agent_marks(action, window, cx)?,
      Command::ViewerDurations(action) => {
        self.apply_duration_action(action, cx)?;
        return Ok(self.viewer_durations_state());
      }
      Command::PreviewMarks(action) => {
        self.apply_preview_mark(action, window, cx)?;
        return Ok(self.preview_marks_state());
      }
      Command::TimelineMarks(action) => {
        self.apply_timeline_marks(parked, action, cx)?;
        return Ok(self.timeline_marks_state(parked));
      }
      Command::TimelineSnap {
        tape_ms,
        tolerance_ms,
        seek,
      } => {
        return self.agent_timeline_snap(tape_ms, tolerance_ms, seek, window, cx);
      }
      Command::Seek(target) => self.agent_seek(target, cx)?,
      Command::Cut(action) => self.agent_cut(action, window, cx)?,
      Command::Transport(action) => self.agent_transport(action, window, cx)?,
    }
    Ok(Value::Null)
  }

  fn require_review(&self) -> Result<(), String> {
    if self.preview.is_some() || self.files.active() {
      Err("Return to source review first.".into())
    } else {
      Ok(())
    }
  }

  pub(in crate::review) fn agent_row(
    &self,
    clip_id: Option<&str>,
    shot_id: Option<&str>,
  ) -> Result<usize, String> {
    self.tape.placements.locate(
      &self.library.clips,
      self.visible.iter().copied(),
      clip_id,
      shot_id,
    )
  }
}
