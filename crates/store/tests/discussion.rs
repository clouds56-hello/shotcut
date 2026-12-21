use review_core::{Edit, Id, PointRequest, Time};
use review_store::{
  Actor, Error, History, MessageKind, Origin, RenderSource, ThreadChange, ThreadCounts,
};
use rusqlite::Connection;
use serde_json::json;
use std::{fs, path::Path, sync::Barrier, thread};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn id(s: &str) -> Id {
  s.parse().unwrap()
}

fn setup(dir: &Path) -> Result<(History, Origin, RenderSource, PointRequest)> {
  let h = History::create(dir.join("project.review"))?;
  let base = h.head(&id("main"))?;
  let work = h.checkout(base, dir.join("take.changes"))?;
  let size = json!({"width":256,"height":144});
  let d = Time::seconds(2);
  let edits: Vec<Edit> = serde_json::from_value(json!([
    {"op":"create","id":"title","name":"Words","object":{"kind":"title","text":"Late light","size":size,"font_size":24}},
    {"op":"create","id":"shot","name":"First path","object":{"kind":"shot","source":"title","size":size,"duration":d}},
    {"op":"create","id":"film","name":"Morning","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},
       "shots":[{"id":"first","shot":"shot"},{"id":"last","shot":"shot","transition":{"from":"first","duration":Time::seconds(1)}}]}}
  ]))?;
  let state = work.apply(work.status()?.token, Actor::Agent, &edits)?;
  let source = RenderSource {
    project_id: h.project_id()?,
    base,
    project: state.project,
  };
  let target = PointRequest {
    sequence: id("film"),
    placement: Some(id("first")),
    at: Time::millis(1500),
    layer: None,
  };
  Ok((
    h,
    Origin::Working {
      token: state.status.token,
    },
    source,
    target,
  ))
}

#[test]
fn share_one_frozen_edit_across_subjects_and_restore_it_after_moving_the_project() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path();
  let (h, from, input, point) = setup(dir)?;
  let shared = dir.join("project.review");
  let file = dir.join("take.changes");
  let docs = || [fs::read(&shared).unwrap(), fs::read(&file).unwrap()];
  let before = docs();
  assert_eq!(h.info()?.discussion, ThreadCounts::default());
  assert!(h.threads(None, None, None, 10)?.threads.is_empty());
  assert!(h.open_anchors(input.project_id, &id("film"))?.is_empty());
  for bad in ["  ", "\t\n", "one\0two", &"x".repeat(4097)] {
    assert!(h.comment(&input, &from, &point, Actor::Agent, bad).is_err());
  }
  let mut later = point.clone();
  later.at = Time::seconds(2);
  assert!(
    h.comment(&input, &from, &later, Actor::Agent, "Stale shot")
      .is_err()
  );
  assert_eq!(docs(), before);
  let a = h.comment(
    &input,
    &from,
    &point,
    Actor::Human,
    "  Hold the tail a beat.  ",
  )?;
  assert_eq!(a.author, Actor::Human);
  assert_eq!(a.version, 1);
  assert_eq!(a.changed, 3);
  let b = h.comment(
    &input,
    &from,
    &PointRequest {
      placement: None,
      ..point
    },
    Actor::Agent,
    &"É".repeat(4096),
  )?;
  assert_ne!(a.subject.point.placement, b.subject.point.placement);
  assert_eq!(a.preview, "Hold the tail a beat.");
  assert_eq!(
    h.open_anchors(input.project_id, &id("film"))?,
    [
      (b.id, b.subject.point.clone()),
      (a.id, a.subject.point.clone())
    ]
  );
  assert!(h.open_anchors(input.base, &id("film")).is_err());
  assert!(h.open_anchors(input.project_id, &id("gone"))?.is_empty());
  assert_eq!(b.preview.chars().count(), 160);
  assert_eq!(fs::read(&file)?, before[1]);
  assert_eq!(h.info()?.revisions.len(), 1);
  assert_eq!(h.head(&id("main"))?, input.base);
  assert_eq!(
    h.info()?.discussion,
    ThreadCounts {
      total: 2,
      open: 2,
      latest: 2
    }
  );
  let db = Connection::open(&shared)?;
  assert_eq!(
    db.query_row("SELECT count(*) FROM review_inputs", [], |r| r
      .get::<_, i64>(0))?,
    1
  );
  drop(db);
  let one = h.threads(None, Some(false), None, 1)?;
  assert_eq!(one.threads, std::slice::from_ref(&b));
  assert_eq!(
    h.threads(Some(&id("film")), None, one.next, 1)?.threads,
    std::slice::from_ref(&a)
  );
  assert!(
    h.threads(Some(&id("gone")), None, None, 50)?
      .threads
      .is_empty()
  );
  assert!(h.threads(None, None, None, 0).is_err());
  assert!(h.thread(b.id, None, 101).is_err());
  fs::remove_file(file)?;
  let moved = dir.join("moved.review");
  fs::rename(shared, &moved)?;
  let h = History::open(&moved)?;
  let saved = fs::read(&moved)?;
  let replay = h.thread_source(a.id)?;
  assert_eq!(replay.project, input.project);
  assert_eq!(replay.base, input.base);
  assert_eq!(h.thread(a.id, None, 3)?.head, a);
  assert_eq!(
    h.thread(b.id, None, 2)?.messages[0].text.chars().count(),
    4096
  );
  assert_eq!(fs::read(&moved)?, saved);
  let db = Connection::open(&moved)?;
  db.execute("UPDATE review_inputs SET overlay='{}'", [])?;
  assert!(h.thread_source(a.id).is_err());
  assert!(h.thread_source(b.id).is_err());
  assert_eq!(h.thread(a.id, None, 1)?.head.version, 1);
  Ok(())
}

#[test]
fn concurrent_replies_have_one_winner_and_only_a_reopen_unlocks_replies() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let (h, from, input, point) = setup(temp.path())?;
  let note = h.comment(&input, &from, &point, Actor::Human, "Check the exact frame")?;
  let id = note.id;
  let gate = Barrier::new(2);
  let post = |text: &str| {
    gate.wait();
    h.change_thread(id, 1, Actor::Agent, ThreadChange::Reply(text.into()))
  };
  let mut results = thread::scope(|s| {
    let a = s.spawn(|| post("Checked the cut"));
    let b = post("Added a handle");
    [a.join().unwrap(), b]
  });
  results.sort_by_key(|r| r.is_err());
  assert_eq!(results[0].as_ref().unwrap().version, 2);
  assert!(matches!(
    results[1],
    Err(Error::ThreadChanged { version: 2, .. })
  ));
  let done = h.change_thread(id, 2, Actor::Human, ThreadChange::Resolve)?;
  assert!(done.resolved);
  assert!(
    h.open_anchors(input.project_id, &point.sequence)?
      .is_empty()
  );
  assert_eq!(h.info()?.discussion.open, 0);
  assert_eq!(h.threads(None, Some(true), None, 10)?.threads, [done]);
  let path = temp.path().join("project.review");
  let bytes = fs::read(&path)?;
  for change in [
    ThreadChange::Reply("Too late".into()),
    ThreadChange::Resolve,
  ] {
    assert!(h.change_thread(id, 3, Actor::Agent, change).is_err());
  }
  assert_eq!(fs::read(&path)?, bytes);
  let open = h.change_thread(id, 3, Actor::Agent, ThreadChange::Reopen)?;
  assert!(!open.resolved);
  assert_eq!(h.open_anchors(input.project_id, &point.sequence)?.len(), 1);
  assert!(
    h.change_thread(id, 4, Actor::Agent, ThreadChange::Reply("  ".into()))
      .is_err()
  );
  h.change_thread(
    id,
    4,
    Actor::Human,
    ThreadChange::Reply("One more frame".into()),
  )?;
  let newest = h.thread(id, None, 2)?;
  assert_eq!(newest.messages[0].kind, MessageKind::Reopen);
  assert_eq!(newest.messages[1].text, "One more frame");
  assert_eq!(newest.next, Some(4));
  let older = h.thread(id, newest.next, 3)?;
  assert_eq!(older.messages.len(), 3);
  assert_eq!(older.next, None);
  assert_eq!(older.messages[0].actor, Actor::Human);
  assert_eq!(older.messages[1].actor, Actor::Agent);
  assert_eq!(older.messages[2].kind, MessageKind::Resolve);
  assert_eq!(older.head.version, 5);
  assert_eq!(h.info()?.discussion.open, 1);
  Ok(())
}

#[test]
fn a_failed_first_message_rolls_back_the_subject_and_saved_overlay() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let (h, from, input, point) = setup(temp.path())?;
  let file = temp.path().join("project.review");
  let db = Connection::open(&file)?;
  db.execute_batch(include_str!("../src/discussion.sql"))?;
  db.execute_batch("CREATE TRIGGER interrupt BEFORE INSERT ON review_messages BEGIN SELECT RAISE(ABORT,'stopped'); END;")?;
  assert!(
    h.comment(&input, &from, &point, Actor::Agent, "Break here")
      .is_err()
  );
  for table in ["review_inputs", "review_threads", "review_messages"] {
    assert_eq!(
      db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
        .get::<_, i64>(0))?,
      0
    );
  }
  db.execute_batch("DROP TRIGGER interrupt;")?;
  let ok = h.comment(&input, &from, &point, Actor::Agent, "Recovered")?;
  assert_eq!(h.thread_source(ok.id)?.project, input.project);
  Ok(())
}
