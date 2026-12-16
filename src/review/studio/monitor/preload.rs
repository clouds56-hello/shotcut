//! A paused jump uses a full-size rendered picture. Streaming instead keeps
//! the next decoder open and composes at the normal playback resolution.
use super::*;
use std::sync::OnceLock;

pub(super) const STILL_WIDTH: u32 = 1280;

#[derive(Clone)]
pub(super) struct Prepared {
  at: u64,
  view: View,
  key: String,
  image: Arc<gpui::RenderImage>,
}

#[derive(Default)]
pub(super) struct Preload {
  pub streams: Arc<render::Preloads>,
  pub stop: AtomicBool,
  pub paused_at: OnceLock<u64>,
  hit: AtomicBool,
  next: OnceLock<Prepared>,
}

impl Preload {
  pub fn state(&self) -> serde_json::Value {
    serde_json::json!({
      "kind":"monitor",
      "started": self.streams.started.load(Ordering::Relaxed),
      "hits": self.streams.hits.load(Ordering::Relaxed),
      "late": self.streams.late.load(Ordering::Relaxed),
      "next_ready_ms": self.next.get().map(|p| p.at),
      "used_picture": self.hit.load(Ordering::Acquire),
    })
  }

  pub fn candidate(&self, at: u64, view: View) -> Option<Prepared> {
    self
      .next
      .get()
      .filter(|p| p.at == at && p.view == view)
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
    if key != plan.preview_key(at, STILL_WIDTH, view).ok()? {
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
    let row = view.point(plan.timeline.sample(at as f64)).row + 1;
    if row >= plan.shots.len() {
      return;
    }
    let next = view.clip_entry(&plan.timeline, row, false);
    if next <= at || next >= plan.timeline.duration_ms() {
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
    let render = || -> Result<Prepared, String> {
      let key = plan.preview_key(next, STILL_WIDTH, view)?;
      let image = render::Renderer::preview(plan, STILL_WIDTH)?.sample(next, view, &self.stop)?;
      Ok(Prepared {
        at: next,
        view,
        key,
        image: display_image(image)?,
      })
    };
    if let Ok(prepared) = render()
      && !self.stop.load(Ordering::Acquire)
    {
      let _ = self.next.set(prepared);
    }
  }
}
