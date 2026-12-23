use super::*;
use review_core::{Edit, Id};
use review_store::Actor;

fn id(s: &str) -> Id {
  s.parse().unwrap()
}

fn rename(w: &WorkingCopy, name: &str) -> Result<Snapshot> {
  Ok(w.apply(
    w.status()?.token,
    Actor::Agent,
    &[Edit::Rename {
      id: id("film"),
      name: name.into(),
    }],
  )?)
}

#[test]
fn send_the_latest_base_with_its_history_even_when_publication_was_skipped() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let root = dir.path().join("project");
  review_demo::create(&root)?;
  let history = History::open(root.join("first-light.review"))?;
  let work = WorkingCopy::open(root.join("take.changes"))?;
  let start = work.status()?;
  let store = review_agent::FolderStore::new(root.join("locations"), start.project);
  rename(&work, "Midday")?;
  let saved = work.publish(
    work.status()?.token,
    &history,
    &id("main"),
    Actor::Agent,
    "Cut at midday",
  )?;
  rename(&work, "Afternoon")?;
  let latest = rename(&work, "Evening")?;
  // Start from exactly the state a reader had before those writes.
  // Make the gap deterministic without slowing down the file reader.
  let watcher = watch(
    work.clone(),
    Some(history.clone()),
    &start,
    store,
    Uuid::nil(),
  )?;
  let receive = || watcher.arrivals.recv_timeout(Duration::from_secs(20));
  let Arrival::History {
    working: Some(state),
    info: Some(info),
  } = receive()?
  else {
    panic!("the working token and its new revision must travel together")
  };
  assert_eq!(*state, latest);
  assert_eq!(state.status.base, saved.status.base);
  assert_eq!(info, history.info()?);
  let ordinary = rename(&work, "Late light")?;
  let Arrival::Working(Ok(updated)) = receive()? else {
    panic!("normal changes should not replace the history")
  };
  assert_eq!(ordinary, updated);
  // A second working copy advances the branch without moving this reader.
  let other = history.checkout(saved.status.base, root.join("other.changes"))?;
  let edit = rename(&other, "A different title")?;
  let published = other.publish(
    edit.status.token,
    &history,
    &id("main"),
    Actor::Agent,
    "Second pass",
  )?;
  let Arrival::History {
    working: None,
    info: Some(refreshed),
  } = receive()?
  else {
    panic!("expected a separate history update")
  };
  assert_eq!(refreshed.branches[&id("main")], published.status.base);
  assert_eq!(work.status()?, updated.status);
  Ok(())
}

#[test]
fn reusing_a_known_revision_still_sends_the_working_snapshot() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let h = History::create(dir.path().join("film.review"))?;
  let work = h.checkout(h.head(&id("main"))?, dir.path().join("work.changes"))?;
  let mut readings = Revisions::new();
  assert!(matches!(
    readings.poll(&h, false, None),
    Some(Arrival::History {
      working: None,
      info: Some(_)
    })
  ));
  assert!(readings.poll(&h, true, None).is_none());
  let current = work.state()?;
  let Some(Arrival::History {
    working: Some(sent),
    info: Some(info),
  }) = readings.poll(&h, false, Some(Box::new(current.clone())))
  else {
    panic!("a known base must still deliver the working file")
  };
  assert_eq!(*sent, current);
  assert_eq!(info.project, current.status.project);
  Ok(())
}

#[test]
fn an_unavailable_history_does_not_hide_the_new_working_file() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let root = dir.path().join("sample");
  review_demo::create(&root)?;
  let path = root.join("first-light.review");
  let parked = root.join("offline.review");
  let history = History::open(&path)?;
  let work = WorkingCopy::open(root.join("take.changes"))?;
  let start = work.status()?;
  let store = review_agent::FolderStore::new(root.join("locations"), start.project);
  let edit = rename(&work, "South slope")?;
  let published = work.publish(
    edit.status.token,
    &history,
    &id("main"),
    Actor::Agent,
    "South slope",
  )?;
  std::fs::rename(&path, &parked)?;
  let watcher = watch(work.clone(), Some(history), &start, store, Uuid::nil())?;
  let receive = || watcher.arrivals.recv_timeout(Duration::from_secs(20));
  let Arrival::History {
    info: None,
    working: Some(current),
  } = receive()?
  else {
    panic!("a disconnected reader still needs the working state")
  };
  assert_eq!(*current, published);
  std::fs::rename(&parked, &path)?;
  let Arrival::History {
    info: Some(restored),
    working: None,
  } = receive()?
  else {
    panic!("the history should reconnect without another change")
  };
  assert_eq!(restored.branches[&id("main")], current.status.base);
  assert_eq!(work.status()?, current.status);
  Ok(())
}
