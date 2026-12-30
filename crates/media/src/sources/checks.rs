//! An advancing monitor may offer one in-flight check to the next
//! scheduled picture. A completed response cannot authorize a later draw.
use super::{MediaRoot, QueuedLookup, Stamp};

#[derive(Default)]
pub(crate) struct PlaybackChecks {
  pub current: Option<QueuedLookup>,
  pub requested: bool,
  pub next: Option<QueuedLookup>,
}

impl PlaybackChecks {
  pub(super) fn begin(
    &mut self,
    root: &MediaRoot,
    name: &str,
    stamp: Stamp,
    cost: &mut Option<super::SourceCost>,
  ) -> anyhow::Result<Option<QueuedLookup>> {
    if let Some(request) = self.current.take().filter(|q| root.accepts(q, name, stamp)) {
      if let Some(cost) = cost {
        cost.overlapped_checks += 1;
      }
      return Ok(Some(request));
    }
    root.start_remote_stat(name, stamp)
  }
}

#[cfg(test)]
#[path = "../../../../tools/fixtures/storage.rs"]
mod fixture;

#[test]
fn an_accepted_in_flight_check_must_still_observe_replacement() -> anyhow::Result<()> {
  use std::{
    sync::atomic::Ordering::SeqCst,
    time::{Duration, Instant},
  };

  let server = fixture::Server::start()?;
  let name = "take";
  server.put(name, vec![1u8]);
  let root = MediaRoot::new(server.dav())?;
  let (_, stamp) = root.resolve_stamped(name)?;
  let gate = server.stats();
  let before = gate.lookups.load(SeqCst);
  gate.hold_listings.store(true, SeqCst);
  gate.gather(2);
  let mut checks = PlaybackChecks {
    current: root.start_remote_stat(name, stamp)?,
    ..Default::default()
  };
  let start = Instant::now();
  while gate.held.load(SeqCst) == 0 {
    assert!(start.elapsed() < Duration::from_secs(4));
    std::thread::sleep(Duration::from_millis(1));
  }
  let mut cost = Some(super::SourceCost::default());
  let pending = checks.begin(&root, name, stamp, &mut cost)?.unwrap();
  assert_eq!(cost.unwrap().overlapped_checks, 1);
  assert!(checks.current.is_none());
  server.put(name, vec![2u8]);
  gate.release();
  let (_, replaced, next) = root.finish_stat(name, pending, false)?;
  assert!(replaced != stamp && next.is_none());
  assert_eq!(gate.lookups.load(SeqCst), before + 1);
  Ok(())
}
