//! Read only the next simultaneous group of animated layers. These are
//! sprites and controls, never rendered frames or active input coverage.
use super::*;
use crate::mesh::Prepared;
use std::{sync::mpsc, time::Duration};

pub(super) struct Upcoming {
  from: u64,
  at: u64,
  stop: Arc<AtomicBool>,
  inputs: HashMap<String, mpsc::Receiver<Prepared>>,
}

impl Drop for Upcoming {
  fn drop(&mut self) {
    self.stop.store(true, Ordering::Release);
  }
}

impl Upcoming {
  // Discard unclaimed inputs at a rewind or once the cut has passed.
  // Allow a short fade from zero before an incoming layer becomes active.
  pub(super) fn pending(&self, time: u64) -> bool {
    !self.inputs.is_empty() && (self.from..=self.at.saturating_add(200)).contains(&time)
  }

  pub(super) fn start<'a>(
    dir: &Path,
    from: u64,
    requests: impl Iterator<Item = (u64, &'a Placement)>,
  ) -> Option<Self> {
    let mut next = requests
      .filter_map(|(at, p)| match &p.source {
        Source::Animation { animation } if at > from && !p.surface.hidden => {
          Some((at, &p.id, animation))
        }
        _ => None,
      })
      .peekable();
    let at = next.peek()?.0;
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = stop.clone();
    let mut inputs = HashMap::new();
    let mut jobs = Vec::new();
    for (_, id, animation) in next.take_while(|x| x.0 == at).take(4) {
      let (tx, rx) = mpsc::sync_channel(1);
      inputs.insert(id.clone(), rx);
      jobs.push((tx, animation.clone()));
    }
    let dir = dir.to_owned();
    std::thread::Builder::new()
      .spawn(move || {
        for (sender, animation) in jobs {
          if cancel.load(Ordering::Acquire) {
            break;
          }
          if let Ok(ready) = Prepared::load(&dir, &animation, &cancel) {
            let _ = sender.send(ready);
          }
        }
      })
      .ok()?;
    Some(Self {
      from,
      at,
      stop,
      inputs,
    })
  }

  // Called only for an active placement in this immutable plan. A failed
  // speculative read falls through to the normal load with its own error.
  pub(super) fn claim(
    &mut self,
    id: &str,
    time: u64,
    width: u32,
    cancel: &AtomicBool,
  ) -> Result<Option<Animator>, String> {
    if time < self.at {
      return Ok(None);
    }
    let Some(rx) = self.inputs.remove(id) else {
      return Ok(None);
    };
    loop {
      check(cancel)?;
      match rx.recv_timeout(Duration::from_millis(16)) {
        Ok(ready) => return ready.start(width).map(Some).map_err(|e| e.to_string()),
        Err(mpsc::RecvTimeoutError::Timeout) => continue,
        Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn missing(id: usize, start: u64) -> Placement {
    serde_json::from_value(json!({
      "id":id.to_string(),"start_ms":start,"end_ms":start+200,
      "source":{"kind":"animation","animation":{
        "id":"sky","label":"Sky","frames":6,"fps":30,"manifest":"0".repeat(64),"images":[]
      }}
    }))
    .unwrap()
  }

  #[test]
  fn speculation_is_limited_to_the_next_group_and_a_failed_read_can_retry_normally() {
    let folder = tempfile::tempdir().unwrap();
    let mut shots: Vec<_> = (0..9)
      .map(|i| missing(i, if i == 8 { 600 } else { 400 }))
      .collect();
    shots[0].surface.hidden = true;
    let mut head =
      Upcoming::start(folder.path(), 200, shots.iter().map(|p| (p.start_ms, p))).unwrap();
    assert_eq!(head.inputs.len(), 4);
    assert!(!head.inputs.contains_key("0"));
    assert!(head.inputs.contains_key("4"));
    assert!(!head.inputs.contains_key("5"));
    assert!(!head.inputs.contains_key("8"));
    let cancel = AtomicBool::new(false);
    assert!(!head.pending(150));
    assert!(head.pending(400));
    assert!(!head.pending(800));
    assert!(head.claim("1", 399, 640, &cancel).unwrap().is_none());
    assert_eq!(head.inputs.len(), 4);
    assert!(head.claim("1", 400, 640, &cancel).unwrap().is_none());
    assert_eq!(head.inputs.len(), 3);
    cancel.store(true, Ordering::Relaxed);
    assert!(head.claim("2", 400, 640, &cancel).is_err());
    assert!(Upcoming::start(folder.path(), 600, shots.iter().map(|p| (p.start_ms, p))).is_none());
  }
}
