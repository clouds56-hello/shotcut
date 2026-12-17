//! A prediction belongs to its original viewer until another viewer
//! requests the very same picture. Only the consumer owns cancellation.
use super::*;
use std::sync::Mutex;

pub(in crate::review::studio::monitor) struct Pending {
  at: u64,
  view: View,
  stop: Arc<AtomicBool>,
  rx: Receiver<Prepared>,
}

impl Drop for Pending {
  fn drop(&mut self) {
    self.stop.store(true, Ordering::Release);
  }
}

pub(in crate::review::studio::monitor) enum Candidate {
  Ready(Prepared),
  Waiting(Pending),
}

impl Candidate {
  pub(super) fn resolve(self, stop: &AtomicBool) -> Option<(Prepared, bool)> {
    let pending = match self {
      Self::Ready(picture) => return Some((picture, false)),
      Self::Waiting(pending) => pending,
    };
    // Never wait on GPUI. The replacement worker can itself be cancelled
    // while the old decoder is blocked in an input read.
    while !stop.load(Ordering::Acquire) {
      match pending.rx.recv_timeout(Duration::from_millis(10)) {
        Ok(picture) => return Some((picture, true)),
        Err(mpsc::RecvTimeoutError::Timeout) => continue,
        Err(mpsc::RecvTimeoutError::Disconnected) => break,
      }
    }
    None
  }
}

#[derive(Default)]
pub(super) struct Flight(Mutex<Option<Pending>>);

impl Flight {
  pub(super) fn at(&self) -> Option<u64> {
    self.0.lock().ok()?.as_ref().map(|p| p.at)
  }

  pub(super) fn cancel(&self) {
    if let Ok(mut slot) = self.0.lock() {
      slot.take();
    }
  }

  pub(super) fn start(
    &self,
    stop: &AtomicBool,
    at: u64,
    view: View,
  ) -> Option<(Arc<AtomicBool>, mpsc::SyncSender<Prepared>)> {
    let mut slot = self.0.lock().ok()?;
    if stop.load(Ordering::Acquire) || slot.is_some() {
      return None;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::sync_channel(1);
    *slot = Some(Pending {
      at,
      view,
      stop: cancel.clone(),
      rx,
    });
    Some((cancel, tx))
  }

  pub(super) fn claim(
    &self,
    at: u64,
    view: View,
    ready: impl FnOnce() -> Option<Prepared>,
  ) -> Option<Candidate> {
    // The producer publishes into the immutable ready slot before retiring
    // the request. This lock only protects the handoff, never rendering.
    let mut slot = self.0.lock().ok()?;
    if let Some(picture) = ready() {
      return Some(Candidate::Ready(picture));
    }
    if slot.as_ref().is_some_and(|p| p.at == at && p.view == view) {
      return slot.take().map(Candidate::Waiting);
    }
    None
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn picture(at: u64) -> Prepared {
    Prepared {
      at,
      view: View::Program,
      key: String::new(),
      coverage: None,
      image: display_image(render::Frame {
        width: 1,
        height: 1,
        bgra: vec![0; 4],
      })
      .unwrap(),
    }
  }

  #[test]
  fn an_exact_jump_can_take_over_a_running_prediction_only_once() {
    let old = Preload::new(1280, true, Some(97));
    let (stop, tx) = old.flight.start(&old.stop, 97, View::Program).unwrap();
    assert_eq!(old.indicators().preparing_ms, Some(97));
    assert!(old.claim(96, View::Program, 1280).is_none());
    assert!(old.claim(97, View::Source, 1280).is_none());
    assert!(old.claim(97, View::Program, 1920).is_none());
    let candidate = old.claim(97, View::Program, 1280).unwrap();
    assert!(old.claim(97, View::Program, 1280).is_none());
    old.cancel();
    assert!(!stop.load(Ordering::Acquire));
    assert!(tx.try_send(picture(97)).is_ok());
    let (prepared, joined) = candidate.resolve(&AtomicBool::new(false)).unwrap();
    assert!(joined);
    assert_eq!(prepared.at, 97);
  }

  #[test]
  fn obsolete_predictions_cancel_and_disconnected_or_cancelled_reads_fall_back() {
    let old = Preload::new(1280, true, None);
    let (stop, _tx) = old.flight.start(&old.stop, 97, View::Program).unwrap();
    old.cancel();
    assert!(stop.load(Ordering::Acquire));
    assert!(old.flight.start(&old.stop, 97, View::Program).is_none());
    for cancel in [true, false] {
      let previous = Preload::new(1280, true, None);
      let (stop, tx) = previous
        .flight
        .start(&previous.stop, 97, View::Program)
        .unwrap();
      let candidate = previous.claim(97, View::Program, 1280).unwrap();
      if !cancel {
        drop(tx);
      }
      assert!(candidate.resolve(&AtomicBool::new(cancel)).is_none());
      assert!(stop.load(Ordering::Acquire));
    }
  }

  #[test]
  fn one_ready_indicator_per_time_even_when_marks_coincide_with_edits() {
    let old = Preload::new(1280, true, Some(900));
    let _request = old.flight.start(&old.stop, 900, View::Program).unwrap();
    let _ = old.paired_picture.set(picture(900));
    let _ = old.next_edit.set(picture(900));
    let _ = old.previous_edit.set(picture(127));
    assert_eq!(
      old.indicators(),
      Indicators {
        ready_ms: vec![127, 900],
        preparing_ms: None
      }
    );
    let candidate = old.claim(900, View::Program, 1280).unwrap();
    assert!(matches!(candidate, Candidate::Ready(_)));
  }
}
