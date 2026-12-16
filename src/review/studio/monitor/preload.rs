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

impl Prepared {
  fn matches(&self, plan: &render::Plan, width: u32) -> bool {
    plan
      .preview_key(self.at, width, self.view)
      .is_ok_and(|key| key == self.key)
  }
}

pub(super) struct Preload {
  width: u32,
  pub stop: AtomicBool,
  pub paused_at: OnceLock<u64>,
  hit: AtomicBool,
  sequence: bool,
  // Share the displayed still with the next worker for an immediate
  // return jump. This never holds a monitor, a decoder or an older job.
  parked: OnceLock<Prepared>,
  next: OnceLock<Prepared>,
  next_edit: OnceLock<Prepared>,
  previous_edit: OnceLock<Prepared>,
  // At either marked picture only, prepare the other end of the range.
  paired_mark: Option<u64>,
  paired_picture: OnceLock<Prepared>,
}

impl Preload {
  pub fn new(width: u32, sequence: bool, paired_mark: Option<u64>) -> Self {
    Self {
      width,
      stop: AtomicBool::new(false),
      paused_at: OnceLock::new(),
      hit: AtomicBool::new(false),
      sequence,
      parked: OnceLock::new(),
      next: OnceLock::new(),
      next_edit: OnceLock::new(),
      previous_edit: OnceLock::new(),
      paired_mark,
      paired_picture: OnceLock::new(),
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
      "paired_mark_ready_ms": self.paired_picture.get().map(|p| p.at),
      "used_picture": self.hit.load(Ordering::Acquire),
    })
  }

  pub fn candidate(&self, at: u64, view: View) -> Option<Prepared> {
    [
      &self.paired_picture,
      &self.next_edit,
      &self.next,
      &self.previous_edit,
    ]
    .into_iter()
    .filter_map(OnceLock::get)
    .find(|p| p.at == at && p.view == view)
    .cloned()
  }

  pub fn parked(&self, view: View) -> Option<Prepared> {
    self.parked.get().filter(|p| p.view == view).cloned()
  }

  pub fn is_anchor(&self, plan: &render::Plan, at: u64) -> bool {
    self.sequence
      && at < plan.timeline.duration_ms()
      && (self.paired_mark.is_some() || plan.timeline.boundaries(at).current.is_some())
  }

  pub fn remember(&self, picture: &Picture, view: View, key: String) {
    let _ = self.parked.set(Prepared {
      at: picture.at,
      view,
      key,
      image: picture.active.clone(),
    });
  }

  // Recheck both the scene and the file identities on the worker. An edit
  // or relink can change the pixels without changing the requested time.
  pub fn reuse(&self, plan: &render::Plan, prepared: Prepared) -> Option<Picture> {
    if !prepared.matches(plan, self.width) {
      return None;
    }
    self.hit.store(true, Ordering::Release);
    let picture = Picture {
      at: prepared.at,
      active: prepared.image,
      other: None,
    };
    if self.is_anchor(plan, picture.at) {
      self.remember(&picture, prepared.view, prepared.key);
    }
    Some(picture)
  }

  fn targets(
    &self,
    plan: &render::Plan,
    at: u64,
    view: View,
  ) -> [(Option<u64>, &OnceLock<Prepared>); 4] {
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
    // Prefer the other mark while reviewing a range. Duplicate targets
    // share an image. The exclusive timeline end has no incoming picture.
    [
      (
        self.paired_mark.filter(|&t| t < duration && t != at),
        &self.paired_picture,
      ),
      (
        edits.next.map(|p| p.tape_ms).filter(|&t| t < duration),
        &self.next_edit,
      ),
      (next, &self.next),
      (edits.previous.map(|p| p.tape_ms), &self.previous_edit),
    ]
  }

  // Publish the return path before the new frame reaches the viewer.
  // A second jump can arrive as soon as that frame is visible.
  pub fn carry(&self, plan: &render::Plan, at: u64, view: View, origin: Prepared) {
    let targets = self.targets(plan, at, view);
    if targets.iter().any(|(t, _)| *t == Some(origin.at)) && origin.matches(plan, self.width) {
      for (time, slot) in targets {
        if time == Some(origin.at) {
          let _ = slot.set(origin.clone());
        }
      }
    }
  }

  pub fn prepare(&self, plan: &render::Plan, at: u64, view: View) {
    let targets = self.targets(plan, at, view);
    if targets
      .iter()
      .all(|(t, slot)| t.is_none() || slot.get().is_some())
    {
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
        && slot.get().is_none()
        && let Ok(prepared) = render(time)
        && !self.stop.load(Ordering::Acquire)
      {
        let _ = slot.set(prepared);
      }
    }
  }
}
