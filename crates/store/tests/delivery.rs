use review_core::{Edit, Id, SourceIdentity};
use review_store::{Actor, Encoding, History, Origin, RenderSource};
use serde_json::json;
use std::fs;

fn id(value: &str) -> Id {
  value.parse().unwrap()
}

fn assemble() -> Vec<Edit> {
  let size = json!({"width":256,"height":144});
  serde_json::from_value(json!([
    {"op":"create","id":"art","name":"Title","object":{
      "kind":"title","size":size,"font_size":20,"text":"Northern wind"
    }},
    {"op":"create","id":"opening","name":"Opening","object":{
      "kind":"shot","size":size,"source":"art","duration":{"ticks":7,"scale":10}
    }},
    {"op":"create","id":"film","name":"Morning","object":{
      "kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},
      "shots":[{"id":"intro","shot":"opening"}]
    }}
  ]))
  .unwrap()
}

fn output() -> Encoding {
  Encoding {
    frames: 17,
    samples: 0,
    hardware_required: true,
    identity: SourceIdentity {
      bytes: 511,
      sample_sha256: "a".repeat(64),
      sha256: None,
    },
  }
}

#[test]
fn the_movie_survives_a_divergent_writer_a_missing_working_file_and_a_project_move()
-> Result<(), Box<dyn std::error::Error>> {
  let dir = tempfile::tempdir()?;
  let root = dir.path();
  let file = root.join("input.review");
  let history = History::create(&file)?;
  let branch = id("main");
  let original = history.head(&branch)?;
  let active = root.join("take.changes");
  let work = history.checkout(original, &active)?;
  let state = work.apply(work.status()?.token, Actor::Human, &assemble())?;
  let from = Origin::Working {
    token: state.status.token,
  };
  let source = RenderSource {
    project_id: state.status.project,
    base: original,
    project: state.project,
  };
  let initial = fs::read(&file)?;
  let plan = history.prepare_delivery(&source, &from, &id("film"))?;
  assert!(history.info()?.deliveries.is_empty());
  assert_eq!(initial, fs::read(&file)?);
  // No lock is held while other participants make and publish their edits.
  let other = work.apply(
    state.status.token,
    Actor::Agent,
    &[Edit::SetText {
      id: id("art"),
      text: "On the ridge".into(),
    }],
  )?;
  let saved = work.publish(
    other.status.token,
    &history,
    &branch,
    Actor::Human,
    "New caption",
  )?;
  let record = history.stage_delivery(plan, output())?;
  assert_eq!(record.changed, 3);
  assert_eq!(history.deliveries(false)?, std::slice::from_ref(&record));
  assert!(history.info()?.deliveries.is_empty());
  assert!(history.delivery(record.id).is_err());
  assert_eq!(work.status()?, saved.status);
  fs::remove_file(active)?;
  let moved = root.join("archive.review");
  fs::rename(file, &moved)?;
  let history = History::open(&moved)?;
  history.complete_delivery(&record)?;
  assert!(history.abandon_delivery(&record).is_err());
  assert_eq!(history.head(&branch)?, saved.status.base);
  assert_eq!(history.info()?.deliveries, std::slice::from_ref(&record));
  assert!(history.deliveries(false)?.is_empty());
  let snapshot = history.delivery(record.id)?;
  assert_eq!(snapshot.project, source.project);
  assert_eq!(snapshot.from, from);
  let reopened = history.checkout_delivery(record.id, root.join("copy.changes"), Actor::Agent)?;
  let replay = reopened.state()?;
  assert!(replay.status.dirty && replay.status.can_undo);
  assert_eq!(replay.status.base, original);
  assert_eq!(replay.project, source.project);
  let undone = reopened.undo(replay.status.token, Actor::Human)?;
  assert_eq!(undone.project, history.revision(original)?);
  assert_eq!(
    reopened.redo(undone.status.token, Actor::Agent)?.project,
    source.project
  );
  assert_eq!(history.info()?.revisions.len(), 2);
  Ok(())
}

#[test]
fn late_conflicts_never_expose_a_failed_movie_as_a_success()
-> Result<(), Box<dyn std::error::Error>> {
  let dir = tempfile::tempdir()?;
  let root = dir.path();
  let history = History::create(root.join("one.review"))?;
  let work = history.checkout(history.head(&id("main"))?, root.join("take.changes"))?;
  let state = work.apply(work.status()?.token, Actor::Human, &assemble())?;
  let revision = work.publish(
    state.status.token,
    &history,
    &id("main"),
    Actor::Human,
    "A single shot",
  )?;
  let base = revision.status.base;
  let from = Origin::Revision { revision: base };
  let source = RenderSource {
    project_id: revision.status.project,
    base,
    project: revision.project,
  };
  let other = History::create(root.join("two.review"))?;
  assert!(other.prepare_delivery(&source, &from, &id("film")).is_err());
  let prepare = || history.prepare_delivery(&source, &from, &id("film"));
  assert!(other.stage_delivery(prepare()?, output()).is_err());
  let mut invalid = output();
  invalid.frames = 16;
  assert!(history.stage_delivery(prepare()?, invalid).is_err());
  assert!(history.deliveries(false)?.is_empty());
  let record = history.stage_delivery(prepare()?, output())?;
  assert_eq!(record.changed, 0);
  history.abandon_delivery(&record)?;
  assert!(history.complete_delivery(&record).is_err());
  assert!(history.info()?.deliveries.is_empty());
  assert!(history.deliveries(false)?.is_empty());

  let mut tasks = vec![];
  for _ in 0..4 {
    let input = prepare()?;
    let writer = history.clone();
    tasks.push(std::thread::spawn(move || -> review_store::Result<_> {
      let pending = writer.stage_delivery(input, output())?;
      writer.complete_delivery(&pending)?;
      Ok(pending.id)
    }));
  }
  for task in tasks {
    assert_eq!(
      history.delivery(task.join().unwrap()?)?.project,
      source.project
    );
  }
  let shared = history.stage_delivery(prepare()?, output())?;
  let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
  let finishers = [0, 1].map(|_| {
    let writer = history.clone();
    let wait = barrier.clone();
    let item = shared.clone();
    std::thread::spawn(move || {
      wait.wait();
      writer.complete_delivery(&item)
    })
  });
  for task in finishers {
    task.join().unwrap()?;
  }
  let mut changed = shared.clone();
  changed.name.push('!');
  assert!(history.complete_delivery(&changed).is_err());
  assert!(history.abandon_delivery(&shared).is_err());
  let records = history.info()?.deliveries;
  assert_eq!(records.len(), 5);
  assert_eq!(records.iter().filter(|r| r.id == shared.id).count(), 1);
  assert_eq!(work.status()?, revision.status);
  let fresh = history
    .checkout_delivery(records[0].id, root.join("new.changes"), Actor::Human)?
    .status()?;
  assert!(!fresh.can_undo && !fresh.dirty);
  assert!(
    history
      .checkout_delivery(records[1].id, root.join("take.changes"), Actor::Human)
      .is_err()
  );
  assert_eq!(work.status()?, revision.status);
  Ok(())
}

#[test]
fn reject_damaged_inputs_and_prepare_nothing_on_a_read_only_project()
-> Result<(), Box<dyn std::error::Error>> {
  let dir = tempfile::tempdir()?;
  let file = dir.path().join("cuts.review");
  let history = History::create(&file)?;
  let base = history.head(&id("main"))?;
  let work = history.checkout(base, dir.path().join("edit.changes"))?;
  let original = work.apply(work.status()?.token, Actor::Human, &assemble())?;
  let source = RenderSource {
    project_id: original.status.project,
    base,
    project: original.project,
  };
  let from = Origin::Working {
    token: original.status.token,
  };
  let prepare = || history.prepare_delivery(&source, &from, &id("film"));
  let current = fs::metadata(&file)?.permissions();
  let mut readonly = current.clone();
  readonly.set_readonly(true);
  fs::set_permissions(&file, readonly)?;
  let before = fs::read(&file)?;
  assert_eq!(history.info()?.project, source.project_id);
  assert!(prepare().is_err());
  assert_eq!(fs::read(&file)?, before);
  fs::set_permissions(&file, current)?;
  let mut wrong = output();
  wrong.samples = 33600;
  assert!(history.stage_delivery(prepare()?, wrong).is_err());
  let sql = rusqlite::Connection::open(&file)?;
  let bad_base = prepare()?;
  let raw: String = sql.query_row("SELECT body FROM revisions WHERE id=?", [base], |r| {
    r.get(0)
  })?;
  sql.execute("UPDATE revisions SET body=body || ' ' WHERE id=?", [base])?;
  assert!(history.stage_delivery(bad_base, output()).is_err());
  sql.execute(
    "UPDATE revisions SET body=?1 WHERE id=?2",
    rusqlite::params![raw, base],
  )?;
  let interrupted = history.stage_delivery(prepare()?, output())?;
  let delivered = history.stage_delivery(prepare()?, output())?;
  history.complete_delivery(&delivered)?;
  assert_eq!(history.delivery(delivered.id)?.project, source.project);
  // Another valid title with the same duration could otherwise pass a
  // structural comparison while the actual picture was different.
  sql.execute(
    "UPDATE deliveries SET overlay=replace(overlay,'Northern wind','Southern wind')",
    [],
  )?;
  assert!(history.complete_delivery(&interrupted).is_err());
  assert!(history.delivery(delivered.id).is_err());
  assert_eq!(history.deliveries(false)?, [interrupted]);
  let file = dir.path().join("another.changes");
  assert!(
    history
      .checkout_delivery(delivered.id, &file, Actor::Human)
      .is_err()
  );
  assert!(!file.exists());
  assert_eq!(work.status()?, original.status);
  Ok(())
}
