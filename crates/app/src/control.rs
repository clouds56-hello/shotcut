//! Native diagnostics and navigation. The headless service continues to own
//! all edits. Only requests addressed to the viewer enter the window queue.
use crate::model::{LayerMode, Mode, Scope};
use anyhow::Result;
use review_agent::{Response, Session, transport::Server};
use review_core::{Id, Time};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
  path::Path,
  sync::mpsc::{self, Receiver, SyncSender},
  time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
  View {},
  Seek {
    at: Time,
  },
  Play {},
  Pause {},
  Step {
    forward: bool,
  },
  SelectShot {
    placement: Id,
  },
  SelectSource {
    id: Option<Id>,
  },
  SelectSequence {
    id: Id,
  },
  Timeline {
    zoom: f32,
    start: f32,
  },
  Scope {
    scope: Scope,
  },
  Mode {
    mode: Mode,
  },
  Orbit {
    yaw: f64,
    pitch: f64,
    zoom: f64,
  },
  PreviewLayer {
    scene: Id,
    layer: Id,
    mode: LayerMode,
  },
  ResetPreview {},
  Compare {
    revision: Option<Uuid>,
  },
  HistoryPanel {
    open: bool,
  },
  LibraryPanel {
    open: bool,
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
  Focus {},
  #[cfg(feature = "visual-tests")]
  WindowFrame {},
  #[cfg(feature = "visual-tests")]
  QuitTest {},
}

pub struct Pending {
  pub action: Action,
  pub deadline: Instant,
  pub reply: SyncSender<Response>,
}

pub fn error(message: impl ToString) -> Response {
  Response {
    ok: false,
    data: None,
    error: Some(json!({"code":"viewer_error","message":message.to_string()})),
  }
}

pub fn result(result: Result<Value>) -> Response {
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
  session: Session,
) -> Result<(Option<Server>, Receiver<Pending>)> {
  let (tx, rx) = mpsc::channel();
  let Some(path) = path else {
    return Ok((None, rx));
  };
  let server = Server::bind(path, move |bytes| {
    let Ok(action) = serde_json::from_slice::<Action>(bytes) else {
      return session.respond(bytes);
    };
    let (reply, answer) = mpsc::sync_channel(1);
    let deadline = Instant::now() + Duration::from_secs(6);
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
    answer
      .recv_timeout(Duration::from_secs(7))
      .unwrap_or_else(|_| error("window timeout"))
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
