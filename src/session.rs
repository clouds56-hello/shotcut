use crate::review::Review;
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
    let display_index = window
      .display(cx)
      .and_then(|display| cx.displays().iter().position(|d| d.id() == display.id()));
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

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Checkpoint {
  segment_id: String,
  source_ms: u64,
  window: Placement,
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

  pub fn attach(self, review: &mut Review, window: &mut Window, cx: &mut Context<Review>) {
    if let Some(saved) = &self.saved {
      review.resume_at(saved.segment_id.clone(), saved.source_ms);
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

    let checkpoint = move |view: &Review| {
      if view.clips_dir() != folder {
        return None;
      }
      let (id, source_ms) = view.resume_position()?;
      Some(Checkpoint {
        segment_id: id.to_owned(),
        source_ms,
        window: placement.get(),
      })
    };
    let changes = sender.clone();
    let capture = checkpoint.clone();
    cx.observe_self(move |view, _| {
      if let Some(state) = capture(view) {
        let _ = changes.send(Some(state));
      }
    })
    .detach();

    cx.on_release(move |view, _| {
      if let Some(state) = checkpoint(view) {
        let _ = sender.send(Some(state));
      }
      let _ = sender.send(None);
      let _ = writer.join();
    })
    .detach();
  }

  fn write_changes(mut self, receiver: Receiver<Option<Checkpoint>>) {
    // Coalesce playhead updates until playback or resizing settles. A close flushes immediately.
    while let Ok(Some(mut state)) = receiver.recv() {
      let closing = loop {
        match receiver.recv_timeout(Duration::from_millis(450)) {
          Ok(Some(next)) => state = next,
          Err(RecvTimeoutError::Timeout) => break false,
          Ok(None) | Err(RecvTimeoutError::Disconnected) => break true,
        }
      };
      if self.saved.as_ref() != Some(&state) {
        match save(&self.clips_dir, &state) {
          Ok(()) => self.saved = Some(state),
          Err(error) => eprintln!("Could not save the review session: {error}"),
        }
      }
      if closing {
        break;
      }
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

  #[test]
  fn restoring_content_size_does_not_add_a_titlebar_on_every_launch() {
    let display = Bounds::new(point(px(0.), px(24.)), size(px(1512.), px(920.)));
    let minimum = size(px(820.), px(540.));
    let mut placement = Placement {
      display_index: None,
      frame: Bounds::new(point(px(50.), px(48.)), size(px(1200.), px(831.))),
      titlebar_height: px(28.),
    };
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
