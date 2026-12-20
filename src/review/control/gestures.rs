//! Exercise the actual hit targets and dispatch path in a hidden GPUI
//! scene. These events stay in this window and never enter the OS queue.
use super::*;
use crate::fades::FadeEdge;
use gpui::{
  KeyDownEvent, Keystroke, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Point,
};
use std::{
  cell::{Cell, RefCell},
  collections::HashMap,
  rc::Rc,
};

pub(in crate::review) type MotionCenters =
  Rc<RefCell<HashMap<(Option<usize>, tape::MotionLane, usize), Point<Pixels>>>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MotionGesture {
  shot_id: Option<String>,
  inspector_section: tape::MotionLane,
  key_index: usize,
  #[serde(default)]
  hover_only: bool,
  drag_px: Option<i16>,
}

pub(super) type Center = Rc<Cell<Option<Point<Pixels>>>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct VolumeGesture {
  fade: Option<FadeEdge>,
  video_fade: Option<FadeEdge>,
  curve: Option<FadeEdge>,
  tape_ms: Option<u64>,
  shot_id: Option<String>,
  #[serde(default)]
  toggle_mute: bool,
  #[serde(default)]
  dx: i16,
  #[serde(default)]
  dy: i16,
  #[serde(default)]
  alt: bool,
  #[serde(default)]
  double: bool,
  #[serde(default)]
  hold: bool,
}
pub(super) type ButtonCenters = Rc<RefCell<HashMap<(FileButton, usize), Point<Pixels>>>>;
pub(super) type MonitorCenters = Rc<RefCell<HashMap<String, Point<Pixels>>>>;
pub(super) type PoolThumbnails = Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>;
pub(super) type ShotCells = Rc<RefCell<HashMap<usize, Point<Pixels>>>>;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum FileButton {
  PoolRecording,
  PoolClips,
  Usage,
  LocateShot,
  MarkerTab,
  FileMarker,
  MarkerRange,
  PreviousMarker,
  NextMarker,
  MarkerPin,
  ToggleMarkers,
  ReviewVisible,
  ReviewCurrent,
  EndReview,
  PreviousRecording,
  NextRecording,
  ZoomRecording,
  FrameRecording,
  FileTape,
  FrameFile,
  RevealFile,
  SortMenu,
  SortOption,
  SortColumn,
  OpenTapeSkim,
  EndTapeSkim,
  FitTape,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::review) struct RulerGesture {
  anchor: f32,
  pixels: Option<i16>,
  #[serde(default)]
  alt: bool,
  pinch: Option<f32>,
  #[serde(default)]
  file_tape: bool,
}

fn mouse_button(window: &mut Window, cx: &mut App, position: Point<Pixels>, down: bool) {
  modified_button(window, cx, position, down, false);
}

fn drag_pointer(
  window: &mut Window,
  cx: &mut App,
  position: &mut Point<Pixels>,
  delta: i16,
  along_y: bool,
) {
  let axis = if along_y {
    &mut position.y
  } else {
    &mut position.x
  };
  *axis += px(f32::from(delta));
  window.dispatch_event(
    PlatformInput::MouseMove(MouseMoveEvent {
      position: *position,
      pressed_button: Some(MouseButton::Left),
      ..Default::default()
    }),
    cx,
  );
  draw_offscreen(window, cx);
}

fn cancel_drag(window: &mut Window, cx: &mut App) {
  window.dispatch_event(
    PlatformInput::KeyDown(KeyDownEvent {
      keystroke: Keystroke::parse("escape").unwrap(),
      is_held: false,
      prefer_character_input: false,
    }),
    cx,
  );
  draw_offscreen(window, cx);
}

fn modified_button(
  window: &mut Window,
  cx: &mut App,
  position: Point<Pixels>,
  down: bool,
  shift: bool,
) {
  dispatch_button(
    window,
    cx,
    position,
    down,
    gpui::Modifiers {
      shift,
      ..Default::default()
    },
    MouseButton::Left,
  )
}

fn dispatch_button(
  window: &mut Window,
  cx: &mut App,
  position: Point<Pixels>,
  down: bool,
  modifiers: gpui::Modifiers,
  button: MouseButton,
) {
  let click_count = 1;
  let event = if down {
    PlatformInput::MouseDown(MouseDownEvent {
      modifiers,
      position,
      button,
      click_count,
      ..Default::default()
    })
  } else {
    PlatformInput::MouseUp(MouseUpEvent {
      modifiers,
      position,
      button,
      click_count,
    })
  };
  window.dispatch_event(event, cx);
}

impl Review {
  pub(in crate::review) fn measure_monitor(&self, id: &str) -> impl IntoElement + use<> {
    let id = id.to_owned();
    let buttons = self.control.monitor_buttons.clone();
    canvas(
      |_, _, _| (),
      move |bounds, _, window, _| {
        let visible = window.content_mask().bounds;
        // An exposed hit target can still hide the second line of a
        // transition button. Require room for both the label and timecode.
        if visible.contains(&bounds.center())
          && (!id.starts_with("transition-go-")
            || (visible.top() <= bounds.top() && bounds.bottom() <= visible.bottom()))
        {
          buttons.borrow_mut().insert(id.clone(), bounds.center());
        }
      },
    )
    .absolute()
    .inset_0()
    .size_full()
  }

  pub(super) fn test_monitor(
    &self,
    control: &str,
    down: Option<bool>,
    drag_px: Option<i16>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let stop_loop = control == "transition-loop" && self.studio.looped_join().is_some()
      || control == "shot-loop" && self.studio.looped_shot().is_some();
    let shot_card = control
      .strip_prefix("double-")
      .unwrap_or(control)
      .strip_prefix("shot-card-")
      .is_some_and(|n| n.parse::<usize>().is_ok());
    let watching = self.transport_rate() != 0.
      && self.supports_perspectives()
      && (shot_card
        || matches!(control, "studio-program" | "studio-canvas" | "studio-scene")
        || (self.external_lens().is_some()
          && matches!(control, "observer-picture" | "observer-camera")));
    // A focused field still takes keys while its picture is rendering.
    // These keystrokes have no dependency on measured click targets.
    let typing = self.scene_entry.is_some()
      && self.video_preview_pending()
      && (control.starts_with("scene:")
        || matches!(
          control,
          "key-up" | "key-down" | "key-backspace" | "key-enter" | "key-escape"
        ))
      && down.is_none()
      && drag_px.is_none();
    let moving = self.viewer.slide.is_some()
      && (control == "key-escape" || control == "primary-picture" && down == Some(false));
    if typing || moving {
      self.require_hidden_test_scene(window)?;
    } else if stop_loop || watching {
      // Playback never settles. Use measured controls only after the
      // hidden window has rendered this command revision.
      self.require_drawn_test_scene(window)?;
    } else {
      self.require_test_scene(window)?;
    }
    if matches!(control, "timeline-ruler" | "free-timeline-ruler") {
      return self.test_ruler_scrub(control == "free-timeline-ruler", down, drag_px, window, cx);
    }
    let (control, cancel) = match control {
      "cancel-wipe-drag" => ("wipe-divider", true),
      "cancel-source-pan" => ("source-picture", true),
      "cancel-source-grip-in" => ("source-grip-in", true),
      "cancel-source-grip-out" => ("source-grip-out", true),
      "cancel-record-grip-in" => ("record-grip-in", true),
      "cancel-record-grip-out" => ("record-grip-out", true),
      "cancel-primary-pan" => ("primary-picture", true),
      "cancel-jog" => ("jog", true),
      "cancel-source-jog" => ("source-jog", true),
      "cancel-music-move" => ("music-move", true),
      other => (other, false),
    };
    let (control, double) = match control.strip_prefix("reset-") {
      Some("mesh-gain") => ("mesh-gain", true),
      None if control == "double-transition-select" => ("transition-select", true),
      None if control.starts_with("double-shot-card-") => (&control["double-".len()..], true),
      Some(id @ ("mixer-a1" | "mixer-a2" | "mixer-main")) => (id, true),
      Some(
        id @ ("music-trim-in" | "music-trim-out" | "music-fade-in" | "music-fade-out"
        | "music-curve-in" | "music-curve-out"),
      ) => (id, true),
      _ => (control, false),
    };
    let mixer_drag = matches!(control, "mixer-a1" | "mixer-a2" | "mixer-main");
    let fade_curve = matches!(control, "music-curve-in" | "music-curve-out");
    let transition_curve = matches!(control, "transition-curve-start" | "transition-curve-end");
    let along_y = transition_curve
      || fade_curve
      || mixer_drag
      || control == "wipe-divider" && !self.vertical_wipe();
    let music_drag = fade_curve
      || matches!(
        control,
        "music-move"
          | "music-trim-in"
          | "music-trim-out"
          | "music-fade-in"
          | "music-fade-out"
          | "music-volume"
      );
    let jog = matches!(control, "jog" | "source-jog");
    let moving_jog = self.jog.is_some_and(|j| j.control() == control);
    let jog_input = jog || control == "key-escape" && self.jog.is_some();
    let slider_drag = jog
      || control == "primary-picture" && self.moving_layer()
      || matches!(
        control,
        "preview-source" | "preview-timeline" | "preview-ruler" | "mesh-gain" | "mesh-position"
      )
      || music_drag
      || transition_curve
      || mixer_drag
      || matches!(
        control,
        "audio-gain"
          | "audio-balance"
          | "video-opacity"
          | "transition-duration"
          | "transition-start"
          | "transition-end"
      );
    if (drag_px.is_some()
      && !slider_drag
      && !matches!(
        control,
        "tape-navigator"
          | "v1-first-handle"
          | "wipe-divider"
          | "source-ruler"
          | "asset-wave"
          | "record-ruler"
          | "source-grip-in"
          | "source-grip-out"
          | "record-grip-in"
          | "record-grip-out"
          | "source-picture"
          | "primary-picture"
          | "observer-picture"
          | "observer-camera"
          | "shot-scrub"
          | "reference-picture"
      ))
      || (cancel && drag_px.is_none())
      || (double && (down.is_some() || drag_px.is_some()))
    {
      return Err(
        "Use a drag distance for a picture, waveform, A2 strip or handle, ruler, tape overview or wipe divider.".into(),
      );
    }
    let entering = self.clock.editing(window);
    if let Some(text) = control.strip_prefix("mesh-search:") {
      use gpui::{EntityInputHandler, Focusable};
      let input = self
        .motion_search()
        .filter(|v| v.focus_handle(cx).is_focused(window))
        .ok_or("Focus motion search first.")?;
      if text.len() > 240 || text.chars().any(char::is_control) || down.is_some() {
        return Err("Use a short single-line motion query.".into());
      }
      input.update(cx, |field, cx| {
        field.replace_text_in_range(None, text, window, cx)
      });
      return Ok(());
    }
    let editing_audio = self.audio_entry.is_some();
    let editing_video = self.video_entry.is_some();
    let editing_scene = self.scene_entry.is_some();
    let editing_transition = self.transition_entry.is_some();
    if let Some(text) = control
      .strip_prefix("clock:")
      .or_else(|| control.strip_prefix("audio:"))
      .or_else(|| control.strip_prefix("video:"))
      .or_else(|| control.strip_prefix("scene:"))
      .or_else(|| control.strip_prefix("transition:"))
    {
      if !(entering && control.starts_with("clock:")
        || editing_audio && control.starts_with("audio:")
        || editing_video && control.starts_with("video:")
        || editing_scene && control.starts_with("scene:")
        || (editing_transition || self.transition_trim.is_some())
          && control.starts_with("transition:"))
        || down.is_some()
        || text.is_empty()
        || text.len() > 32
        || !text
          .bytes()
          .all(|b| b.is_ascii_digit() || b"+-:.".contains(&b))
      {
        return Err("Focus a numeric field and supply digits and separators.".into());
      }
      let text = text.to_owned();
      window.defer(cx, move |w, cx| {
        if w.is_visible() || w.is_window_active() {
          return;
        }
        for ch in text.chars() {
          let keystroke = Keystroke {
            key: ch.to_string(),
            key_char: Some(ch.to_string()),
            ..Default::default()
          };
          w.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
              keystroke: keystroke.clone(),
              is_held: false,
              prefer_character_input: false,
            }),
            cx,
          );
          w.dispatch_event(PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }), cx);
        }
      });
      return Ok(());
    }
    if entering
      && !matches!(
        control,
        "key-enter"
          | "key-escape"
          | "key-backspace"
          | "source-clock"
          | "program-clock"
          | "focus-source"
          | "focus-timeline"
      )
    {
      return Err("Finish the time entry first.".into());
    }
    let source = self.files.active()
      && matches!(
        control,
        "key-marker-back" | "key-marker-next" | "file-marker-search" | "key-enter" | "key-escape"
      );
    let tabs = self.project.is_some()
      && (matches!(
        control,
        "sequence-menu"
          | "project-shots"
          | "key-next-sequence"
          | "key-previous-sequence"
          | "sequence-tab-second"
          | "option-sequence-tab-second"
      ) || self.project_tabs.menu_open()
        && matches!(
          control,
          "sequence-choice"
            | "option-sequence-choice"
            | "key-compare-sequence"
            | "sequence-compare"
            | "key-home"
            | "key-end"
            | "key-up"
            | "key-down"
            | "key-enter"
            | "key-escape"
        ));
    // The live FPS button exists only during playback. Settings are
    // click-only and still require a settled, hidden and inactive window.
    let option_pick = matches!(
      control,
      "option-program-nw" | "option-program-ne" | "option-program-sw" | "option-program-se"
    ) && self.can_pick_layer();
    let playback_control = (option_pick
      || matches!(
        control,
        "previous-edit"
          | "next-edit"
          | "play-reverse"
          | "stop-playback"
          | "play-forward"
          | "preview-rate"
          | "sequence-frame-rate"
          | "playback-auto"
          | "playback-full"
          | "playback-half"
          | "playback-quarter"
          | "close-playback-options"
          | "program-nw"
          | "program-ne"
          | "program-sw"
          | "program-se"
      ))
      && down.is_none()
      && drag_px.is_none();
    if (self.preview.is_none()
      && !source
      && !control.starts_with("asset")
      && !control
        .strip_prefix("shift-")
        .unwrap_or(control)
        .starts_with("mesh-")
      && !(self.mesh.is_some()
        && matches!(
          control,
          "primary-picture"
            | "reference-picture"
            | "option-primary-picture"
            | "option-reference-picture"
            | "pinch-primary-picture"
            | "pinch-reference-picture"
            | "scroll-primary-picture"
            | "scroll-reference-picture"
        ))
      && !tabs
      && !jog_input
      && !entering
      && !matches!(
        control,
        "source-clock"
          | "previous-clip"
          | "next-clip"
          | "key-enter"
          | "play-around"
          | "key-around"
          | "key-alt-around"
          | "key-toggle-fit"
          | "fit-tape"
          | "fit-file"
          | "file-tape-fit"
          | "tape-navigator"
          | "playhead"
          | "show-file-time"
          | "file-layers-list"
          | "file-shots-list"
          | "library-layer-use"
          | "key-to-timeline"
          | "file-tape-center"
      ))
      || (self.comparison.active() && !matches!(control, "key-switch-viewer" | "key-compare-cut"))
      || (self.transport_rate() != 0. && !stop_loop && !watching && !playback_control && !jog_input)
    {
      return Err("Pause the viewer and select a control on the current page.".into());
    }
    let hold_drag = slider_drag && down == Some(true);
    let gain_release = matches!(
      control,
      "clip-gain-line" | "clip-fade-in" | "clip-fade-out" | "clip-curve-in" | "clip-curve-out"
    ) && down == Some(false)
      && self.tape.gain_drag.is_some()
      || matches!(control, "video-fade-in" | "video-fade-out")
        && down == Some(false)
        && self.tape.video_drag.is_some();
    if slider_drag {
      if down.is_some()
        && (cancel
          || hold_drag != drag_px.is_some()
          || !hold_drag
            && !moving_jog
            && !self
              .preview_drag
              .as_ref()
              .is_some_and(|drag| drag.control == control)
            && self.tape.music_drag.is_none()
            && self.tape.mixer_drag.is_none()
            && self.tape.gain_drag.is_none()
            && self.tape.transition_drag.is_none()
            && self.tape.video_drag.is_none()
            && self.viewer.slide.is_none())
      {
        return Err(
          "Start a control drag with a distance and release it without a distance.".into(),
        );
      }
    } else if !gain_release && down.is_some() != matches!(control, "hold-source" | "key-b") {
      return Err("Only hold-source and key-b require a down state.".into());
    }
    if matches!(
      control,
      "pair-tracks-down"
        | "pair-tracks-up"
        | "pair-scroll-down"
        | "pair-scroll-up"
        | "scene-scroll-down"
        | "scene-scroll-up"
        | "shots-scroll-down"
        | "shots-scroll-up"
        | "history-scroll-down"
        | "history-scroll-up"
    ) {
      let target = if control.starts_with("pair-tracks-") {
        "pair-tracks-viewport"
      } else if control.starts_with("pair-") {
        "pair-list-viewport"
      } else if control.starts_with("history-") {
        "history-changes-viewport"
      } else if control.starts_with("shots-") {
        "shots-input-viewport"
      } else {
        "scene-properties-viewport"
      };
      let position = *self
        .control
        .monitor_buttons
        .borrow()
        .get(target)
        .ok_or("Open the requested scroll area first.")?;
      let delta = if control.ends_with("-down") {
        -174.
      } else {
        174.
      };
      let event = PlatformInput::Scroll(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(delta))),
        ..Default::default()
      });
      window.defer(cx, move |w, cx| {
        if !w.is_visible() && !w.is_window_active() {
          w.dispatch_event(event, cx);
        }
      });
      return Ok(());
    }
    if let Some((gesture, id @ ("source-picture" | "primary-picture" | "reference-picture"))) =
      control.split_once('-')
      && matches!(gesture, "scroll" | "pinch")
    {
      let mut position = *self
        .control
        .monitor_buttons
        .borrow()
        .get(id)
        .ok_or("Wait for a visible viewer picture.")?;
      // An off-center anchor distinguishes pointer zoom from a toolbar step.
      position.x += px(32.);
      let input = if gesture == "pinch" {
        PlatformInput::Pinch(gpui::PinchEvent {
          position,
          delta: 1.,
          ..Default::default()
        })
      } else {
        PlatformInput::Scroll(gpui::ScrollEvent {
          position,
          delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(160.))),
          ..Default::default()
        })
      };
      window.defer(cx, move |w, cx| {
        if !w.is_visible() && !w.is_window_active() {
          w.dispatch_event(input, cx);
        }
      });
      return Ok(());
    }
    if let Some(id) = control.strip_prefix("hover-")
      && (matches!(
        id,
        "scene-track-first"
          | "shot-scrub"
          | "scene-track-second"
          | "scene-track-last"
          | "v1-shot"
          | "change-strip"
          | "change-next"
      ) || id.starts_with("shots-jump-"))
    {
      let position = if id == "v1-shot" {
        let row = self.active_shot().ok_or("Show an active shot first.")?;
        self.control.shot_cells.borrow().get(&row).copied()
      } else {
        self.control.monitor_buttons.borrow().get(id).copied()
      }
      .ok_or("Show a placement first.")?;
      window.defer(cx, move |window, cx| {
        if !window.is_visible() && !window.is_window_active() {
          window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
              position,
              ..Default::default()
            }),
            cx,
          );
        }
      });
      return Ok(());
    }
    let option_click = matches!(
      control,
      "option-scene-eye"
        | "option-observer-picture"
        | "option-primary-picture"
        | "option-reference-picture"
        | "option-sequence-tab-second"
        | "option-sequence-choice"
        | "option-render-all"
        | "option-scene-track-eye"
        | "option-scene-primary-eye"
        | "option-scene-placement-eye"
        | "option-scene-selected-eye"
        | "option-pool-current-layer"
        | "option-scene-track-second"
    ) || control.starts_with("option-shots-jump-")
      || control == "option-shots-check-visible";
    let control = if option_pick || option_click {
      control.trim_start_matches("option-")
    } else {
      control
    };
    let (control, shift_click) = match control.strip_prefix("shift-") {
      Some(id)
        if id.starts_with("shots-jump-")
          || id.starts_with("shots-cue-")
          || matches!(id, "shots-local-next" | "shots-changes-next") =>
      {
        (id, true)
      }
      Some(
        id @ ("studio-a"
        | "studio-b"
        | "studio-readout"
        | "v1-marker-first"
        | "hidden-ranges"
        | "alpha-next"
        | "change-next"
        | "mesh-top-eye"
        | "scene-primary-eye"
        | "scene-track-eye"
        | "scene-eye"
        | "scene-placement-eye"
        | "scene-selected-eye"),
      ) => (id, true),
      _ => (control, false),
    };
    let (key, position) = match control {
      _ if moving_jog || gain_release || slider_drag && down == Some(false) => {
        (None, Some(window.mouse_position()))
      }
      "mesh-shortcut" => (Some("shift-y"), None),
      "check-picked-shortcut" => (Some("alt-c"), None),
      "mesh-picked-shortcut" => (Some("alt-y"), None),
      "mesh-find" => (Some("cmd-f"), None),
      "mesh-key-prev" => (Some("["), None),
      "mesh-key-next" => (Some("]"), None),
      "mesh-key-up" => (Some("up"), None),
      "mesh-key-down" => (Some("down"), None),
      "mesh-key-enter" => (Some("enter"), None),
      "mesh-next-key" => (Some("right"), None),
      "mesh-escape" => (Some("escape"), None),
      "mesh-find-part-key" => (Some("v"), None),
      "mesh-frame-part-key" => (Some("shift-f"), None),
      "mesh-follow-key" | "key-t" => (Some("t"), None),
      "mesh-order-key" => (Some("k"), None),
      "mesh-highlight-key" => (Some("h"), None),
      "mesh-before-order-key" => (Some("shift-k"), None),
      "key-transition" => (Some("cmd-t"), None),
      "key-b" => (Some("b"), None),
      "key-g" => (Some("g"), None),
      "key-s" => (Some("s"), None),
      "key-snapping" => (Some("alt-n"), None),
      "key-compare-timeline" => (Some("shift-v"), None),
      "key-edit-active" => (Some("e"), None),
      "key-version-layout" => (Some("d"), None),
      "key-dual-viewer" => (Some("d"), None),
      "key-switch-viewer" => (Some("q"), None),
      "key-compare-cut" => (Some("shift-q"), None),
      "key-space" => (Some("space"), None),
      "key-left" => (Some("left"), None),
      "key-right" => (Some("right"), None),
      "key-reverse" => (Some("j"), None),
      "key-stop" => (Some("k"), None),
      "key-forward" => (Some("l"), None),
      "key-delete" => (Some("delete"), None),
      "key-add-note" => (Some("n"), None),
      "key-move-left" => (Some("alt-left"), None),
      "key-match-viewer" => (Some("shift-d"), None),
      "key-reverse-match" => (Some("alt-d"), None),
      "key-mark-match" => (Some("shift-x"), None),
      "key-version-wipe" => (Some("shift-d"), None),
      "key-find-source" => (Some("alt-shift-f"), None),
      "key-to-timeline" => (Some("shift-f"), None),
      "key-up" => (Some("up"), None),
      "key-down" => (Some("down"), None),
      "key-compare-sequence" => (Some("alt-enter"), None),
      "key-next-sequence" => (Some("ctrl-tab"), None),
      "key-previous-sequence" => (Some("ctrl-shift-tab"), None),
      "key-home" => (Some("home"), None),
      "key-end" => (Some("end"), None),
      "key-toggle-fit" => (Some("shift-z"), None),
      "key-zoom-selection" => (Some("z"), None),
      "key-mark-in" => (Some("i"), None),
      "key-mark-out" => (Some("o"), None),
      "key-mark-shot" => (Some("x"), None),
      "key-clear-in" => (Some("alt-i"), None),
      "key-clear-out" => (Some("alt-o"), None),
      "key-clear-marks" => (Some("alt-x"), None),
      "key-go-in" => (Some("shift-i"), None),
      "key-go-out" => (Some("shift-o"), None),
      "key-loop" => (Some("cmd-l"), None),
      "key-marker-back" => (Some("shift-up"), None),
      "key-previous-key" => (Some("alt-up"), None),
      "key-next-key" => (Some("alt-down"), None),
      "key-prev-placement" => (Some("alt-shift-up"), None),
      "key-next-placement" => (Some("alt-shift-down"), None),
      "key-marker-next" => (Some("shift-down"), None),
      "key-viewer-markers" => (Some("alt-m"), None),
      "key-viewer-tools" => (Some("shift-g"), None),
      "key-viewer-guides" => (Some("alt-g"), None),
      "key-viewer-fit" => (Some("cmd-0"), None),
      "key-enter" => (Some("enter"), None),
      "key-around" => (Some("/"), None),
      "key-alt-around" => (Some("alt-/"), None),
      "key-backspace"
        if entering || editing_audio || editing_video || editing_scene || editing_transition =>
      {
        (Some("backspace"), None)
      }
      "key-escape" => (Some("escape"), None),
      "mesh-margin" if self.mesh.is_some() => (
        None,
        Some(
          self
            .viewer
            .motion_margin()
            .ok_or("Wait for a letterboxed motion picture.")?,
        ),
      ),
      "program-nw" | "program-ne" | "program-sw" | "program-se"
        if self.picking_layer() || option_pick =>
      {
        let area = self
          .viewer
          .visible_picture()
          .ok_or("Wait for a visible Program picture.")?;
        let x = if control.ends_with('w') { 0.25 } else { 0.75 };
        let y = if control.contains("-n") { 0.25 } else { 0.75 };
        (
          None,
          Some(area.origin + gpui::point(area.size.width * x, area.size.height * y)),
        )
      }
      id => {
        let point = *self
          .control
          .monitor_buttons
          .borrow()
          .get(id)
          .ok_or("This monitor button is outside the view.")?;
        (None, Some(point))
      }
    };
    window.defer(cx, move |window, cx| {
      if window.is_visible() || window.is_window_active() {
        return;
      }
      let dispatch = |pressed, window: &mut Window, cx: &mut App| {
        if let Some(key) = key {
          let keystroke = Keystroke::parse(key).unwrap();
          let event = if pressed {
            PlatformInput::KeyDown(KeyDownEvent {
              keystroke,
              is_held: false,
              prefer_character_input: false,
            })
          } else {
            PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke })
          };
          window.dispatch_event(event, cx);
        } else if let Some(position) = position {
          dispatch_button(
            window,
            cx,
            position,
            pressed,
            gpui::Modifiers {
              alt: option_pick || option_click,
              shift: shift_click,
              ..Default::default()
            },
            MouseButton::Left,
          );
        }
      };
      if double && let Some(position) = position {
        if shot_card {
          // Deliver both clicks at the same physical point. The first
          // seek can change the card under the pointer during playback.
          dispatch(true, window, cx);
          dispatch(false, window, cx);
          draw_offscreen(window, cx);
        }
        window.dispatch_event(
          PlatformInput::MouseDown(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
          }),
          cx,
        );
        draw_offscreen(window, cx);
        window.dispatch_event(
          PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
          }),
          cx,
        );
      } else if let (Some(mut position), Some(delta)) = (position, drag_px) {
        if !moving_jog {
          mouse_button(window, cx, position, true);
          draw_offscreen(window, cx);
        }
        drag_pointer(window, cx, &mut position, delta, along_y);
        if cancel {
          cancel_drag(window, cx);
        }
        if !hold_drag {
          mouse_button(window, cx, position, false);
        }
      } else if let Some(down) = down {
        dispatch(down, window, cx);
      } else {
        dispatch(true, window, cx);
        draw_offscreen(window, cx);
        dispatch(false, window, cx);
      }
    });
    Ok(())
  }

  pub(in crate::review) fn measure_mark(&self, edge: marks::Mark) -> impl IntoElement + use<> {
    let center = self.control.mark_centers[edge as usize].clone();
    canvas(
      move |bounds, _, _| center.set(Some(bounds.center())),
      |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full()
  }

  pub(super) fn test_volume(
    &self,
    gesture: VolumeGesture,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_test_scene(window)?;
    if self.transport_rate() != 0.
      || gesture.video_fade.is_some()
        && (gesture.shot_id.is_none()
          || gesture.fade.is_some()
          || gesture.curve.is_some()
          || gesture.dy != 0
          || gesture.toggle_mute)
      || gesture.double && (gesture.hold || gesture.dx != 0 || gesture.dy != 0)
      || gesture.curve.is_some()
        && (gesture.dx != 0
          || gesture.fade.is_some()
          || gesture.shot_id.is_none()
          || gesture.toggle_mute)
      || gesture.fade.is_some()
        && (gesture.dy != 0 || gesture.toggle_mute || gesture.shot_id.is_none())
      || gesture.toggle_mute
        && (gesture.shot_id.is_none()
          || gesture.hold
          || gesture.double
          || gesture.dy != 0
          || gesture.alt)
    {
      return Err("Pause the editable sequence and use a single clip or volume gesture.".into());
    }
    let mut position = match (gesture.tape_ms, gesture.shot_id.as_deref()) {
      (None, Some(id)) if gesture.video_fade.is_some() && self.can_trim() => {
        let row = self.agent_row(None, Some(id))?;
        let edge = gesture.video_fade.unwrap();
        *self.control.video_fades[edge as usize]
          .borrow()
          .get(&self.visible[row])
          .ok_or("Show a V1 handle at the requested edge.")?
      }
      (Some(ms), None) if self.can_move_music() => self
        .volume_test_point(ms)
        .ok_or("Show the requested part of A2.")?,
      (None, Some(id))
        if self.can_edit_clip_gain() && (gesture.dx == 0 || gesture.fade.is_some()) =>
      {
        let row = self.agent_row(None, Some(id))?;
        let targets = if let Some(edge) = gesture.curve {
          &self.control.clip_curves[edge as usize]
        } else if let Some(edge) = gesture.fade {
          &self.control.clip_fades[edge as usize]
        } else if gesture.toggle_mute {
          &self.control.gain_badges
        } else {
          &self.control.gain_lines
        };
        *targets
          .borrow()
          .get(&self.visible[row])
          .ok_or("Expand A1 and show a clip with audio.")?
      }
      _ => return Err("Use a visible A1 shot_id or an A2 tape_ms on an editable sequence.".into()),
    };
    window.defer(cx, move |window, cx| {
      if window.is_visible() || window.is_window_active() {
        return;
      }
      let modifiers = gpui::Modifiers {
        alt: gesture.alt,
        ..Default::default()
      };
      window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
          position,
          button: MouseButton::Left,
          click_count: if gesture.double { 2 } else { 1 },
          modifiers,
          ..Default::default()
        }),
        cx,
      );
      draw_offscreen(window, cx);
      if gesture.dx != 0 || gesture.dy != 0 {
        position.x += px(f32::from(gesture.dx));
        position.y += px(f32::from(gesture.dy));
        window.dispatch_event(
          PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers,
          }),
          cx,
        );
        draw_offscreen(window, cx);
      }
      if !gesture.hold {
        window.dispatch_event(
          PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            modifiers,
            click_count: if gesture.double { 2 } else { 1 },
          }),
          cx,
        );
      }
    });
    Ok(())
  }

  fn require_hidden_test_scene(&self, window: &Window) -> Result<(), String> {
    if !self.offscreen || window.is_visible() || window.is_window_active() {
      return Err("Use a hidden offscreen viewer.".into());
    }
    Ok(())
  }
  fn require_drawn_test_scene(&self, window: &Window) -> Result<(), String> {
    self.require_hidden_test_scene(window)?;
    if self.control.rendered != self.control.revision {
      return Err("Wait for a rendered offscreen viewer.".into());
    }
    Ok(())
  }

  fn require_test_scene(&self, window: &Window) -> Result<(), String> {
    self.require_drawn_test_scene(window)?;
    if self.agent_pending() {
      return Err("Wait for a settled offscreen viewer.".into());
    }
    Ok(())
  }

  pub(in crate::review) fn measure_file_button(
    &self,
    button: FileButton,
    index: usize,
  ) -> impl IntoElement + use<> {
    let centers = self.control.file_buttons.clone();
    canvas(
      |_, _, _| (),
      move |bounds, _, window, _| {
        // Virtual lists also lay out neighboring items behind the clip mask.
        let point = bounds.center();
        if window.content_mask().bounds.contains(&point) {
          centers.borrow_mut().insert((button, index), point);
        }
      },
    )
    .absolute()
    .inset_0()
    .size_full()
  }

  pub(in crate::review) fn test_file_click(
    &self,
    button: FileButton,
    index: usize,
    shift: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_test_scene(window)?;
    let position = *self
      .control
      .file_buttons
      .borrow()
      .get(&(button, index))
      .ok_or("This source button is outside the view.")?;
    window.defer(cx, move |window, cx| {
      if !window.is_visible() && !window.is_window_active() {
        modified_button(window, cx, position, true, shift);
        draw_offscreen(window, cx);
        modified_button(window, cx, position, false, shift);
      }
    });
    Ok(())
  }

  pub(super) fn test_motion_key(
    &self,
    gesture: MotionGesture,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_test_scene(window)?;
    self.require_sequence_seek()?;
    if self.transport_rate() != 0. || self.studio.hide_curves {
      return Err("Pause the sequence with Camera and Speed visible.".into());
    }
    if gesture.hover_only && gesture.drag_px.is_some() {
      return Err("Choose hover or drag.".into());
    }
    let row = match (gesture.inspector_section, gesture.shot_id.as_deref()) {
      (tape::MotionLane::SceneCamera, None) => None,
      (tape::MotionLane::SceneCamera, Some(_)) => {
        return Err("A scene camera spans the sequence. Omit shot_id.".into());
      }
      (_, Some(id)) => Some(self.agent_row(None, Some(id))?),
      (_, None) => return Err("Choose a shot_id for Camera or Speed.".into()),
    };
    let mut position = *self
      .control
      .motion_keys
      .borrow()
      .get(&(row, gesture.inspector_section, gesture.key_index))
      .ok_or("The key is outside the visible track or grouped with another key.")?;
    // Round to physical pointer coordinates to exercise subpixel seeks.
    position.x = position.x.round();
    position.y = position.y.round();
    window.defer(cx, move |window, cx| {
      if window.is_visible() || window.is_window_active() {
        return;
      }
      window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
          position,
          ..Default::default()
        }),
        cx,
      );
      if gesture.hover_only {
        return;
      }
      draw_offscreen(window, cx);
      mouse_button(window, cx, position, true);
      draw_offscreen(window, cx);
      if let Some(delta) = gesture.drag_px {
        drag_pointer(window, cx, &mut position, delta, false);
      }
      mouse_button(window, cx, position, false);
    });
    Ok(())
  }

  pub(super) fn test_grid_slider(
    &self,
    start: f32,
    end: Option<f32>,
    reset: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_test_scene(window)?;
    if !(0.0..=1.0).contains(&start) || end.is_some_and(|x| reset || !(0.0..=1.0).contains(&x)) {
      return Err(
        "Use slider fractions between zero and one. Reset does not take an end position.".into(),
      );
    }
    let bounds = self
      .control
      .grid_slider
      .get()
      .ok_or("Show the thumbnail grid first.")?;
    // Keep end points just inside the rail's hit target.
    let point = move |x: f32| Point {
      x: bounds.left() + px(1.) + (bounds.size.width - px(2.)) * x,
      y: bounds.center().y,
    };
    window.defer(cx, move |window, cx| {
      if window.is_visible() || window.is_window_active() {
        return;
      }
      let mut position = point(start);
      window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
          position,
          button: MouseButton::Left,
          click_count: if reset { 2 } else { 1 },
          ..Default::default()
        }),
        cx,
      );
      draw_offscreen(window, cx);
      if let Some(end) = end {
        position = point(end);
        window.dispatch_event(
          PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
          }),
          cx,
        );
        draw_offscreen(window, cx);
      }
      mouse_button(window, cx, position, false);
    });
    Ok(())
  }

  pub(in crate::review) fn measure_shot_cell(&self, row: usize) -> impl IntoElement + use<> {
    Self::measure_cell(self.control.shot_cells.clone(), row)
  }

  pub(in crate::review) fn measure_curve(
    &self,
    key: usize,
    edge: FadeEdge,
  ) -> impl IntoElement + use<> {
    Self::measure_cell(self.control.clip_curves[edge as usize].clone(), key)
  }

  pub(in crate::review) fn measure_video_fade(
    &self,
    key: usize,
    edge: FadeEdge,
  ) -> impl IntoElement + use<> {
    Self::measure_cell(self.control.video_fades[edge as usize].clone(), key)
  }

  pub(in crate::review) fn measure_fade(
    &self,
    key: usize,
    edge: FadeEdge,
  ) -> impl IntoElement + use<> {
    Self::measure_cell(self.control.clip_fades[edge as usize].clone(), key)
  }

  pub(in crate::review) fn measure_gain_line(&self, key: usize) -> impl IntoElement + use<> {
    Self::measure_cell(self.control.gain_lines.clone(), key)
  }

  pub(in crate::review) fn measure_gain_badge(&self, key: usize) -> impl IntoElement + use<> {
    Self::measure_cell(self.control.gain_badges.clone(), key)
  }

  fn measure_cell(shots: ShotCells, row: usize) -> impl IntoElement + use<> {
    canvas(
      |_, _, _| (),
      move |bounds, _, window, _| {
        let mask = window.content_mask().bounds;
        let position = gpui::point(
          (bounds.left().max(mask.left()) + bounds.right().min(mask.right())) * 0.5,
          bounds.center().y,
        );
        if mask.contains(&position) && bounds.contains(&position) {
          shots.borrow_mut().insert(row, position);
        }
      },
    )
    .absolute()
    .inset_0()
    .size_full()
  }

  pub(in crate::review) fn test_source_menu(
    &self,
    row: usize,
    dismiss: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_test_scene(window)?;
    if dismiss && self.source_menu_state().is_null() {
      return Err("Open the shot menu before testing dismissal.".into());
    }
    let button = if dismiss {
      MouseButton::Left
    } else {
      MouseButton::Right
    };
    let position = *self
      .control
      .shot_cells
      .borrow()
      .get(&row)
      .ok_or("Show the shot on V1 first.")?;
    window.defer(cx, move |window, cx| {
      if window.is_visible() || window.is_window_active() {
        return;
      }
      dispatch_button(window, cx, position, true, Default::default(), button);
      draw_offscreen(window, cx);
      dispatch_button(window, cx, position, false, Default::default(), button);
    });
    Ok(())
  }

  pub(in crate::review) fn pool_thumbnail_bounds(&self) -> Value {
    let mut frames = json!({});
    for (row, bounds) in self.control.pool_thumbnails.borrow().iter() {
      frames[(row + 1).to_string()] = json!([
        f32::from(bounds.left()).round() as i32,
        f32::from(bounds.top()).round() as i32,
        f32::from(bounds.size.width).round() as u32,
        f32::from(bounds.size.height).round() as u32,
      ]);
    }
    frames
  }

  pub(in crate::review) fn measure_pool_thumbnail(&self, row: usize) -> impl IntoElement + use<> {
    let thumbnails = self.control.pool_thumbnails.clone();
    canvas(
      |_, _, _| (),
      move |bounds, _, window, _| {
        if window.content_mask().bounds.contains(&bounds.center()) {
          thumbnails.borrow_mut().insert(row, bounds);
        }
      },
    )
    .absolute()
    .inset_0()
    .size_full()
  }

  pub(in crate::review) fn test_pool_pointer(
    &self,
    row: usize,
    anchor: Option<f32>,
    click: Option<gpui::Modifiers>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_test_scene(window)?;
    let bounds = *self
      .control
      .pool_thumbnails
      .borrow()
      .get(&row)
      .ok_or("Show this thumbnail in the Media Pool first.")?;
    let position = match anchor {
      Some(x) if (0.0..1.0).contains(&x) => {
        gpui::point(bounds.left() + bounds.size.width * x, bounds.center().y)
      }
      None if click.is_none() => gpui::point(bounds.left() - px(2.), bounds.center().y),
      _ => return Err("Choose a fraction inside the thumbnail.".into()),
    };
    window.defer(cx, move |window, cx| {
      if window.is_visible() || window.is_window_active() {
        return;
      }
      window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
          position,
          ..Default::default()
        }),
        cx,
      );
      draw_offscreen(window, cx);
      if let Some(modifiers) = click {
        dispatch_button(window, cx, position, true, modifiers, MouseButton::Left);
        draw_offscreen(window, cx);
        dispatch_button(window, cx, position, false, modifiers, MouseButton::Left);
      }
    });
    Ok(())
  }

  pub(in crate::review) fn test_tape_pointer(
    &self,
    anchor: Option<f32>,
    click: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_test_scene(window)?;
    let bounds = self
      .control
      .tape_strip
      .get()
      .ok_or("Show a tape in Files or Clips first.")?;
    let position = match anchor {
      Some(x) if (0.0..1.0).contains(&x) => gpui::point(
        bounds.left() + bounds.size.width * x,
        bounds.top() + px(10.),
      ),
      None if !click => gpui::point(bounds.center().x, bounds.top() - px(5.)),
      _ => return Err("Choose a fraction inside the filmstrip.".into()),
    };
    window.defer(cx, move |window, cx| {
      if window.is_visible() || window.is_window_active() {
        return;
      }
      window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
          position,
          ..Default::default()
        }),
        cx,
      );
      draw_offscreen(window, cx);
      if click {
        mouse_button(window, cx, position, true);
        draw_offscreen(window, cx);
        mouse_button(window, cx, position, false);
      }
    });
    Ok(())
  }

  pub(in crate::review) fn test_file_ruler(
    &self,
    gesture: RulerGesture,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    use gpui::{Modifiers, PinchEvent, ScrollDelta, ScrollEvent, point};
    self.require_test_scene(window)?;
    let RulerGesture {
      anchor,
      pixels,
      alt,
      pinch,
      file_tape,
    } = gesture;
    if !(0.0..=1.).contains(&anchor) {
      return Err("Use a ruler fraction between zero and one.".into());
    }
    let bounds = if file_tape && self.files.file_tape_enabled() {
      self.control.tape_strip.get()
    } else if file_tape {
      None
    } else {
      self.control.file_ruler.get()
    }
    .ok_or("Wait for the requested ruler.")?;
    let position = point(
      bounds.left() + bounds.size.width * anchor,
      bounds.center().y,
    );
    let event = match (pixels, pinch) {
      (Some(px_delta), None) => PlatformInput::Scroll(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(f32::from(px_delta)), px(0.))),
        modifiers: Modifiers {
          alt,
          ..Default::default()
        },
        ..Default::default()
      }),
      (None, Some(delta)) if !alt && delta.is_finite() => PlatformInput::Pinch(PinchEvent {
        position,
        delta,
        ..Default::default()
      }),
      _ => return Err("Use a scroll distance or a pinch delta.".into()),
    };
    window.defer(cx, move |window, cx| {
      if !window.is_visible() && !window.is_window_active() {
        window.dispatch_event(event, cx);
      }
    });
    Ok(())
  }

  fn test_ruler_scrub(
    &self,
    alt: bool,
    down: Option<bool>,
    delta: Option<i16>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if self.preview.is_none() || self.comparison.active() || self.transport_rate() != 0. {
      return Err("Pause a sequence in single view first.".into());
    }
    let mut p = *self
      .control
      .monitor_buttons
      .borrow()
      .get("timeline-ruler")
      .ok_or("Wait for the timeline ruler.")?;
    if down == Some(false) {
      if delta.is_some() || alt {
        return Err("Release the ruler without moving it.".into());
      }
      p.x = self
        .tape
        .ruler_drag_x()
        .ok_or("Start a ruler drag first.")?;
    } else if down.is_some() && delta.is_none() {
      return Err("Use a distance to drag the ruler.".into());
    }
    window.defer(cx, move |w, cx| {
      if w.is_visible() || w.is_window_active() {
        return;
      }
      if down != Some(false) {
        mouse_button(w, cx, p, true);
        draw_offscreen(w, cx);
        if let Some(dx) = delta {
          p.x += px(f32::from(dx));
          w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
              position: p,
              pressed_button: Some(MouseButton::Left),
              modifiers: gpui::Modifiers {
                alt,
                ..Default::default()
              },
            }),
            cx,
          );
          draw_offscreen(w, cx);
        }
      }
      if down != Some(true) {
        mouse_button(w, cx, p, false);
      }
    });
    Ok(())
  }

  pub(super) fn test_mark_drag(
    &self,
    edge: marks::Mark,
    delta_px: i16,
    cancel: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_test_scene(window)?;
    let mut position = self.control.mark_centers[edge as usize]
      .get()
      .ok_or("The handle is outside this view.")?;
    window.defer(cx, move |window, cx| {
      if window.is_visible() || window.is_window_active() {
        return;
      }
      mouse_button(window, cx, position, true);
      draw_offscreen(window, cx);
      drag_pointer(window, cx, &mut position, delta_px, false);
      if cancel {
        cancel_drag(window, cx);
      }
      mouse_button(window, cx, position, false);
    });
    Ok(())
  }
}
