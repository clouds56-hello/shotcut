//! Native diagnostics and navigation. The headless service continues to own
//! all edits. Only requests addressed to the viewer enter the window queue.
use crate::model::{Alignment, Audition, LayerMode, Mode, Scope};
use anyhow::Result;
use review_agent::{Request, Response, Session, operations, transport::Server};
use review_core::{Id, Time};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, RwLock};
use std::{
  path::{Path, PathBuf},
  sync::mpsc::{self, Receiver, SyncSender},
  time::{Duration, Instant},
};
use strum::VariantNames;
use uuid::Uuid;
pub type Sessions = Arc<RwLock<Session>>;

pub use review_core::GradeTarget;

#[cfg(feature = "visual-tests")]
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerPhase {
  Hover,
  Down,
  Move,
  Up,
}

#[cfg(feature = "visual-tests")]
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum PointerOrigin {
  Point([f32; 2]),
  Control(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenWorking {
  pub token: Uuid,
  pub target: Uuid,
  pub folder: Id,
  pub project: Id,
  pub working: Id,
}

// Multiple view operations use different mode enums. Preserve the field
// name even with an internally tagged command and a nested value error.
fn read_mode<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
  input: D,
) -> std::result::Result<T, D::Error> {
  T::deserialize(input).map_err(|e| serde::de::Error::custom(format_args!("mode · {e}")))
}

#[derive(Debug, Clone, Deserialize, strum::VariantNames)]
#[strum(serialize_all = "snake_case")]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
  View {},
  OpenWorking(OpenWorking),
  HandoffUpdate {
    process_id: u32,
    build: String,
    replacement: String,
    token: Uuid,
  },
  StartImport {
    job: Option<Uuid>,
    token: Uuid,
    folder_generation: Option<Uuid>,
    #[serde(default)]
    full: bool,
    items: Vec<review_agent::ImportItem>,
  },
  ImportStatus {
    job: Uuid,
  },
  CancelImport {
    job: Uuid,
  },
  StartProxies {
    token: Uuid,
    ids: Vec<Id>,
  },
  CancelProxies {
    job: Uuid,
  },
  UseProxies {
    enabled: bool,
  },
  DiscardInterruptedProxies {
    generation: Uuid,
    jobs: Vec<Uuid>,
  },
  RemoveProxies {
    generation: Uuid,
    ids: Vec<Id>,
  },
  ClipView {
    #[serde(deserialize_with = "read_mode")]
    mode: crate::model::ClipView,
  },
  CompareFraming {},
  CompareShotCameras {},
  CompareShotOriginal {},
  ComparePanorama {},
  VisitFramingPeak {
    sequence: Id,
    placement: Id,
  },
  StepFramingRange {
    forward: bool,
  },
  Cinema {
    open: bool,
  },
  MonitorZoom {
    scale: crate::magnify::Scale,
    center: Option<[f32; 2]>,
  },
  PreviewQuality {
    quality: crate::preview::Quality,
  },
  StartTrace {
    capacity: Option<usize>,
  },
  FinishTrace {},
  Seek {
    at: Time,
    // Only a live pointer gesture can continue a scrub. A socket
    // request always seeks explicitly, superseding any gesture.
    #[serde(skip)]
    scrubbing: bool,
  },
  Play {},
  Pause {},
  Step {
    forward: bool,
  },
  InspectTransition {
    placement: Id,
  },
  SelectShot {
    placement: Id,
  },
  SourceBack {},
  SelectSource {
    id: Option<Id>,
    #[serde(default)]
    layer: Option<Id>,
    #[serde(default)]
    at: Option<Time>,
  },
  InspectPerformance {
    owner: Id,
    layer: Id,
    source: Id,
    #[serde(default)]
    inside: Option<Id>,
    at: Time,
  },
  UsePerformance {
    enabled: bool,
  },
  InspectInput {
    id: Id,
    at: Time,
  },
  VisitReference {
    sequence: Id,
    at: Time,
  },
  Visit {
    sequence: Id,
    scene_lanes: Option<Id>,
    scene_branch: Option<Id>,
    at: Time,
    #[serde(default)]
    placement: Option<Id>,
    #[serde(default)]
    layer: Option<Id>,
    grade: Option<GradeTarget>,
  },
  SelectSequence {
    id: Id,
  },
  ColorWarnings {
    enabled: bool,
  },
  ColorScopes {
    enabled: bool,
  },
  ColorPanel {
    open: bool,
    focus: Option<GradeTarget>,
  },
  SceneLanes {
    scene: Option<Id>,
    branch: Option<Id>,
  },
  LensCurves {
    open: bool,
  },
  VisitFocus {
    at: Time,
  },
  StepFocus {
    forward: bool,
  },
  FitShot {},
  Timeline {
    zoom: f32,
    start: f32,
  },
  Scope {
    scope: Scope,
  },
  Mode {
    #[serde(deserialize_with = "read_mode")]
    mode: Mode,
  },
  SpreadLayers {
    amount: f32,
  },
  LookAround {
    camera: Option<review_core::Camera>,
  },
  Orbit {
    yaw: f64,
    pitch: f64,
    zoom: f64,
  },
  CompareGrade {
    owner: Id,
    pass: Id,
  },
  PreviewTable {
    id: Id,
    space: review_core::TableSpace,
  },
  PreviewGrade {
    owner: Id,
    pass: Id,
    enabled: bool,
  },
  PreviewLight {
    scene: Id,
    light: Id,
    enabled: bool,
  },
  PreviewLayer {
    #[serde(alias = "scene")]
    owner: Id,
    layer: Id,
    #[serde(deserialize_with = "read_mode")]
    mode: LayerMode,
    #[serde(default)]
    scope: crate::model::LayerScope,
  },
  Guides {
    visible: bool,
  },
  MotionTrails {
    enabled: bool,
  },
  MotionPoint {
    scene: Id,
    layer: Id,
    uv: [f64; 2],
  },
  ClearMotionPoint {},
  FollowPoint {
    enabled: bool,
    scale: Option<crate::magnify::Scale>,
  },
  FrameLayer {
    enabled: bool,
  },
  LayerTree {
    scene: Id,
    enabled: bool,
  },
  LayerBranch {
    scene: Id,
    layer: Id,
    open: bool,
  },
  BindingDetails {
    scene: Id,
    binding: Id,
    open: bool,
  },
  LayerDetails {
    scene: Id,
    placement: Option<Id>,
    layer: Option<Id>,
  },
  ResetPreview {},
  Compare {
    revision: Option<Uuid>,
  },
  CompareBase {},
  CompareThread {
    id: Uuid,
  },
  CompareDelivery {
    id: Uuid,
  },
  ClearMovieMatch {},
  #[cfg(feature = "visual-tests")]
  ChooseMovieTest {
    file: String,
  },
  ExportsPanel {
    open: bool,
  },
  ReviewUpdate {
    target: review_store::RebaseTarget,
  },
  ReloadUpdate {},
  ResolveUpdate {
    at: review_core::Address,
    take: Option<review_core::Side>,
  },
  ShowCombined {
    enabled: bool,
  },
  FilterShotChanges {
    sequence: Id,
    placement: Option<Id>,
  },
  ChangeScope {
    scope: crate::versions::ChangeScope,
  },
  VisitChangedShot {
    sequence: Id,
    placement: Id,
    #[serde(default)]
    side: Option<crate::library::ShotSide>,
  },
  InspectChange {
    at: Option<review_core::Address>,
  },
  RefreshAlternatives {},
  CompareWorking {
    token: Uuid,
  },
  CompareBy {
    #[serde(deserialize_with = "read_mode")]
    mode: Alignment,
  },
  Audition {
    side: Audition,
  },
  MixerPanel {
    open: bool,
    #[serde(default)]
    placement: Option<Id>,
  },
  SoloSound {
    placement: Option<Id>,
  },
  CommentsPanel {
    open: bool,
  },
  ShowThread {
    id: Uuid,
  },
  VisitPoint {
    point: Box<review_core::ReviewPoint>,
  },
  HistoryPanel {
    open: bool,
  },
  LibraryPanel {
    open: bool,
  },
  ShotOrder {
    open: bool,
    #[serde(default)]
    side: Option<crate::library::ShotSide>,
  },
  FilterShotOrder {
    feature: Option<review_core::ShotFeature>,
  },
  FrameInputs {
    open: bool,
  },
  InspectFrameLayer {
    token: Uuid,
    at: Time,
    row: usize,
    path: String,
  },
  InspectFrameInput {
    row: usize,
    id: Id,
    #[serde(default)]
    at: Option<Time>,
  },
  MediaPanel {
    open: bool,
  },
  FolderPanel {
    open: bool,
  },
  BrowseFolder {
    folder: Option<Id>,
  },
  #[cfg(feature = "visual-tests")]
  ChooseFolderTest {
    folder: Option<Id>,
    paths: Vec<String>,
  },
  PreviewMatch {
    id: Id,
    path: String,
  },
  InspectorPanel {
    open: bool,
  },
  Mute {
    muted: bool,
  },
  Loop {
    enabled: bool,
  },
  LoopShot {
    enabled: bool,
  },
  Focus {},
  #[cfg(feature = "visual-tests")]
  WindowFrame {},
  #[cfg(feature = "visual-tests")]
  OpenTest {
    file: String,
  },
  #[cfg(feature = "visual-tests")]
  PointerTest {
    phase: Option<PointerPhase>,
    #[serde(default)]
    double: bool,
    #[serde(default)]
    alt: bool,
    from: PointerOrigin,
    to: Option<[f32; 2]>,
  },
  #[cfg(feature = "visual-tests")]
  ScrollTest {
    at: [f32; 2],
    delta: f32,
    #[serde(default)]
    horizontal: f32,
    #[serde(default)]
    alt: bool,
  },
  #[cfg(feature = "visual-tests")]
  PinchTest {
    at: [f32; 2],
    delta: f32,
  },
  #[cfg(feature = "visual-tests")]
  KeyTest {
    key: String,
  },
  #[cfg(feature = "visual-tests")]
  TextTest {
    text: String,
    #[serde(default)]
    marked: bool,
  },
  #[cfg(feature = "visual-tests")]
  DelayVideoTest {
    blocked: bool,
    #[serde(default)]
    paused: bool,
  },
  #[cfg(feature = "visual-tests")]
  DelayPositionTest {
    blocked: bool,
  },
  #[cfg(feature = "visual-tests")]
  DelayAudioTest {
    blocked: bool,
  },
  #[cfg(feature = "visual-tests")]
  QuitTest {},
}

impl Action {
  pub fn seek(at: Time) -> Self {
    Self::Seek {
      at,
      scrubbing: false,
    }
  }
}

/// The socket worker builds large diagnostics after the window hands
/// over its capture. The UI never expands thousands of timings into JSON.
pub enum Reply {
  Data(Value),
  Trace(Box<crate::preview::Report>),
}

impl Reply {
  fn value(self) -> Value {
    match self {
      Self::Data(data) => data,
      Self::Trace(report) => report.value(),
    }
  }
}

pub struct Pending {
  pub action: Action,
  pub deadline: Instant,
  pub reply: SyncSender<Result<Reply>>,
}

pub fn error(message: impl ToString) -> Response {
  Response {
    ok: false,
    data: None,
    error: Some(json!({"code":"viewer_error","message":message.to_string()})),
  }
}

fn result(result: Result<Value>) -> Response {
  match result {
    Err(e) => error(format!("{e:#}")),
    Ok(data) => Response {
      ok: true,
      data: Some(data),
      error: None,
    },
  }
}

pub fn listen(
  path: Option<&Path>,
  sessions: Sessions,
  installation: Option<PathBuf>,
) -> Result<(Option<Server>, Receiver<Pending>)> {
  let (tx, rx) = mpsc::channel();
  let Some(path) = path else {
    return Ok((None, rx));
  };
  let server = Server::bind(path, move |bytes| {
    let command = match operations::Command::read(bytes) {
      Ok(c) => c,
      Err(e) => return Response::from(Err(e)),
    };
    if !command.accepts::<Action>() {
      // Select one immutable binding per request. Opening another document
      // cannot retarget an operation already accepted by this socket.
      let Ok(session) = sessions.read().map(|s| s.clone()) else {
        return error("session unavailable");
      };
      if let Some(hint) = operations::direct_only(command.name()) {
        return error(format!("{} · {hint}", command.name()));
      }
      return Response::from(
        command
          .decode::<Request>()
          .and_then(|request| match request {
            Request::Operations { prefix } => Ok(operations::list(&prefix, Some(Action::VARIANTS))),
            request => session.execute(request),
          }),
      );
    }
    let action = match command.decode::<Action>() {
      Ok(action) => action,
      Err(e) => return Response::from(Err(e)),
    };
    // Keep codesign and plist subprocesses off the window thread. Reserve
    // time for the reply inside the agent connection's 15-second budget.
    let started = Instant::now();
    let wait = if let Action::HandoffUpdate {
      process_id,
      build,
      replacement,
      ..
    } = &action
    {
      let Some(bundle) = installation.as_deref() else {
        return error("Only the installed viewer can hand off");
      };
      if *process_id != std::process::id() || build != crate::BUILD {
        return error("The running session changed");
      }
      if let Err(e) = crate::review::handoff::verify_bundle(bundle, replacement) {
        return error(e);
      }
      Duration::from_secs(12)
    } else {
      Duration::from_secs(6)
    };
    let (reply, answer) = mpsc::sync_channel(1);
    let deadline = started + wait;
    if Instant::now() >= deadline {
      return error("request expired");
    }
    if tx
      .send(Pending {
        action,
        reply,
        deadline,
      })
      .is_err()
    {
      return error("window closed");
    }
    match answer
      .recv_timeout((deadline + Duration::from_secs(1)).saturating_duration_since(Instant::now()))
    {
      Ok(reply) => result(reply.map(Reply::value)),
      Err(_) => Response {
        ok: false,
        data: None,
        error: Some(json!({"code":"viewer_timeout","message":"Window did not answer in time"})),
      },
    }
  })?;
  Ok((Some(server), rx))
}

#[cfg(feature = "visual-tests")]
pub fn capture(window: &gpui::Window, path: &Path) -> Result<Value> {
  use anyhow::{Context, ensure};
  ensure!(
    !window.is_visible() && !window.is_window_active(),
    "test window is visible or active"
  );
  let image = window.render_to_image()?;
  let width = f32::from(window.viewport_size().width).round() as u32;
  let image = image::DynamicImage::ImageRgba8(image);
  let frame = if image.width() > width {
    image.resize(width, u32::MAX, image::imageops::FilterType::Triangle)
  } else {
    image
  };
  let name = format!("scene-{}.png", Uuid::new_v4());
  let dir = path.parent().context("missing test directory")?;
  let mut file = std::fs::File::create_new(dir.join(&name))?;
  frame.write_to(&mut file, image::ImageFormat::Png)?;
  Ok(
    json!({"file":name,"width":frame.width(),"height":frame.height(),"active":window.is_window_active(),"visible":window.is_visible()}),
  )
}

#[cfg(feature = "visual-tests")]
pub fn test_input(
  action: &Action,
  w: &mut gpui::Window,
  c: &mut gpui::App,
  control: impl FnOnce(&gpui::App, &str) -> Option<[f32; 2]>,
) -> Result<Value> {
  use anyhow::{bail, ensure};
  use gpui::{
    KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PlatformInput, point, px,
  };
  ensure!(
    !w.is_visible() && !w.is_window_active(),
    "hidden window required"
  );
  w.refresh();
  w.draw(c).clear(c);
  match action {
    Action::PointerTest {
      from,
      to,
      double,
      alt,
      phase,
    } => {
      ensure!(
        phase.is_none() || (to.is_none() && !*double),
        "a pointer phase takes one position"
      );
      let modifiers = gpui::Modifiers {
        alt: *alt,
        ..Default::default()
      };
      let click_count = if *double { 2 } else { 1 };
      // The last status reply can describe the frame before a seek. Use
      // the freshly painted hit boxes for both location and event delivery.
      let from = match from {
        PointerOrigin::Point(p) => *p,
        PointerOrigin::Control(key) => control(c, key)
          .ok_or_else(|| anyhow::anyhow!("control '{key}' is outside the painted view"))?,
      };
      let end = to.as_ref().unwrap_or(&from);
      let locate = |p: &[f32; 2]| point(px(p[0]), px(p[1]));
      let start = locate(&from);
      let finish = locate(end);
      let size = w.viewport_size();
      for p in [start, finish] {
        ensure!(
          p.x >= px(0.) && p.x < size.width && p.y >= px(0.) && p.y < size.height,
          "pointer outside hidden scene"
        );
      }
      let button = MouseButton::Left;
      if matches!(phase, None | Some(PointerPhase::Down | PointerPhase::Hover)) {
        w.dispatch_event(
          PlatformInput::MouseMove(MouseMoveEvent {
            position: start,
            pressed_button: None,
            modifiers,
          }),
          c,
        );
      }
      if matches!(phase, None | Some(PointerPhase::Down)) {
        w.dispatch_event(
          PlatformInput::MouseDown(MouseDownEvent {
            button,
            position: start,
            click_count,
            first_mouse: false,
            modifiers,
          }),
          c,
        );
      }
      if start != finish || matches!(phase, Some(PointerPhase::Move)) {
        w.dispatch_event(
          PlatformInput::MouseMove(MouseMoveEvent {
            position: finish,
            pressed_button: Some(button),
            modifiers,
          }),
          c,
        );
      }
      if matches!(phase, None | Some(PointerPhase::Up)) {
        w.dispatch_event(
          PlatformInput::MouseUp(MouseUpEvent {
            button,
            position: finish,
            click_count,
            modifiers,
          }),
          c,
        );
      }
    }
    Action::ScrollTest { at, delta, .. } | Action::PinchTest { at, delta } => {
      let position = point(px(at[0]), px(at[1]));
      let size = w.viewport_size();
      ensure!(
        position.x >= px(0.)
          && position.x < size.width
          && position.y >= px(0.)
          && position.y < size.height
          && delta.is_finite(),
        "invalid test scroll"
      );
      if let Action::ScrollTest {
        horizontal, alt, ..
      } = action
      {
        ensure!(horizontal.is_finite(), "invalid horizontal scroll");
        let modifiers = gpui::Modifiers {
          alt: *alt,
          ..Default::default()
        };
        w.dispatch_event(
          PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers,
          }),
          c,
        );
        w.dispatch_event(
          PlatformInput::Scroll(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(*horizontal), px(*delta))),
            modifiers,
            ..Default::default()
          }),
          c,
        );
      } else {
        // A real pinch can arrive after a key without a fresh mouse move.
        w.dispatch_event(
          PlatformInput::Pinch(gpui::PinchEvent {
            position,
            delta: *delta,
            ..Default::default()
          }),
          c,
        );
      }
    }
    Action::KeyTest { key } => {
      ensure!(
        matches!(
          key.as_str(),
          "escape"
            | "cmd-f"
            | "cmd-a"
            | "cmd-enter"
            | "ctrl-tab"
            | "ctrl-shift-tab"
            | "shift-f"
            | "shift-0"
            | "shift-l"
            | "shift-p"
            | "cmd-1"
            | "cmd-3"
            | "cmd-z"
            | "cmd-shift-z"
            | "tab"
            | "c"
            | "up"
            | "down"
            | "enter"
            | "backspace"
            | "delete"
            | "home"
            | "end"
            | "space"
            | "left"
            | "right"
            | "b"
            | "z"
            | "g"
            | "p"
            | "x"
            | "f"
            | "1"
            | "2"
            | "3"
            | "m"
            | "l"
            | "-"
            | "="
            | "0"
        ),
        "unknown test key"
      );
      let keystroke = Keystroke {
        key: key
          .rsplit_once('-')
          .filter(|(_, name)| !name.is_empty())
          .map_or(key.as_str(), |(_, name)| name)
          .to_owned(),
        modifiers: gpui::Modifiers {
          platform: cfg!(target_os = "macos") && key.starts_with("cmd-"),
          control: key.starts_with("ctrl-") || (cfg!(windows) && key.starts_with("cmd-")),
          shift: key.contains("shift-"),
          ..Default::default()
        },
        ..Default::default()
      };
      w.dispatch_event(
        PlatformInput::KeyDown(KeyDownEvent {
          keystroke: keystroke.clone(),
          is_held: false,
          prefer_character_input: false,
        }),
        c,
      );
      w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), c);
    }
    _ => bail!("expected a test gesture"),
  }
  w.refresh();
  w.draw(c).clear(c);
  ensure!(
    !w.is_visible() && !w.is_window_active(),
    "unexpected activation"
  );
  Ok(json!({"active":false,"visible":false}))
}

#[cfg(test)]
mod operation_names {
  use super::*;
  #[test]
  fn every_compiled_view_action_has_one_unambiguous_wire_name() {
    for (index, &name) in Action::VARIANTS.iter().enumerate() {
      assert!(
        !Request::VARIANTS.contains(&name),
        "{name} is also a headless operation"
      );
      assert!(!Action::VARIANTS[..index].contains(&name));
      if let Err(error) = serde_json::from_value::<Action>(json!({"op":name})) {
        assert!(
          !error.to_string().contains("unknown variant"),
          "{name}: {error}"
        );
      }
    }
    assert!(!Action::VARIANTS.contains(&"scrub"));
    let input = json!({"op":"seek","at":{"ticks":1,"scale":2}});
    assert!(matches!(
      serde_json::from_value::<Action>(input.clone()),
      Ok(Action::Seek {
        scrubbing: false,
        ..
      })
    ));
    let mut invalid = input;
    invalid["scrubbing"] = json!(true);
    assert!(serde_json::from_value::<Action>(invalid).is_err());
    for name in ["window_frame", "pointer_test", "quit_test"] {
      assert_eq!(
        Action::VARIANTS.contains(&name),
        cfg!(feature = "visual-tests")
      );
    }
  }
}
