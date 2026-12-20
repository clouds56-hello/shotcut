//! The external monitor and Program share one transport and one frame queue.
//! A paused worker keeps its feeds until a seek, view exit or tab switch.
use super::*;
use crate::render::observer::{self, Lens};
use std::sync::{Mutex, atomic::AtomicU64, mpsc::SyncSender};

pub(super) struct Control {
  due: Arc<AtomicU64>,
  desired: Arc<Mutex<Lens>>,
  wake: SyncSender<()>,
  stationary: bool,
}

pub(super) struct Worker {
  due: Arc<AtomicU64>,
  lens: Arc<Mutex<Lens>>,
  updates: Receiver<()>,
  replay: Option<Replay>,
}

struct Replay {
  start: u64,
  spare: usize,
  frames: Vec<Picture>,
}

impl Replay {
  fn picture(&self, index: usize, at: u64, lens: Lens) -> Option<Picture> {
    let saved = self.frames.get(index).filter(|p| p.at == at)?;
    if lens.perspective == observer::Perspective::Camera {
      // Every view carries the same program picture. Preserve the cached
      // projection in case we switch back to inspecting it on the next lap.
      return Some(Picture {
        other: None,
        drawing: None,
        ..saved.clone()
      });
    }
    (saved.drawing.as_ref()?.lens == lens).then(|| saved.clone())
  }

  fn replace(&mut self, index: usize, frame: &Picture) {
    // A new lens can begin halfway through a loop. The matching suffix
    // remains useful while rebuilding the prefix on the next pass.
    if let Some(slot) = self.frames.get_mut(index) {
      *slot = frame.clone();
    } else {
      debug_assert_eq!(index, self.frames.len());
      self.frames.push(frame.clone());
    }
  }
}

pub(super) fn connect(lens: Lens, stationary: bool) -> (Control, Worker) {
  let (wake, updates) = mpsc::sync_channel(1);
  let desired = Arc::new(Mutex::new(lens));
  let due = Arc::new(AtomicU64::new(0));
  (
    Control {
      due: due.clone(),
      desired: desired.clone(),
      wake,
      stationary,
    },
    Worker {
      due,
      lens: desired,
      updates,
      replay: None,
    },
  )
}

impl Control {
  pub(super) fn due(&self, at: u64) {
    self.due.store(at, Ordering::Relaxed);
  }

  fn desired(&self) -> Lens {
    *self.desired.lock().unwrap_or_else(|e| e.into_inner())
  }
}

impl Monitor {
  pub(in crate::review::studio) fn change_observer(&mut self, lens: Lens) -> bool {
    let Some(control) = self.observer.as_ref() else {
      return false;
    };
    if self.failed.is_some()
      || (self.rate == 0. && !control.stationary)
      || (control.stationary && lens.perspective == observer::Perspective::Camera)
      || self.stop.load(Ordering::Acquire)
    {
      return false;
    }
    *control.desired.lock().unwrap_or_else(|e| e.into_inner()) = lens;
    if control.stationary {
      match control.wake.try_send(()) {
        Ok(()) | Err(mpsc::TrySendError::Full(())) => {}
        Err(mpsc::TrySendError::Disconnected(())) => return false,
      }
      self.pending = true;
      self.end = false;
    }
    true
  }

  pub(in crate::review::studio) fn observing(&self) -> bool {
    self.observer.is_some()
  }

  pub(super) fn wait_for_observer(&mut self) -> bool {
    let Some(control) = self.observer.as_ref().filter(|c| c.stationary) else {
      return false;
    };
    // A repeated Pause can arrive before the new still. Its predecessor
    // may have the same lens and time, but different edits or resolution.
    // Only poll clears pending after installing the requested picture.
    let ready = !self.pending
      && self
        .drawing
        .as_ref()
        .is_some_and(|d| d.lens == control.desired());
    self.pending = !ready;
    self.end = ready;
    true
  }
}

impl Worker {
  pub(super) fn buffer_loop(&mut self, start: u64, spare: usize) {
    self.replay = Some(Replay {
      start,
      spare,
      frames: Vec::new(),
    });
  }

  fn desired(&self) -> Lens {
    *self.lens.lock().unwrap_or_else(|e| e.into_inner())
  }

  fn project(
    &self,
    viewer: &mut observer::Viewer<'_>,
    at: u64,
    active: Arc<gpui::RenderImage>,
    lens: Lens,
  ) -> Result<Picture, String> {
    let frame = viewer.project(lens)?;
    Ok(Picture {
      at,
      active,
      difference: None,
      coverage: None,
      other: Some(display_image(frame.frame)?),
      drawing: Some(Arc::new(frame.drawing)),
    })
  }

  pub(super) fn still(
    &self,
    plan: &render::Plan,
    width: u32,
    at: u64,
    cancel: &AtomicBool,
    send: impl Fn(Event) -> Result<(), String>,
  ) -> Result<(), String> {
    // Coalesce a rapid timeline drag before opening a set of decoders.
    std::thread::sleep(Duration::from_millis(18));
    if cancel.load(Ordering::Acquire) {
      return Ok(());
    }
    let mut viewer = observer::Viewer::new(plan, width)?;
    let active = display_image(viewer.sample(at, None, cancel)?)?;
    loop {
      if cancel.load(Ordering::Acquire) {
        return Ok(());
      }
      // Only the latest pointer position matters. Never accumulate drags.
      let _ = self.updates.try_recv();
      let picture = self.project(&mut viewer, at, active.clone(), self.desired())?;
      send(Event::Picture(picture))?;
      if self.updates.recv().is_err() {
        return Ok(());
      }
    }
  }

  pub(super) fn stream(
    &mut self,
    plan: &render::Plan,
    viewer: &mut observer::Viewer<'_>,
    range: Range<u64>,
    cancel: &AtomicBool,
    stats: &Arc<render::Preloads>,
    mut consume: impl FnMut(Picture) -> Result<(), String>,
  ) -> Result<(), String> {
    let end = range.end;
    let cache = self.replay.as_ref().is_some_and(|r| r.start == range.start);
    let grid = render::clock::Grid::default().preview(range);
    let mut times = grid.times().enumerate().peekable();
    let mut previous = None;
    while let Some((index, at)) = times.next() {
      if cancel.load(Ordering::Acquire) {
        return Ok(());
      }
      let lens = self.desired();
      if cache
        && let Some(picture) = self
          .replay
          .as_ref()
          .and_then(|r| r.picture(index, at, lens))
      {
        consume(picture)?;
        continue;
      }
      // A missed refresh must not put every later tick in debt. The UI
      // publishes its own clock, including any soundtrack resync. Keep the
      // first and last sample and never jump over a change of shot or layer.
      let due = self.due.load(Ordering::Relaxed);
      if !cache
        && let (Some(last), Some(&(_, next))) = (previous, times.peek())
        && late(last, next, due)
        && plan.same_preview_inputs(last, at)
        && plan.same_preview_inputs(at, next)
      {
        continue;
      }
      previous = Some(at);
      let (active, latest) = if lens.perspective == observer::Perspective::Camera {
        (
          display_image(viewer.program(at, end, cancel, stats)?)?,
          lens,
        )
      } else {
        let active = display_image(viewer.sample(at, Some((end, stats)), cancel)?)?;
        // An orbit gesture may arrive while a cold input is decoding.
        (active, self.desired())
      };
      let picture = if latest.perspective == observer::Perspective::Camera {
        Picture {
          at,
          active,
          coverage: None,
          difference: None,
          other: None,
          drawing: None,
        }
      } else {
        self.project(viewer, at, active, latest)?
      };
      if cache && let Some(replay) = &mut self.replay {
        if replay.frames.is_empty() {
          viewer.retain_loop_head(replay.spare);
        }
        replay.replace(index, &picture);
      }
      consume(picture)?;
    }
    Ok(())
  }
}

// Bound catch-up to a tenth of a second. A long stall should re-anchor
// the player, not silently leap over a large stretch of the edit.
fn late(previous: u64, next: u64, due: u64) -> bool {
  next <= due && next.saturating_sub(previous) <= 100
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn rebuilding_a_loop_prefix_keeps_the_matching_suffix_and_camera_picture() {
    let make = |at| {
      let image = display_image(render::Frame {
        width: 1,
        height: 1,
        bgra: vec![0; 4],
      })
      .unwrap();
      Picture {
        at,
        active: image.clone(),
        other: Some(image),
        drawing: None,
        coverage: None,
        difference: None,
      }
    };
    let mut replay = Replay {
      start: 800,
      spare: 0,
      frames: Vec::new(),
    };
    let last = make(833);
    replay.replace(0, &make(800));
    replay.replace(1, &last);
    replay.replace(0, &make(800));
    let lens = Lens::default();
    assert!(replay.picture(0, 833, lens).is_none());
    let camera = replay.picture(1, 833, lens).unwrap();
    assert!(Arc::ptr_eq(&last.active, &camera.active));
    assert!(camera.other.is_none());
    assert!(replay.frames[1].other.is_some());
    let scene = Lens {
      perspective: observer::Perspective::Scene,
      ..lens
    };
    assert!(replay.picture(1, 833, scene).is_none());
  }

  #[test]
  fn observer_playback_skips_only_overdue_ticks_with_a_bound_on_the_gap() {
    assert!(!late(100, 166, 0));
    assert!(!late(100, 166, 165));
    assert!(late(100, 166, 166));
    assert!(late(100, 200, 900));
    assert!(!late(100, 233, 900));
  }
}
