//! A paused jump uses a full-size rendered picture. Streaming instead keeps
//! the next decoder open and composes at the normal playback resolution.
mod flight;
use super::*;
use flight::{Candidate, Flight};
use std::sync::OnceLock;

#[derive(Clone)]
pub(super) struct Prepared {
  at: u64,
  view: View,
  key: String,
  image: Arc<gpui::RenderImage>,
  coverage: Option<Arc<render::Coverage>>,
}

impl Prepared {
  fn matches(&self, plan: &render::Plan, width: u32) -> bool {
    plan
      .preview_key(self.at, width, self.view)
      .is_ok_and(|key| key == self.key)
  }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::review::studio) struct Indicators {
  pub ready_ms: Vec<u64>,
  pub preparing_ms: Option<u64>,
}

pub(super) struct Preload {
  requested: Instant,
  first_ready_ms: OnceLock<u64>,
  width: u32,
  stop: AtomicBool,
  flight: Flight,
  joined: AtomicBool,
  pub paused_at: OnceLock<u64>,
  hit: AtomicBool,
  sequence: bool,
  // Share the displayed still with the next worker for an immediate
  // return jump. This never holds a monitor, a decoder or an older job.
  parked: OnceLock<Prepared>,
  next: OnceLock<Prepared>,
  previous: OnceLock<Prepared>,
  next_edit: OnceLock<Prepared>,
  previous_edit: OnceLock<Prepared>,
  // At either marked picture only, prepare the other end of the range.
  paired_mark: Option<u64>,
  paired_picture: OnceLock<Prepared>,
}

impl Preload {
  pub fn new(width: u32, sequence: bool, paired_mark: Option<u64>) -> Self {
    Self {
      requested: Instant::now(),
      first_ready_ms: OnceLock::new(),
      width,
      stop: AtomicBool::new(false),
      flight: Flight::default(),
      joined: AtomicBool::new(false),
      paused_at: OnceLock::new(),
      hit: AtomicBool::new(false),
      sequence,
      parked: OnceLock::new(),
      next: OnceLock::new(),
      previous: OnceLock::new(),
      next_edit: OnceLock::new(),
      previous_edit: OnceLock::new(),
      paired_mark,
      paired_picture: OnceLock::new(),
    }
  }

  pub fn elapsed_ms(&self) -> u64 {
    self.requested.elapsed().as_millis() as u64
  }

  pub(super) fn used_picture(&self) {
    self.hit.store(true, Ordering::Release);
  }

  pub fn picture_ready(&self) {
    self.first_ready_ms.get_or_init(|| self.elapsed_ms());
  }

  // Let the foreground seek get past process startup before competing for
  // decode bandwidth. A fast picture releases the prediction immediately.
  pub fn head_start(&self) {
    while self.first_ready_ms.get().is_none()
      && self.elapsed_ms() < cadence::LATE_MS
      && !self.stop.load(Ordering::Acquire)
    {
      std::thread::sleep(Duration::from_millis(8));
    }
  }

  fn slots(&self) -> [&OnceLock<Prepared>; 5] {
    [
      &self.paired_picture,
      &self.next_edit,
      &self.next,
      &self.previous_edit,
      &self.previous,
    ]
  }

  pub fn indicators(&self) -> Indicators {
    let preparing = self.flight.at();
    let mut ready_ms: Vec<_> = self
      .slots()
      .into_iter()
      .filter_map(|s| s.get().map(|p| p.at))
      .collect();
    ready_ms.sort_unstable();
    ready_ms.dedup();
    Indicators {
      preparing_ms: preparing.filter(|at| !ready_ms.contains(at)),
      ready_ms,
    }
  }

  pub fn state(
    &self,
    streams: &render::Preloads,
    first_picture_ms: Option<u64>,
  ) -> serde_json::Value {
    let indicators = self.indicators();
    serde_json::json!({
      "kind":"monitor",
      "started": streams.started.load(Ordering::Relaxed),
      "hits": streams.hits.load(Ordering::Relaxed),
      "late": streams.late.load(Ordering::Relaxed),
      "next_ready_ms": self.next.get().map(|p| p.at),
      "previous_ready_ms": self.previous.get().map(|p| p.at),
      "next_edit_ready_ms": self.next_edit.get().map(|p| p.at),
      "previous_edit_ready_ms": self.previous_edit.get().map(|p| p.at),
      "paired_mark_ready_ms": self.paired_picture.get().map(|p| p.at),
      "ready_ms": indicators.ready_ms,
      "preparing_ms": indicators.preparing_ms,
      "first_ready_ms": self.first_ready_ms.get(),
      "first_picture_ms": first_picture_ms,
      "joined_picture":self.joined.load(Ordering::Acquire),
      "used_picture": self.hit.load(Ordering::Acquire),
    })
  }

  pub fn cancel(&self) {
    self.stop.store(true, Ordering::Release);
    self.flight.cancel();
  }

  pub fn claim(&self, at: u64, view: View, width: u32) -> Option<Candidate> {
    if width != self.width {
      return None;
    }
    self.flight.claim(at, view, || self.candidate(at, view))
  }

  fn candidate(&self, at: u64, view: View) -> Option<Prepared> {
    self
      .slots()
      .into_iter()
      .filter_map(OnceLock::get)
      .find(|p| p.at == at && p.view == view)
      .cloned()
  }

  pub fn parked(&self, view: View) -> Option<Prepared> {
    self.parked.get().filter(|p| p.view == view).cloned()
  }

  pub fn is_anchor(&self, plan: &render::Plan, at: u64, view: View) -> bool {
    if !self.sequence || at >= plan.timeline.duration_ms() {
      return false;
    }
    // An asymmetric dissolve can put the clip entry and V1 edit on
    // different frames. Either can be the destination on a return jump.
    let timeline = &plan.timeline;
    self.paired_mark.is_some()
      || timeline.boundaries(at).current.is_some()
      || view.clip_entry(timeline, view.point(timeline.sample(at as f64)).row, false) == at
  }

  pub fn remember(&self, picture: &Picture, view: View, key: String) {
    let _ = self.parked.set(Prepared {
      at: picture.at,
      view,
      key,
      image: picture.active.clone(),
      coverage: picture.coverage.clone(),
    });
  }

  // Recheck both the scene and the file identities on the worker. An edit
  // or relink can change the pixels without changing the requested time.
  pub fn reuse(&self, plan: &render::Plan, candidate: Candidate) -> Option<Picture> {
    let (prepared, joined) = candidate.resolve(&self.stop)?;
    if self.stop.load(Ordering::Acquire) || !prepared.matches(plan, self.width) {
      return None;
    }
    self.joined.store(joined, Ordering::Release);
    self.used_picture();
    let picture = Picture {
      at: prepared.at,
      drawing: None,
      active: prepared.image,
      coverage: prepared.coverage,
      difference: None,
      other: None,
    };
    if self.is_anchor(plan, picture.at, prepared.view) {
      self.remember(&picture, prepared.view, prepared.key);
    }
    Some(picture)
  }

  fn targets(
    &self,
    plan: &render::Plan,
    at: u64,
    view: View,
  ) -> [(Option<u64>, &OnceLock<Prepared>); 5] {
    let duration = plan.timeline.duration_ms();
    let row = view.point(plan.timeline.sample(at as f64)).row;
    let next = (row + 1 < plan.shots.len())
      .then(|| view.clip_entry(&plan.timeline, row + 1, false))
      .filter(|&t| t > at && t < duration);
    let previous = (self.sequence && row > 0)
      .then(|| view.clip_entry(&plan.timeline, row - 1, false))
      .filter(|&t| t < at);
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
      (previous, &self.previous),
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
    for (time, slot) in targets {
      if self.stop.load(Ordering::Acquire) {
        return;
      }
      if let Some(time) = time {
        self.prepare_one(plan, time, view, slot);
      }
    }
  }

  // A repeated transport action wins over a coincident mark. Only
  // accelerate an existing target, never expand the set of predictions.
  pub fn priority(
    &self,
    plan: &render::Plan,
    at: u64,
    view: View,
    predicted_ms: Option<u64>,
  ) -> Option<(u64, &OnceLock<Prepared>)> {
    let target = predicted_ms.or(self.paired_mark)?;
    self
      .targets(plan, at, view)
      .into_iter()
      .find_map(|(time, slot)| {
        (time == Some(target) && slot.get().is_none()).then_some((target, slot))
      })
  }

  pub fn prepare_one(&self, plan: &render::Plan, at: u64, view: View, slot: &OnceLock<Prepared>) {
    if slot.get().is_some() || self.stop.load(Ordering::Acquire) {
      return;
    }
    if let Some(shared) = self.candidate(at, view) {
      let _ = slot.set(shared);
      return;
    }
    let Some((stop, tx)) = self.flight.start(&self.stop, at, view) else {
      return;
    };
    let render = || -> Result<Prepared, String> {
      let key = plan.preview_key(at, self.width, view)?;
      let (image, coverage) =
        render::Renderer::preview(plan, self.width)?.paused(at, view, &stop)?;
      Ok(Prepared {
        at,
        view,
        key,
        image: display_image(image)?,
        coverage,
      })
    };
    if let Ok(prepared) = render()
      && !stop.load(Ordering::Acquire)
    {
      let _ = slot.set(prepared.clone());
      let _ = tx.try_send(prepared);
    }
    self.flight.cancel();
  }
}
