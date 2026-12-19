use crate::review::{ResumeWorkspace, Review};
use gpui::{App, Bounds, Context, Pixels, Size, Window, WindowBounds, WindowOptions, px};
use serde::{Deserialize, Serialize};
use std::{
  cell::Cell,
  fs, io,
  io::Write,
  path::{Path, PathBuf},
  rc::Rc,
  sync::mpsc::{self, Receiver, RecvTimeoutError},
  thread,
  time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Placement {
  display_index: Option<usize>,
  frame: Bounds<Pixels>,
  titlebar_height: Pixels,
}

impl Placement {
  fn capture(window: &Window, cx: &App) -> Self {
    let displays = cx.displays();
    let display_index = window
      .display(cx)
      .and_then(|display| displays.iter().position(|d| d.id() == display.id()))
      .or_else(|| (displays.len() == 1).then_some(0));
    let frame = window.window_bounds().get_bounds();
    Self {
      display_index,
      frame,
      titlebar_height: (frame.size.height - window.viewport_size().height).max(px(0.)),
    }
  }

  fn restore(&self, options: &mut WindowOptions, cx: &App) {
    let display = self
      .display_index
      .and_then(|index| cx.displays().get(index).cloned())
      .or_else(|| cx.primary_display());
    if let Some(display) = display {
      let minimum = options.window_min_size.unwrap_or_default();
      let bounds = self.fit(display.visible_bounds(), minimum);
      options.display_id = Some(display.id());
      options.window_bounds = Some(WindowBounds::Windowed(bounds));
    }
  }

  fn fit(&self, visible: Bounds<Pixels>, minimum: Size<Pixels>) -> Bounds<Pixels> {
    // AppKit reports an outer frame, but GPUI opens a window with a content size.
    let mut content = self.frame;
    let titlebar = self
      .titlebar_height
      .max(px(0.))
      .min((visible.size.height - minimum.height).max(px(0.)));
    content.size.height -= titlebar;
    let mut available = visible;
    available.size.height -= titlebar;
    content.size = content.size.max(&minimum).min(&available.size);
    content.origin.x = content
      .origin
      .x
      .max(available.left())
      .min(available.right() - content.size.width);
    content.origin.y = content
      .origin
      .y
      .max(available.top())
      .min(available.bottom() - content.size.height);
    content
  }
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WaveformScale {
  #[default]
  Normal,
  Double,
  Quadruple,
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TimelineThumbnails {
  #[default]
  Filmstrip,
  HeadTail,
  None,
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct TrackLayout {
  pub(crate) thumbnails: TimelineThumbnails,
  pub(crate) hide_clip_markers: bool,
  pub(crate) hide_reuse: bool,
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub(crate) occupied_only: bool,
  // Zero follows the window's automatic track size.
  pub(crate) video_height: u8,
  pub(crate) audio_height: u8,
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PanelWidths {
  // Zero uses the default for the current workspace.
  pub(crate) media_pool: u16,
  pub(crate) inspector: u16,
  pub(crate) notes: u16,
  pub(crate) pool_before_inspector: bool,
  pub(crate) pool_before_notes: bool,
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlaybackResolution {
  #[default]
  Auto,
  Full,
  Half,
  Quarter,
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Layout {
  pub(crate) playback_resolution: PlaybackResolution,
  pub(crate) tracks: TrackLayout,
  pub(crate) library_widths: PanelWidths,
  pub(crate) sequence_widths: PanelWidths,
  pub(crate) fixed_playhead: bool,
  pub(crate) disable_snapping: bool,
  pub(crate) hide_preview_marks: bool,
  pub(crate) hide_preload_indicators: bool,
  pub(crate) source_tape: bool,
  pub(crate) filmstrips: bool,
  pub(crate) hide_waveforms: bool,
  pub(crate) waveform_scale: WaveformScale,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Position {
  segment_id: String,
  source_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Checkpoint {
  // Keep the original top-level position fields in existing session files.
  #[serde(flatten)]
  position: Option<Position>,
  window: Placement,
  #[serde(default)]
  layout: Layout,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  workspace: Option<ResumeWorkspace>,
}

impl Checkpoint {
  fn capture(view: &Review, window: Placement, cx: &App) -> Self {
    let workspace = view.workspace_snapshot(cx);
    let position = workspace
      .as_ref()
      .and_then(|_| view.parked_clip_position())
      .map(|(id, source_ms)| Position {
        segment_id: id.to_owned(),
        source_ms,
      });
    Self {
      workspace,
      position,
      window,
      layout: view.layout(),
    }
  }

  // A layout can change while the player is loading, scrubbing or offline.
  // Keep even an unsaved playhead update from the same debounce interval.
  fn continuing(mut self, previous: Option<Self>) -> Self {
    if let Some(previous) = previous {
      // AppKit may not report a screen while a window is fully covered.
      if self.window.display_index.is_none() && self.window.frame == previous.window.frame {
        self.window.display_index = previous.window.display_index;
      }
      if self.position.is_none() {
        self.position = previous.position;
      }
      if self.workspace.is_none() {
        self.workspace = previous.workspace;
      }
    }
    self
  }
}

/// Return the same state the session writer would use, without any disk IO.
pub(crate) fn snapshot(
  view: &Review,
  window: &Window,
  cx: &App,
) -> Result<serde_json::Value, String> {
  let state = Checkpoint::capture(view, Placement::capture(window, cx), cx);
  if state.workspace.is_none() {
    return Err("Wait for a playable file, clip, sequence or saved A/B comparison.".into());
  }
  serde_json::to_value(&state).map_err(|_| "Cannot encode the viewer session.".into())
}

pub struct Session {
  clips_dir: PathBuf,
  saved: Option<Checkpoint>,
}

impl Session {
  pub fn open(clips_dir: &Path, options: &mut WindowOptions, cx: &App) -> Self {
    let path = clips_dir.join(".clip-review/session.json");
    let saved = fs::read(path)
      .ok()
      .and_then(|data| serde_json::from_slice::<Checkpoint>(&data).ok());
    if let Some(saved) = &saved {
      saved.window.restore(options, cx);
    }
    Self {
      clips_dir: clips_dir.to_owned(),
      saved,
    }
  }

  pub fn attach(mut self, review: &mut Review, window: &mut Window, cx: &mut Context<Review>) {
    if let Some(saved) = &mut self.saved {
      review.restore_layout(saved.layout);
      if let Some(workspace) = &saved.workspace
        && !review.queue_workspace(workspace.clone())
      {
        saved.workspace = None;
        saved.position = None;
      }
      if let Some(position) = &saved.position {
        review.resume_at(position.segment_id.clone(), position.source_ms);
      }
    }

    // A visual test may restore a saved layout, but never replace the user's session.
    if review.offscreen() {
      return;
    }
    let (sender, receiver) = mpsc::channel();
    let folder = self.clips_dir.clone();
    let writer = thread::spawn(move || self.write_changes(receiver));
    let placement = Rc::new(Cell::new(Placement::capture(window, cx)));
    let current = placement.clone();
    cx.observe_window_bounds(window, move |_, window, cx| {
      if matches!(window.window_bounds(), WindowBounds::Windowed(_)) {
        current.set(Placement::capture(window, cx));
        cx.notify();
      }
    })
    .detach();

    let checkpoint = move |view: &Review, cx: &App| {
      if view.clips_dir() != folder {
        return None;
      }
      Some(Checkpoint::capture(view, placement.get(), cx))
    };
    let changes = sender.clone();
    let capture = checkpoint.clone();
    cx.observe_self(move |view, cx| {
      if let Some(state) = capture(view, cx) {
        let _ = changes.send(Some(state));
      }
    })
    .detach();

    cx.on_release(move |view, cx| {
      if let Some(state) = checkpoint(view, cx) {
        let _ = sender.send(Some(state));
      }
      let _ = sender.send(None);
      let _ = writer.join();
    })
    .detach();
  }

  fn write_changes(mut self, receiver: Receiver<Option<Checkpoint>>) {
    // Coalesce playhead updates until playback or resizing settles. A close flushes immediately.
    let mut latest = self.saved.clone();
    while let Ok(Some(first)) = receiver.recv() {
      let mut state = first.continuing(latest);
      let closing = loop {
        match receiver.recv_timeout(Duration::from_millis(450)) {
          Ok(Some(next)) => state = next.continuing(Some(state)),
          Err(RecvTimeoutError::Timeout) => break false,
          Ok(None) | Err(RecvTimeoutError::Disconnected) => break true,
        }
      };
      if self.saved.as_ref() != Some(&state) {
        match save(&self.clips_dir, &state) {
          Ok(()) => self.saved = Some(state.clone()),
          Err(error) => eprintln!("Could not save the review session: {error}"),
        }
      }
      if closing {
        break;
      }
      latest = Some(state);
    }
  }
}

fn save(clips_dir: &Path, state: &Checkpoint) -> io::Result<()> {
  let folder = clips_dir.join(".clip-review");
  match fs::create_dir(&folder) {
    Err(error)
      if error.kind() == io::ErrorKind::AlreadyExists
        && fs::symlink_metadata(&folder)?.is_dir() => {}
    other => other?,
  }
  let bytes = serde_json::to_vec_pretty(state)?;
  let temporary = folder.join(format!(".session-{}.tmp", std::process::id()));
  let mut file = fs::File::create_new(&temporary)?;
  let result = file
    .write_all(&bytes)
    .and_then(|()| file.sync_all())
    .and_then(|()| fs::rename(&temporary, folder.join("session.json")));
  if result.is_err() {
    let _ = fs::remove_file(&temporary);
  }
  result
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{point, size};
  use serde_json::json;
  use tempfile::tempdir;

  fn placement() -> Placement {
    Placement {
      display_index: None,
      frame: Bounds::new(point(px(50.), px(48.)), size(px(1200.), px(831.))),
      titlebar_height: px(28.),
    }
  }

  #[test]
  fn a_covered_window_keeps_its_display_until_a_new_one_is_known() {
    let state = Checkpoint {
      position: None,
      window: placement(),
      layout: Layout::default(),
      workspace: None,
    };
    let mut saved = state.clone();
    saved.window.display_index = Some(2);
    let covered = state.clone().continuing(Some(saved));
    assert_eq!(covered.window.display_index, Some(2));
    let mut moved = state.clone();
    moved.window.display_index = Some(1);
    assert_eq!(
      moved.continuing(Some(covered.clone())).window.display_index,
      Some(1)
    );
    let mut moved = state;
    moved.window.frame.origin.x += px(10.);
    assert_eq!(moved.continuing(Some(covered)).window.display_index, None);
  }

  #[test]
  fn old_sessions_restore_the_position_with_the_original_layout() {
    let old = json!({
      "segment_id": "first",
      "source_ms": 4200,
      "window": placement(),
    });
    let state: Checkpoint = serde_json::from_value(old).unwrap();
    assert_eq!(state.layout, Layout::default());
    let position = state.position.unwrap();
    assert_eq!(position.segment_id, "first");
    assert_eq!(position.source_ms, 4200);
  }

  #[test]
  fn a_layout_can_round_trip_before_any_media_is_ready() {
    let state = Checkpoint {
      position: None,
      workspace: None,
      window: placement(),
      layout: Layout {
        library_widths: PanelWidths {
          media_pool: 410,
          pool_before_inspector: true,
          pool_before_notes: true,
          ..Default::default()
        },
        sequence_widths: PanelWidths {
          inspector: 330,
          notes: 300,
          ..Default::default()
        },
        playback_resolution: PlaybackResolution::Quarter,
        fixed_playhead: true,
        disable_snapping: true,
        hide_preview_marks: true,
        hide_preload_indicators: true,
        source_tape: true,
        filmstrips: false,
        hide_waveforms: true,
        waveform_scale: WaveformScale::Double,
        tracks: TrackLayout {
          thumbnails: TimelineThumbnails::HeadTail,
          hide_clip_markers: true,
          hide_reuse: true,
          occupied_only: true,
          video_height: 82,
          audio_height: 36,
        },
      },
    };
    let value = serde_json::to_value(&state).unwrap();
    assert!(value.get("segment_id").is_none());
    assert!(value.get("source_ms").is_none());
    assert_eq!(serde_json::from_value::<Checkpoint>(value).unwrap(), state);
  }

  #[test]
  fn closing_flushes_the_latest_layout_and_last_playable_position() {
    let folder = tempdir().unwrap();
    let mut state = Checkpoint {
      workspace: None,
      position: Some(Position {
        segment_id: "first".into(),
        source_ms: 1234,
      }),
      window: placement(),
      layout: Layout::default(),
    };
    let session = Session {
      clips_dir: folder.path().to_owned(),
      saved: Some(state.clone()),
    };
    let (sender, receiver) = mpsc::channel();
    state.position = Some(Position {
      segment_id: "second".into(),
      source_ms: 5678,
    });
    sender.send(Some(state.clone())).unwrap();
    state.position = None;
    state.layout.source_tape = true;
    sender.send(Some(state.clone())).unwrap();
    state.layout.filmstrips = true;
    sender.send(Some(state.clone())).unwrap();
    sender.send(None).unwrap();
    session.write_changes(receiver);

    let bytes = fs::read(folder.path().join(".clip-review/session.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(saved["segment_id"], "second");
    assert_eq!(saved["source_ms"], 5678);
    assert_eq!(saved["layout"], json!(state.layout));
  }

  #[test]
  fn restoring_content_size_does_not_add_a_titlebar_on_every_launch() {
    let display = Bounds::new(point(px(0.), px(24.)), size(px(1512.), px(920.)));
    let minimum = size(px(820.), px(540.));
    let mut placement = placement();
    let content = placement.fit(display, minimum);
    assert_eq!(content.origin, placement.frame.origin);
    assert_eq!(content.size, size(px(1200.), px(803.)));

    placement.frame.origin = point(px(-500.), px(900.));
    let moved = placement.fit(display, minimum);
    assert_eq!(moved.left(), display.left());
    assert_eq!(moved.bottom() + placement.titlebar_height, display.bottom());

    placement.frame.size = size(px(3200.), px(2400.));
    let resized = placement.fit(display, minimum);
    assert_eq!(resized.origin, display.origin);
    assert_eq!(resized.size.width, display.size.width);
    assert_eq!(
      resized.size.height + placement.titlebar_height,
      display.size.height
    );
  }
}
