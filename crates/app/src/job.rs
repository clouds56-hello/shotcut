//! A single result from a background operation, polled by the UI.
//! Discarding the receiver cannot cancel a write already in progress.
use anyhow::Result;
use std::sync::mpsc::{self, Receiver, TryRecvError};
pub(crate) struct Job<T>(Receiver<Result<T>>);

impl<T: Send + 'static> Job<T> {
  pub(crate) fn start(task: impl FnOnce() -> Result<T> + Send + 'static) -> Self {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
      let _ = tx.send(task());
    });
    Self(rx)
  }
  pub(crate) fn take(slot: &mut Option<Self>) -> Option<Result<T>> {
    let result = match slot.as_ref()?.0.try_recv() {
      Ok(out) => out,
      Err(TryRecvError::Empty) => return None,
      Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("Background worker stopped")),
    };
    *slot = None;
    Some(result)
  }
}
