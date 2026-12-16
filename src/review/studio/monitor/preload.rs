//! A paused jump uses a full-size rendered picture. Streaming instead keeps
//! the next decoder open and composes at the normal playback resolution.
use super::*;
use std::sync::OnceLock;

#[derive(Clone)]
pub(super) struct Prepared {
  at: u64,
  view: View,
  key: String,
  image: Arc<gpui::RenderImage>,
}

pub(super) struct Preload {
  width: u32,
  pub stop: AtomicBool,
  pub paused_at: OnceLock<u64>,
  hit: AtomicBool,
  sequence: bool,
  next: OnceLock<Prepared>,
  next_edit: OnceLock<Prepared>,
  previous_edit: OnceLock<Prepared>,
}

impl Preload {
  pub fn new(width: u32, sequence: bool) -> Self {
    Self {
      width,
      stop: AtomicBool::new(false),
      paused_at: OnceLock::new(),
      hit: AtomicBool::new(false),
      sequence,
      next: OnceLock::new(),
      next_edit: OnceLock::new(),
      previous_edit: OnceLock::new(),
    }
  }

  pub fn state(&self, streams: &render::Preloads) -> serde_json::Value {
    serde_json::json!({
      "kind":"monitor",
      "started": streams.started.load(Ordering::Relaxed),
      "hits": streams.hits.load(Ordering::Relaxed),
      "late": streams.late.load(Ordering::Relaxed),
      "next_ready_ms": self.next.get().map(|p| p.at),
      "next_edit_ready_ms": self.next_edit.get().map(|p| p.at),
      "previous_edit_ready_ms": self.previous_edit.get().map(|p| p.at),
      "used_picture": self.hit.load(Ordering::Acquire),
    })
  }

  pub fn candidate(&self, at: u64, view: View) -> Option<Prepared> {
    [&self.next_edit, &self.next, &self.previous_edit]
      .into_iter()
      .filter_map(OnceLock::get)
      .find(|p| p.at == at && p.view == view)
      .cloned()
  }

  // Recheck both the scene and the file identities on the worker. An edit
  // or relink can change the pixels without changing the requested time.
  pub fn reuse(&self, plan: &render::Plan, prepared: Prepared) -> Option<Picture> {
    let Prepared {
      at,
      view,
      key,
      image,
    } = prepared;
    if key != plan.preview_key(at, self.width, view).ok()? {
      return None;
    }
    self.hit.store(true, Ordering::Release);
    Some(Picture {
      at,
      active: image,
      other: None,
    })
  }

  pub fn prepare(&self, plan: &render::Plan, at: u64, view: View) {
    let duration = plan.timeline.duration_ms();
    let row = view.point(plan.timeline.sample(at as f64)).row + 1;
    let next = (row < plan.shots.len())
      .then(|| view.clip_entry(&plan.timeline, row, false))
      .filter(|&t| t > at && t < duration);
    let edits = if self.sequence {
      plan.timeline.boundaries(at)
    } else {
      Default::default()
    };
    // The end itself has no incoming picture. Only warm real images.
    let targets = [
      (
        edits.next.map(|p| p.tape_ms).filter(|&t| t < duration),
        &self.next_edit,
      ),
      (next, &self.next),
      (edits.previous.map(|p| p.tape_ms), &self.previous_edit),
    ];
    if targets.iter().all(|(t, _)| t.is_none()) {
      return;
    }
    // Keep scrubbing cheap. No decoder or Metal context is held during
    // the idle delay, and a new monitor cancels this job on replacement.
    for _ in 0..11 {
      std::thread::sleep(Duration::from_millis(20));
      if self.stop.load(Ordering::Acquire) {
        return;
      }
    }
    // Render one target at a time. The next shot and the next edit
    // usually share a single image, except on asymmetric transitions.
    let render = |next| -> Result<Prepared, String> {
      if let Some(shared) = self.candidate(next, view) {
        return Ok(shared);
      }
      let key = plan.preview_key(next, self.width, view)?;
      let image = render::Renderer::preview(plan, self.width)?.sample(next, view, &self.stop)?;
      Ok(Prepared {
        at: next,
        view,
        key,
        image: display_image(image)?,
      })
    };
    for (time, slot) in targets {
      if self.stop.load(Ordering::Acquire) {
        return;
      }
      if let Some(time) = time
        && let Ok(prepared) = render(time)
        && !self.stop.load(Ordering::Acquire)
      {
        let _ = slot.set(prepared);
      }
    }
  }
}
