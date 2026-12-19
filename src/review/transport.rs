mod around;
mod controls;
mod edits;
pub(super) use around::DEFAULT_ROLL_MS;
pub(super) use controls::TransportBar;

use super::*;
use gpui::{Focusable, KeyDownEvent, PathBuilder, point};

#[derive(Clone, Copy)]
pub(super) enum Transport {
  PreviousEdit,
  NextEdit,
  PreviousClip,
  StepBack,
  Toggle,
  StepForward,
  NextClip,
  Reverse,
  Stop,
  Forward,
}

pub(super) fn shuttle_rate(rate: f32, reverse: bool) -> f32 {
  let direction = if reverse { -1. } else { 1. };
  direction * (rate * direction * 2.).clamp(1., 4.)
}

impl Review {
  pub(super) fn pause_for_input(&mut self, cx: &mut Context<Self>) {
    self.tape.stop_autoplay();
    self.pause_monitor(cx);
    if let Ok(player) = &mut self.player {
      player.pause();
    }
    self.refresh_player(cx);
    self.music.pause();
  }

  pub(super) fn review_key(
    &mut self,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.tape.mixer_drag.is_some() {
      if event.keystroke.key == "escape" {
        self.tape.mixer_drag = None;
        cx.notify();
      }
      cx.stop_propagation();
      return;
    }
    if self.tape.transition_drag.is_some() {
      if event.keystroke.key == "escape" {
        self.tape.transition_drag = None;
        cx.notify();
      }
      cx.stop_propagation();
      return;
    }
    if self.tape.video_drag.is_some() {
      if event.keystroke.key == "escape" {
        self.tape.video_drag = None;
        cx.notify();
      }
      cx.stop_propagation();
      return;
    }
    if self.tape.gain_drag.is_some() {
      if event.keystroke.key == "escape" {
        self.cancel_clip_gain(cx);
      }
      cx.stop_propagation();
      return;
    }
    if self.tape.music_drag.is_some() {
      if event.keystroke.key == "escape" {
        self.cancel_music_drag(cx);
      }
      cx.stop_propagation();
      return;
    }
    if self.dragging_wipe() {
      if event.keystroke.key == "escape" {
        self.cancel_wipe(cx);
      }
      cx.stop_propagation();
      return;
    }
    if self.dragged_mark().is_some() {
      if event.keystroke.key == "escape" {
        self.cancel_mark_drag(cx);
      }
      cx.stop_propagation();
      return;
    }
    if self.viewer.dragging() {
      if event.keystroke.key == "escape" {
        self.cancel_view_pan(cx);
      }
      cx.stop_propagation();
      return;
    }
    if self.panel_drag.is_some() {
      if event.keystroke.key == "escape" {
        self.cancel_panel_drag(cx);
      }
      cx.stop_propagation();
      return;
    }
    if event.keystroke.key == "y"
      && event.keystroke.modifiers.alt
      && !event.keystroke.modifiers.platform
      && !event.keystroke.modifiers.control
      && !event.keystroke.modifiers.shift
      && !self.notes.composing()
      && self.focus.is_focused(window)
      && let Some(id) = self.picked_animation().map(str::to_owned)
    {
      if !event.is_held
        && let Err(error) = self.inspect_animation(&id, window, cx)
      {
        self.tape.layers.error = Some(error);
        cx.notify();
      }
      cx.stop_propagation();
      return;
    }
    if self.mesh_path.is_some()
      && event.keystroke.key == "y"
      && event.keystroke.modifiers.shift
      && !event.keystroke.modifiers.platform
      && !event.keystroke.modifiers.control
      && !event.keystroke.modifiers.alt
      && !self.notes.composing()
      && self.focus.is_focused(window)
    {
      if !event.is_held {
        self.mesh_shortcut(window, cx);
      }
      cx.stop_propagation();
      return;
    }
    if self.files.active() {
      self.file_key(event, window, cx);
      return;
    }
    if self.preview.is_some()
      && self
        .pool_search
        .read(cx)
        .focus_handle(cx)
        .is_focused(window)
    {
      if !self.pool_search.read(cx).is_composing() && !event.is_held {
        match event.keystroke.key.as_str() {
          "escape" => self.clear_pool_search(window, cx),
          "enter" => self.focus_player(window, cx),
          _ => return,
        }
        cx.stop_propagation();
      }
      return;
    }
    if self.assets.docked() && !self.notes.composing() && self.asset_key(event, window, cx) {
      cx.stop_propagation();
      return;
    }
    if self.note_key(event, window, cx) {
      return;
    }
    let key = &event.keystroke;
    let searching = self.search.read(cx).focus_handle(cx).is_focused(window);
    if !searching
      && (self.dual_viewer_shortcut(event, window, cx) || self.viewer_shortcut(event, window, cx))
    {
      cx.stop_propagation();
      return;
    }
    if key.key == "escape" {
      // A held key must not exit successive overlays and the cut underneath.
      if event.is_held {
        cx.stop_propagation();
        return;
      }
      if self.close_storyboard_menu(cx) {
        cx.stop_propagation();
      } else if self.preview.is_some()
        && (self.studio.timeline_options || self.studio.playback_options)
        && !self.active_panels().cinema
      {
        self.set_timeline_options(false);
        self.set_playback_options(false);
        cx.notify();
        cx.stop_propagation();
      } else if !searching && self.tape.layers.move_id.take().is_some() {
        cx.stop_propagation();
        cx.notify();
      } else if !searching && (self.picking_layer() || self.picking_pending()) {
        self.tape.layers.picker = Default::default();
        cx.stop_propagation();
        cx.notify();
      } else if !searching && !self.solo_tracks().is_empty() {
        self.set_solo_tracks(Vec::new(), cx);
        cx.stop_propagation();
      } else if !searching && !self.visibility_preview().is_empty() {
        self.exit_visibility_preview(cx);
        cx.stop_propagation();
      } else if !searching && !self.comparison.active() && self.active_panels().viewer_tools {
        self.toggle_viewer_tools(cx);
        cx.stop_propagation();
      } else if self.cancel_version_load(cx) {
        cx.stop_propagation();
      } else if self.active_panels().cinema {
        self.toggle_cinema(window, cx);
      } else if self.showing_outputs() {
        self.close_outputs(cx);
        cx.stop_propagation();
      } else if self.source_viewer_visible() {
        self.source_viewer_click(source_viewer::Request::Hide {}, window, cx);
        cx.stop_propagation();
      } else if !searching && self.layer_comparison().is_some() {
        self.close_input_comparison(cx);
        cx.stop_propagation();
      } else if self.board_lookup() && self.comparison_origin().is_some() {
        self.end_pick_preview(cx);
        cx.stop_propagation();
      } else if self.preview.is_some() && self.return_from_lookup(window, cx).is_ok() {
        cx.stop_propagation();
      } else if !self.comparing_versions() && self.return_target().is_some() {
        self.resume_visible_cut(window, cx);
        cx.stop_propagation();
      } else if self.preview.is_some() {
        self.end_pick_preview(cx);
        cx.stop_propagation();
      } else if searching {
        self.focus_player(window, cx);
      }
      return;
    }
    if !searching && self.preview.is_none() && self.source_shortcut(event, window, cx) {
      cx.stop_propagation();
      return;
    }
    if !searching
      && self.preview.is_some()
      && key.modifiers.platform
      && !key.modifiers.control
      && !key.modifiers.alt
      && key.key == "c"
      && (key.modifiers.shift || self.comparison.active())
    {
      if !event.is_held {
        if key.modifiers.shift {
          self.copy_edit(cx);
        } else {
          self.copy_cut(cx);
        }
      }
      cx.stop_propagation();
      return;
    }
    if !searching
      && self.preview.is_some()
      && key.modifiers.platform
      && !key.modifiers.shift
      && !key.modifiers.control
      && !key.modifiers.alt
      && key.key == "t"
    {
      if !event.is_held && !self.source_has_keys() && !self.assets.source_focused() {
        self.standard_transition(cx);
      }
      cx.stop_propagation();
      return;
    }
    if searching || key.modifiers.platform || key.modifiers.control {
      return;
    }
    if key.key == "c"
      && key.modifiers.alt
      && !key.modifiers.shift
      && self.focus.is_focused(window)
      && let Some(id) = self.picked_motion().map(str::to_owned)
    {
      if !event.is_held
        && let Err(error) = self.check_shot_input(Some(&id), self.scene_time(), cx)
      {
        self.tape.layers.error = Some(error);
        cx.notify();
      }
      cx.stop_propagation();
      return;
    }
    if key.key == "n" && key.modifiers.alt && !key.modifiers.shift && self.preview.is_some() {
      if !event.is_held && !self.tape.dragging() && !self.comparison.active() {
        self.studio.disable_snapping = !self.studio.disable_snapping;
        cx.notify();
      }
      cx.stop_propagation();
      return;
    }
    if key.key == "y" && !key.modifiers.shift && !key.modifiers.alt && self.preview.is_some() {
      if !event.is_held {
        self.set_fixed_playhead(!self.studio.fixed_playhead);
        cx.notify();
      }
      cx.stop_propagation();
      return;
    }
    if key.key == "f" && key.modifiers.alt && key.modifiers.shift && self.preview.is_some() {
      if !event.is_held && self.require_sequence_seek().is_ok() {
        self.find_source(None, studio::Destination::Clips, window, cx);
      }
      cx.stop_propagation();
      return;
    }
    if key.key == "f" && key.modifiers.alt && !key.modifiers.shift {
      if !event.is_held && self.current().is_some() {
        let result = self.match_file(cx);
        self.finish_navigation(result, window, cx);
      }
      cx.stop_propagation();
      return;
    }
    if key.key == "f" && key.modifiers.shift && !key.modifiers.alt && self.project.is_some() {
      if !event.is_held {
        self.match_shortcut(window, cx);
      }
      cx.stop_propagation();
      return;
    }
    if key.key == "v" && key.modifiers.shift && !key.modifiers.alt && !searching {
      if !event.is_held {
        if self.comparison_origin().is_some() {
          self.end_pick_preview(cx);
        } else if self.preview.is_none() {
          self.compare_versions(window, cx);
        } else if self.can_park_tab() && !self.cancel_version_load(cx) {
          self.timeline_compare_click(None, window, cx);
        }
      }
      cx.stop_propagation();
      return;
    }
    if !key.modifiers.alt && self.version_key(&key.key, key.modifiers.shift, event.is_held, cx) {
      cx.stop_propagation();
      return;
    }
    if key.key == "d" && !key.modifiers.alt && self.can_toggle_source_viewer() {
      if !event.is_held {
        self.toggle_source_viewer(key.modifiers.shift, window, cx);
      }
      cx.stop_propagation();
      return;
    }
    if self.tape.moving_shot() {
      cx.stop_propagation();
      return;
    }
    if self.preview.is_some()
      && !key.modifiers.alt
      && !key.modifiers.shift
      && matches!(key.key.as_str(), "backspace" | "delete")
    {
      if !event.is_held {
        self.remove_shot(cx);
      }
      cx.stop_propagation();
      return;
    }
    if self.preview.is_some()
      && key.modifiers.alt
      && !key.modifiers.shift
      && matches!(key.key.as_str(), "left" | "right")
    {
      if !event.is_held {
        self.nudge_shot(key.key == "right", cx);
      }
      cx.stop_propagation();
      return;
    }
    if key.key == "p" && key.modifiers.shift && !key.modifiers.alt {
      if !event.is_held {
        if self.preview.is_some() {
          self.play_edit(window, cx);
        } else {
          self.open_edit(window, cx);
        }
      }
      cx.stop_propagation();
      return;
    }
    if key.key == "h" && !key.modifiers.alt && self.music.attached() && self.tape.enabled {
      if !event.is_held {
        self.hits_key(key.modifiers.shift, window, cx);
      }
      cx.stop_propagation();
      return;
    }
    if key.key == "m" && !key.modifiers.alt {
      if !event.is_held {
        self.music_key(key.modifiers.shift, window, cx);
      }
      cx.stop_propagation();
      return;
    }
    if key.key == "w" && !key.modifiers.alt {
      if !event.is_held {
        self.toggle_waveforms(key.modifiers.shift, window, cx);
      }
      cx.stop_propagation();
      return;
    }
    if self.comparison.active()
      && !key.modifiers.shift
      && !key.modifiers.alt
      && self.comparison_key(&key.key, event.is_held, cx)
    {
      cx.stop_propagation();
      return;
    }
    if self.comparison.playing() {
      if !event.is_held && !key.modifiers.shift && !key.modifiers.alt {
        match key.key.as_str() {
          "p" => self.end_pick_preview(cx),
          "c" | "q" | "k" => self.stop_trial(cx),
          _ => return,
        }
        cx.stop_propagation();
      }
      return;
    }
    if self.comparison.active()
      && !matches!(
        key.key.as_str(),
        "p" | "q" | "c" | "z" | "=" | "+" | "-" | "left" | "right"
      )
    {
      return;
    }
    if self.preview.is_some()
      && !matches!(
        key.key.as_str(),
        "p"
          | "q"
          | "g"
          | "s"
          | "b"
          | "t"
          | "f"
          | "c"
          | "j"
          | "k"
          | "l"
          | "up"
          | "down"
          | "left"
          | "right"
          | "home"
          | "end"
          | "z"
          | "="
          | "+"
          | "-"
      )
    {
      return;
    }
    if key.modifiers.alt {
      match key.key.as_str() {
        "z" if self.tape.enabled && !key.modifiers.shift && !event.is_held => {
          self.zoom_tape(tape::Zoom::Frames, window, cx)
        }
        "up" | "down" if key.modifiers.shift && self.inspecting_layers() && !event.is_held => {
          let _ = self.step_placement(None, key.key == "down", window, cx);
        }
        "up" | "down" if !key.modifiers.shift && !event.is_held => {
          if self.inspecting_layers() {
            let _ = self.step_scene_key(key.key == "down", cx);
          } else if self.preview.is_some() {
            let _ = self.step_inspector_key(self.studio.section, key.key == "down", window, cx);
          } else {
            let _ = self.jump_recording(key.key == "down", window, cx);
          }
        }
        _ => return,
      }
    } else if let Some((flag, advance)) = flags::shortcut(&key.key, key.modifiers.shift) {
      if !event.is_held {
        self.flag_current(flag, advance, window, cx);
      }
    } else if key.modifiers.shift {
      match key.key.as_str() {
        "q" if self.preview.is_some() && !event.is_held => self.toggle_comparison(window, cx),
        "left" if self.preview.is_some() && !event.is_held => {
          self.play_cut(tape::CutCommand::Previous, window, cx)
        }
        "right" if self.preview.is_some() && !event.is_held => {
          self.play_cut(tape::CutCommand::Next, window, cx)
        }
        "z" if self.tape.enabled && !event.is_held => {
          self.zoom_tape(tape::Zoom::ToggleFit, window, cx)
        }
        "=" | "+" if self.tape.enabled => self.zoom_tape(tape::Zoom::In, window, cx),
        "up" => self.jump_marker(false, window, cx),
        "down" => self.jump_marker(true, window, cx),
        _ => return,
      }
    } else {
      match key.key.as_str() {
        "p" if !event.is_held => {
          if self.preview.is_some() {
            self.end_pick_preview(cx);
          } else {
            self.start_pick_preview(window, cx);
          }
        }
        "c" if self.preview.is_some() && !event.is_held => {
          self.play_cut(tape::CutCommand::Current, window, cx)
        }
        "q" if self.preview.is_some() && !event.is_held => self.toggle_comparison(window, cx),
        "=" | "+" if self.tape.enabled => self.zoom_tape(tape::Zoom::In, window, cx),
        "-" if self.tape.enabled => self.zoom_tape(tape::Zoom::Out, window, cx),
        "z" if self.tape.enabled && !event.is_held => self.zoom_tape(tape::Zoom::Clip, window, cx),
        "up" | "down" => {
          if self.preview.is_some() {
            let action = if key.key == "up" {
              Transport::PreviousEdit
            } else {
              Transport::NextEdit
            };
            self.transport(action, window, cx);
          } else {
            self.move_selection(if key.key == "up" { -1 } else { 1 }, cx);
          }
        }
        "left" => self.transport(Transport::StepBack, window, cx),
        "right" => self.transport(Transport::StepForward, window, cx),
        "j" if !event.is_held => self.transport(Transport::Reverse, window, cx),
        "k" => self.transport(Transport::Stop, window, cx),
        "l" if !event.is_held => self.transport(Transport::Forward, window, cx),
        "g" if !event.is_held && !self.comparison.active() => {
          let view = if self.monitor_view().is_framing() {
            crate::render::View::Program
          } else {
            self.inspection_view(true)
          };
          self.set_monitor_view(view, cx)
        }
        "b" if !event.is_held && !self.comparison.active() => self.hold_original(true, cx),
        "f" if !event.is_held => self.toggle_cinema(window, cx),
        "t" if self.preview.is_some() && !event.is_held => self.toggle_timeline_panel(window, cx),
        "t" if !event.is_held => self.toggle_tape(window, cx),
        "s" if !event.is_held => self.toggle_skim(window, cx),
        "v" if !event.is_held => self.toggle_pool_view(window, cx),
        "home" if self.tape.enabled => self.tape_edge(false, cx),
        "end" if self.tape.enabled => self.tape_edge(true, cx),
        "home" => self.set_point(None, window, cx),
        "x" if !event.is_held => {
          if let Some(index) = self.point_index {
            self.use_marker_range(index, window, cx);
          }
        }
        _ => return,
      }
    }
    cx.stop_propagation();
  }

  pub(super) fn transport(
    &mut self,
    command: Transport,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.clear_skim(cx);
    self.focus_player(window, cx);
    match command {
      Transport::PreviousEdit | Transport::NextEdit => {
        self.select_timeline(cx);
        let _ = self.jump_edit(matches!(command, Transport::NextEdit), cx);
        return;
      }
      Transport::PreviousClip if self.files.active() => return self.move_file(-1, cx),
      Transport::NextClip if self.files.active() => return self.move_file(1, cx),
      Transport::PreviousClip => return self.move_selection(-1, cx),
      Transport::NextClip => return self.move_selection(1, cx),
      Transport::Toggle => return self.toggle_playback(window, cx),
      _ => {}
    }
    if self.monitor_transport(command, cx) {
      return;
    }
    if matches!(command, Transport::Stop) && self.stop_handoff(cx) {
      return;
    }
    if !self.snapshot.ready || self.scrub.is_some() {
      return;
    }
    let rate = self.transport_rate();
    if matches!(command, Transport::Stop) {
      self.tape.stop_autoplay();
    } else {
      self.tape.cancel();
    }
    self.point_index = None;
    self.status = None;
    match command {
      Transport::StepBack | Transport::StepForward => {
        let back = matches!(command, Transport::StepBack);
        if (self.files.file_tape_enabled() && self.step_file_tape(back, cx))
          || (self.tape.enabled && self.step_across_cut(back, cx))
        {
          return;
        }
        if let Ok(player) = &mut self.player {
          player.step_frame(if back { -1 } else { 1 });
        }
      }
      Transport::Stop => {
        if let Ok(player) = &mut self.player {
          player.pause();
        }
      }
      Transport::Reverse | Transport::Forward => {
        let rate = shuttle_rate(rate, matches!(command, Transport::Reverse));
        if self.start_at_cut(rate, cx) {
          return;
        }
        if let Ok(player) = &mut self.player {
          player.shuttle(rate);
        }
      }
      _ => unreachable!(),
    }
    self.refresh_player(cx);
    cx.notify();
  }

  pub(super) fn viewer(
    &self,
    clip: Option<&Clip>,
    inspector: bool,
    width: Pixels,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> Div {
    if !self.comparison.playing()
      && let Some(two_up) = self.comparison_view(cx)
    {
      return two_up;
    }
    let ready = self.snapshot.ready;
    let skim = self.viewer_skim();
    let files = self.files.active();
    let source_ms = clip.map_or_else(|| self.file_time(), |clip| self.source_position(clip));
    let video = div()
      .relative()
      .flex_1()
      .min_h(px(0.))
      .w_full()
      .bg(rgb(0x050607))
      .map(|stage| {
        if let Some(frame) = skim {
          stage.child(frame.overlay())
        } else if let Some(surface) = self.monitor_surface(width, cx) {
          stage.child(surface)
        } else if let Ok(player) = &self.player
          && ready
        {
          let aspect = match self.media {
            MediaState::Loaded { aspect_ratio } => aspect_ratio,
            _ => 16. / 9.,
          };
          #[cfg(feature = "visual-tests")]
          if let Some(image) = self.control.still.as_ref() {
            return stage.child(self.viewer_picture(still_image(image.clone()), aspect, cx));
          }
          stage.child(self.viewer_picture(player.view(), aspect, cx))
        } else {
          let message = self
            .player
            .as_ref()
            .err()
            .or(self.snapshot.error.as_ref())
            .map(String::as_str)
            .unwrap_or_else(|| match &self.media {
              MediaState::Empty if files => "Choose a source file.",
              MediaState::Empty => "Choose the folder containing the original videos.",
              MediaState::Loading | MediaState::Loaded { .. } => "Loading video…",
              MediaState::Failed(error) => error,
            });
          stage.child(player_message(message.to_owned()))
        }
      })
      .children(self.clock_hint(playhead::Target::Primary, window));
    if self.comparison.playing() {
      return self.trial_view(video, cx);
    }
    let (current, total) = if files {
      self.files.playback_row()
    } else {
      (self.current_row(), self.visible.len())
    };
    let rate = self.transport_rate();
    let playing = rate != 0.;
    let preview = self.preview.is_some();
    let single = preview && !self.comparing_versions();
    let dual = self.dual_view();
    let compact = width < px(610.);
    // Keep the transport centered, including when a side panel is open.
    let tight = width < px(680.);
    let side_button = |button: Stateful<Div>| button.when(tight, |b| b.w(px(26.)));
    let controls = self.transport_controls(width, source_ms == self.snapshot.end_ms, cx);
    let viewer = div()
      .flex_1()
      .min_w(px(0.))
      .flex()
      .flex_col()
      .bg(rgb(PANEL))
      .children(self.version_header(width, inspector, cx))
      .child(match clip {
        Some(clip) => self.timeline_input(self.studio_bar(clip, inspector, width, window, cx), cx),
        None => self.file_header(inspector, window, cx),
      })
      .when(self.active_panels().viewer_tools && skim.is_none(), |bar| {
        // A pool skim temporarily covers Source. Reserve the tools row so
        // Timeline and the image under the pointer keep their geometry.
        let enabled = self.show_viewer_tools();
        bar.child(self.viewer_tools(width, cx).when(!enabled, |row| {
          row.relative().opacity(0.4).child(
            div()
              .id("inactive-viewer-tools")
              .absolute()
              .inset_0()
              .occlude(),
          )
        }))
      });
    if dual {
      return viewer.child(self.dual_monitors(video, width, controls, window, cx));
    }
    viewer.child(video).child(if let Some(frame) = skim {
      frame.caption(self, cx)
    } else {
      div()
        .flex_none()
        .h(px(40.))
        .flex()
        .items_center()
        .px_2()
        .child(
          div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .items_center()
            .gap(px(if tight { 2. } else { 6. }))
            .text_color(rgb(MUTED))
            .children(self.recording_controls(width, cx))
            .when_else(
              playing && rate != 1.,
              |label| label.child(format!("{rate}×")),
              |label| {
                if files {
                  return label.children(self.file_position_button(current, total, cx));
                }
                label.when((!preview || !compact) && current.is_some(), |l| {
                  let row = current.unwrap_or_default() + 1;
                  if compact && total >= 100 {
                    l.child(format!("{row}/{total}"))
                  } else {
                    l.child(format!("{row} / {total}"))
                  }
                })
              },
            )
            .children(self.cut_control(cx))
            .child(div().flex_1())
            .child(self.jog_wheel(playhead::Target::Primary, cx)),
        )
        .children(controls)
        .child(
          div()
            .flex_1()
            .flex()
            .gap_1()
            .when(tight, |bar| bar.gap(px(2.)))
            .items_center()
            .justify_end()
            .when(self.can_toggle_source_viewer(), |bar| {
              bar.child(side_button(self.source_viewer_toggle(cx)))
            })
            .child(self.play_around_button(cx))
            .child(self.viewer_tools_button(tight, cx))
            .when(!preview, |bar| {
              bar
                .when(!files, |b| b.child(self.notes_button(compact, cx)))
                .child(self.waveform_button(compact && !files, cx))
            })
            .when(single && self.visible.len() > 1, |bar| {
              bar.child(side_button(self.comparison_button(cx)))
            })
            .when(single && self.project.is_none(), |bar| {
              bar.child(side_button(self.back_to_review_button(cx)))
            })
            .children(self.version_cut_button(tight, cx))
            .child(side_button(self.mute_button(cx))),
        )
    })
  }

  pub(super) fn mute_button(&self, cx: &Context<Self>) -> Stateful<Div> {
    icon_button(
      "mute",
      if self.muted {
        Icon::Muted
      } else {
        Icon::Volume
      },
      self.muted,
      if self.muted {
        "Unmute playback    Monitor only · Export unchanged"
      } else {
        "Mute playback    Monitor only · Export unchanged"
      },
    )
    .when_else(
      self.snapshot.ready,
      |button| button.on_click(cx.listener(|view, _, window, cx| view.toggle_mute(window, cx))),
      |button| button.opacity(0.4).cursor_default(),
    )
  }
}

pub(super) fn symbol(command: Transport, playing: bool, color: u32) -> impl IntoElement {
  canvas(
    |_, _, _| (),
    move |bounds, (), window, _| {
      let reverse = matches!(
        command,
        Transport::StepBack
          | Transport::PreviousClip
          | Transport::PreviousEdit
          | Transport::Reverse
      );
      let position = |x: f32, y: f32| {
        let x = if reverse { 20. - x } else { x };
        bounds.origin + point(px(x), px(y))
      };
      let mut shape = PathBuilder::fill();
      let mut polygon = |vertices: &[(f32, f32)]| {
        shape.move_to(position(vertices[0].0, vertices[0].1));
        for &(x, y) in &vertices[1..] {
          shape.line_to(position(x, y));
        }
        shape.close();
      };
      match command {
        Transport::Toggle if playing => {
          for x in [4., 12.] {
            polygon(&[(x, 3.), (x + 4., 3.), (x + 4., 17.), (x, 17.)]);
          }
        }
        Transport::Toggle | Transport::Reverse | Transport::Forward => {
          polygon(&[(4., 2.), (18., 10.), (4., 18.)])
        }
        Transport::Stop => polygon(&[(4., 4.), (16., 4.), (16., 16.), (4., 16.)]),
        Transport::StepBack | Transport::StepForward => {
          polygon(&[(5., 4.), (7., 4.), (7., 16.), (5., 16.)]);
          polygon(&[(9., 4.), (17., 10.), (9., 16.)]);
        }
        Transport::PreviousClip
        | Transport::NextClip
        | Transport::PreviousEdit
        | Transport::NextEdit => {
          polygon(&[(3., 4.), (12., 10.), (3., 16.)]);
          polygon(&[(13., 4.), (15., 4.), (15., 16.), (13., 16.)]);
        }
      }
      if let Ok(shape) = shape.build() {
        window.paint_path(shape, rgb(color));
      }
    },
  )
  .size(px(20.))
}
