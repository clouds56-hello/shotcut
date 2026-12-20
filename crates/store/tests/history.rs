use review_core::{Edit, Id, Media, MediaKind, Object, Size};
use review_store::{Actor::*, Error, History, WorkingCopy};
use std::fs;
use tempfile::tempdir;

fn id(value: &str) -> Id {
  value.parse().unwrap()
}

fn create() -> Edit {
  Edit::Create {
    id: id("a"),
    name: "Original".into(),
    object: Object::Media(Media {
      folder: None,
      identity: None,
      path: "image.png".into(),
      media: MediaKind::Image {
        size: Size {
          width: 640,
          height: 360,
        },
      },
    }),
  }
}

fn rename(name: &str) -> Edit {
  Edit::Rename {
    id: id("a"),
    name: name.into(),
  }
}

#[test]
fn a_portable_working_file_carries_undo_and_redo_between_sessions() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let history = History::create(root.join("cut.review")).unwrap();
  let initial = history.head(&id("main")).unwrap();
  let work = history.checkout(initial, root.join("try.changes")).unwrap();
  let start = work.state().unwrap();
  let first = work.apply(start.status.token, Agent, &[create()]).unwrap();
  let second = work
    .apply(first.status.token, Human, &[rename("Alternative")])
    .unwrap();
  let undo = work.undo(second.status.token, Human).unwrap();
  assert_eq!(first.project, undo.project);
  assert_ne!(first.status.token, undo.status.token);
  assert!(undo.status.can_redo && undo.status.dirty);
  let path = root.join("portable.changes");
  fs::copy(root.join("try.changes"), &path).unwrap();
  let copy = WorkingCopy::open(&path).unwrap();
  let redone = copy.redo(undo.status.token, Agent).unwrap();
  assert_eq!(redone.project, second.project);
  assert_eq!(work.state().unwrap(), undo);
  let restored = work.undo(undo.status.token, Agent).unwrap();
  assert!(!restored.status.dirty);
  assert_eq!(restored.project, start.project);
  let other = work
    .apply(
      restored.status.token,
      Human,
      &[create(), rename("New direction")],
    )
    .unwrap();
  assert!(!other.status.can_redo);
  assert!(work.redo(other.status.token, Agent).is_err());
  assert_eq!(work.events(0).unwrap().len(), 5);
  assert_eq!(copy.events(2).unwrap().len(), 2);
  assert_eq!(work.events(0).unwrap()[1].actor, Human);
  assert_eq!(history.revision(initial).unwrap(), start.project);
}

#[test]
fn stale_alternative_can_publish_on_a_new_branch_without_overwriting_history() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let history = History::create(root.join("cut.review")).unwrap();
  let initial = history.head(&id("main")).unwrap();
  let a = history.checkout(initial, root.join("a.changes")).unwrap();
  let b = history.checkout(initial, root.join("b.changes")).unwrap();
  let a1 = a
    .apply(a.state().unwrap().status.token, Agent, &[create()])
    .unwrap();
  let b1 = b
    .apply(
      b.state().unwrap().status.token,
      Human,
      &[create(), rename("Alternate")],
    )
    .unwrap();
  let a2 = a
    .publish(a1.status.token, &history, &id("main"), Agent, "First cut")
    .unwrap();
  assert!(!a2.status.dirty && !a2.status.can_undo && !a2.status.can_redo);
  assert_eq!(a1.project, a2.project);
  assert_eq!(history.revision(a2.status.base).unwrap(), a1.project);
  history.checkpoint(&id("v1"), a2.status.base).unwrap();
  assert!(matches!(
    b.publish(b1.status.token, &history, &id("main"), Human, "Other"),
    Err(Error::BranchMoved { .. })
  ));
  assert_eq!(b.state().unwrap(), b1);
  history.branch(&id("other"), initial).unwrap();
  let b2 = b
    .publish(b1.status.token, &history, &id("other"), Human, "Other")
    .unwrap();
  let info = history.info().unwrap();
  assert_eq!(info.branches[&id("main")], a2.status.base);
  assert_eq!(info.branches[&id("other")], b2.status.base);
  assert_eq!(info.checkpoints[&id("v1")], a2.status.base);
  assert_eq!(info.revisions.len(), 3);
  assert_eq!(info.revisions[2].parent, Some(initial));
  assert_eq!(info.revisions[2].actor, Human);
  assert_eq!(a.history_diff(&history, b2.status.base).unwrap().len(), 1);
  assert!(history.checkpoint(&id("v1"), b2.status.base).is_err());
  assert!(history.branch(&id("main"), initial).is_err());
  assert_eq!(history.info().unwrap(), info);
}

#[test]
fn failed_writes_and_read_only_navigation_do_not_touch_either_document() {
  let dir = tempdir().unwrap();
  let p = dir.path().join("p.review");
  let w = dir.path().join("w.changes");
  let h = History::create(&p).unwrap();
  let r = h.head(&id("main")).unwrap();
  let a = h.checkout(r, &w).unwrap();
  let token = a.state().unwrap().status.token;
  let state = a.apply(token, Agent, &[create()]).unwrap();
  let original = (fs::read(&p).unwrap(), fs::read(&w).unwrap());
  assert!(History::create(&p).is_err());
  assert!(h.checkout(r, &w).is_err());
  assert!(History::open(&w).is_err());
  assert!(WorkingCopy::open(&p).is_err());
  assert!(
    a.apply(state.status.token, Human, &[rename("bad"), create()])
      .is_err()
  );
  assert!(matches!(
    a.apply(token, Human, &[rename("bad")]),
    Err(Error::Stale { .. })
  ));
  let other = History::create(dir.path().join("other.review")).unwrap();
  assert!(
    a.publish(state.status.token, &other, &id("main"), Agent, "Wrong")
      .is_err()
  );
  assert_eq!(a.state().unwrap(), state);
  assert_eq!(a.history_diff(&h, r).unwrap().len(), 1);
  assert_eq!(original, (fs::read(&p).unwrap(), fs::read(&w).unwrap()));
}

#[test]
fn failure_between_branch_update_and_working_reset_rolls_back_both_files() {
  let dir = tempdir().unwrap();
  let p = dir.path().join("p.review");
  let w = dir.path().join("w.changes");
  let h = History::create(&p).unwrap();
  let info = h.info().unwrap();
  let a = h.checkout(info.branches[&id("main")], &w).unwrap();
  let state = a
    .apply(a.state().unwrap().status.token, Agent, &[create()])
    .unwrap();
  // A real SQLite failure in the second half of the publication transaction.
  rusqlite::Connection::open(&w)
    .unwrap()
    .execute_batch(
      "CREATE TRIGGER fail BEFORE UPDATE OF base ON work BEGIN SELECT RAISE(ABORT, 'stop'); END;",
    )
    .unwrap();
  let failure = a
    .publish(state.status.token, &h, &id("main"), Human, "Publish")
    .unwrap_err();
  assert!(failure.to_string().contains("stop"), "{failure}");
  assert_eq!(h.info().unwrap(), info);
  assert_eq!(a.state().unwrap(), state);
}

#[test]
fn racing_two_real_writers_accepts_exactly_one_batch() {
  use std::sync::Barrier;
  let dir = tempdir().unwrap();
  let h = History::create(dir.path().join("p.review")).unwrap();
  let w = h
    .checkout(h.head(&id("main")).unwrap(), dir.path().join("w.changes"))
    .unwrap();
  let before = w.status().unwrap();
  let barrier = Barrier::new(2);
  let run = |name: &str| {
    barrier.wait();
    w.apply(before.token, Agent, &[create(), rename(name)])
  };
  std::thread::scope(|scope| {
    let left = scope.spawn(|| run("Left"));
    let right = scope.spawn(|| run("Right"));
    let results = [left.join().unwrap(), right.join().unwrap()];
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
      results
        .iter()
        .filter(|r| matches!(r, Err(Error::Stale { .. })))
        .count(),
      1
    );
    let accepted = results.into_iter().find_map(Result::ok).unwrap();
    assert_eq!(accepted, w.state().unwrap());
    assert_eq!(w.events(0).unwrap().len(), 1);
  });
}

#[test]
fn deleting_and_recreating_an_object_cannot_leave_an_unreadable_overlay() {
  let dir = tempdir().unwrap();
  let h = History::create(dir.path().join("p.review")).unwrap();
  let r = h.head(&id("main")).unwrap();
  let w = h.checkout(r, dir.path().join("w.changes")).unwrap();
  let first = w
    .apply(w.status().unwrap().token, Agent, &[create()])
    .unwrap();
  let published = w
    .publish(first.status.token, &h, &id("main"), Agent, "Base")
    .unwrap();
  let removed = w
    .apply(
      published.status.token,
      Human,
      &[Edit::Remove { id: id("a") }],
    )
    .unwrap();
  let replacement = Edit::Create {
    id: id("a"),
    name: "Scene".into(),
    object: Object::Scene2D(review_core::Stage {
      rig: Default::default(),
      size: Size {
        width: 100,
        height: 100,
      },
      duration: review_core::Time::seconds(2),
      layers: vec![],
    }),
  };
  assert!(
    w.apply(removed.status.token, Agent, &[replacement])
      .is_err()
  );
  assert_eq!(w.state().unwrap(), removed);
  let restored = w
    .restore(
      removed.status.token,
      Human,
      &h,
      published.status.base,
      &[id("a")],
    )
    .unwrap();
  assert_eq!(restored.project, published.project);
  assert!(!restored.status.dirty);
  assert!(restored.status.can_undo);
  assert_eq!(
    w.undo(restored.status.token, Human).unwrap().project,
    removed.project
  );
}

fn author(work: &WorkingCopy, edits: &[Edit]) -> review_store::Snapshot {
  work
    .apply(work.status().unwrap().token, Agent, edits)
    .unwrap()
}

fn publish_to(work: &WorkingCopy, h: &History, branch: &str) -> review_store::Snapshot {
  work
    .publish(
      work.status().unwrap().token,
      h,
      &id(branch),
      Agent,
      "Move the film forward",
    )
    .unwrap()
}

fn at(work: &WorkingCopy, h: &History) -> review_store::RebaseTarget {
  review_store::RebaseTarget {
    token: work.status().unwrap().token,
    branch: id("main"),
    head: h.head(&id("main")).unwrap(),
  }
}

#[test]
fn update_is_undoable_offline_and_never_advances_a_branch() {
  use review_store::Action;
  let dir = tempdir().unwrap();
  let root = dir.path();
  let h = History::create(root.join("cut.review")).unwrap();
  let a = h
    .checkout(h.head(&id("main")).unwrap(), root.join("a.changes"))
    .unwrap();
  author(&a, &[create()]);
  let original = publish_to(&a, &h, "main");
  let b = h
    .checkout(original.status.base, root.join("b.changes"))
    .unwrap();
  let mut object = original.project.get(&id("a")).unwrap().object.clone();
  let Object::Media(ref mut image) = object else {
    unreachable!()
  };
  image.path = "portrait.png".into();
  image.folder = Some(id("card"));
  let before = author(
    &b,
    &[Edit::Replace {
      id: id("a"),
      object,
    }],
  );
  author(&a, &[rename("Final")]);
  let head = publish_to(&a, &h, "main");
  let history = h.info().unwrap();
  let target = at(&b, &h);
  let bytes = || ["cut.review", "b.changes"].map(|file| fs::read(root.join(file)).unwrap());
  let old = bytes();
  let plan = b.plan_rebase(&h, &target, &[]).unwrap();
  assert_eq!(plan.working, before);
  assert_eq!(plan.published, head.project);
  assert_eq!(plan.result.unresolved, 0);
  assert_eq!(old, bytes());
  let after = b.rebase(&h, Human, &target, &[]).unwrap();
  assert_eq!(after.project, plan.result.preview.unwrap());
  assert_eq!(after.status.base, head.status.base);
  assert!(after.status.dirty && after.status.can_undo && !after.status.can_redo);
  assert_eq!(after.project.get(&id("a")).unwrap().name, "Final");
  assert_eq!(
    after.project.get(&id("a")).unwrap().object,
    before.project.get(&id("a")).unwrap().object
  );
  assert_eq!(history, h.info().unwrap());
  assert_eq!(old[0], bytes()[0]);
  let event = b.events(before.status.generation).unwrap().pop().unwrap();
  assert_eq!(
    (event.actor, event.action, event.changed),
    (Human, Action::Rebase, vec![id("a")])
  );
  let away = tempdir().unwrap();
  fs::copy(root.join("b.changes"), away.path().join("only.changes")).unwrap();
  let c = WorkingCopy::open(away.path().join("only.changes")).unwrap();
  let back = c.undo(after.status.token, Human).unwrap();
  assert_eq!(back.project, before.project);
  assert_eq!(back.status.base, original.status.base);
  assert!(back.status.dirty && back.status.can_undo && back.status.can_redo);
  let first = c.undo(back.status.token, Human).unwrap();
  assert!(!first.status.dirty && first.status.can_redo);
  let again = c.redo(first.status.token, Agent).unwrap();
  assert_eq!(again.project, before.project);
  let last = c.redo(again.status.token, Agent).unwrap();
  assert_eq!(last.project, after.project);
  assert_eq!(last.status.base, head.status.base);
  assert_eq!(b.state().unwrap(), after);
  let final_state = publish_to(&b, &h, "main");
  assert_eq!(
    h.info().unwrap().revisions.last().unwrap().parent,
    Some(head.status.base)
  );
  assert_eq!(h.revision(final_state.status.base).unwrap(), after.project);
  assert_eq!(h.revision(original.status.base).unwrap(), original.project);
}

#[test]
fn identical_content_can_advance_only_the_base_and_undo_that_step() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let h = History::create(root.join("cut.review")).unwrap();
  let base = h.head(&id("main")).unwrap();
  let a = h.checkout(base, root.join("a.changes")).unwrap();
  let b = h.checkout(base, root.join("b.changes")).unwrap();
  author(&a, &[create()]);
  author(&b, &[create()]);
  let head = publish_to(&a, &h, "main");
  let aligned = b.rebase(&h, Agent, &at(&b, &h), &[]).unwrap();
  assert_eq!(aligned.project, head.project);
  assert!(!aligned.status.dirty && aligned.status.can_undo);
  assert!(b.events(1).unwrap()[0].changed.is_empty());
  let old = b.undo(aligned.status.token, Human).unwrap();
  assert_eq!(old.status.base, base);
  assert!(old.status.dirty);
  let new = b.redo(old.status.token, Agent).unwrap();
  assert_eq!(new.status.base, head.status.base);
  assert!(!new.status.dirty);
  assert!(matches!(
    b.rebase(&h, Human, &at(&b, &h), &[]),
    Err(Error::UpToDate)
  ));
  let clean = h.checkout(base, root.join("clean.changes")).unwrap();
  let advanced = clean.rebase(&h, Human, &at(&clean, &h), &[]).unwrap();
  assert_eq!(advanced.project, head.project);
  assert!(!advanced.status.dirty);
  assert_eq!(
    clean
      .undo(advanced.status.token, Human)
      .unwrap()
      .status
      .base,
    base
  );
}

#[test]
fn stale_incomplete_and_divergent_updates_leave_both_documents_untouched() {
  use review_core::{Resolution, Side};
  let dir = tempdir().unwrap();
  let root = dir.path();
  let h = History::create(root.join("cut.review")).unwrap();
  let base = h.head(&id("main")).unwrap();
  let a = h.checkout(base, root.join("a.changes")).unwrap();
  let b = h.checkout(base, root.join("b.changes")).unwrap();
  author(&a, &[create(), rename("First")]);
  let work = author(&b, &[create(), rename("Second")]);
  publish_to(&a, &h, "main");
  let t = at(&b, &h);
  let bytes = || ["cut.review", "b.changes"].map(|file| fs::read(root.join(file)).unwrap());
  let before = bytes();
  let plan = b.plan_rebase(&h, &t, &[]).unwrap();
  assert_eq!(plan.result.unresolved, 1);
  assert!(matches!(
    b.rebase(&h, Human, &t, &[]),
    Err(Error::Unresolved(1))
  ));
  let choice = Resolution {
    at: plan.result.changes[0].at.clone(),
    take: Side::Working,
  };
  assert!(
    b.rebase(&h, Human, &t, &[choice.clone(), choice.clone()])
      .is_err()
  );
  assert_eq!(bytes(), before);
  let choices = [choice];
  author(&a, &[rename("Third")]);
  publish_to(&a, &h, "main");
  let before = bytes();
  assert!(matches!(
    b.rebase(&h, Human, &t, &choices),
    Err(Error::BranchMoved { .. })
  ));
  assert!(matches!(
    b.plan_rebase(&h, &t, &choices),
    Err(Error::BranchMoved { .. })
  ));
  assert_eq!(bytes(), before);
  let t = at(&b, &h);
  let plan = b.plan_rebase(&h, &t, &choices).unwrap();
  assert_eq!(plan.result.preview.unwrap(), work.project);
  author(&b, &[rename("Fourth")]);
  let before = bytes();
  assert!(matches!(
    b.rebase(&h, Human, &t, &choices),
    Err(Error::Stale { .. })
  ));
  assert_eq!(bytes(), before);
  h.branch(&id("other"), base).unwrap();
  publish_to(&b, &h, "other");
  let before = bytes();
  assert!(matches!(
    b.rebase(&h, Human, &at(&b, &h), &[]),
    Err(Error::Diverged)
  ));
  let alien = History::create(root.join("alien.review")).unwrap();
  assert!(matches!(
    b.plan_rebase(&alien, &at(&b, &h), &[]),
    Err(Error::Unrelated)
  ));
  assert_eq!(bytes(), before);
}

#[test]
fn an_update_races_a_real_edit_and_rolls_back_an_interrupted_event() {
  use std::sync::Barrier;
  let dir = tempdir().unwrap();
  let root = dir.path();
  let h = History::create(root.join("film.review")).unwrap();
  let from = h.head(&id("main")).unwrap();
  let a = h.checkout(from, root.join("a.changes")).unwrap();
  let path = root.join("b.changes");
  let b = h.checkout(from, &path).unwrap();
  author(&a, &[create()]);
  publish_to(&a, &h, "main");
  let target = at(&b, &h);
  let history = h.info().unwrap();
  let before = b.state().unwrap();
  rusqlite::Connection::open(&path)
    .unwrap()
    .execute_batch(
      "CREATE TRIGGER fail BEFORE INSERT ON events BEGIN SELECT RAISE(ABORT,'stop'); END;",
    )
    .unwrap();
  let failure = b.rebase(&h, Human, &target, &[]).unwrap_err();
  assert!(failure.to_string().contains("stop"), "{failure}");
  assert_eq!(before, b.state().unwrap());
  assert_eq!(history, h.info().unwrap());
  assert!(b.events(0).unwrap().is_empty());
  let db = rusqlite::Connection::open(&path).unwrap();
  db.execute_batch("DROP TRIGGER fail").unwrap();
  assert_eq!(
    db.query_row("SELECT count(*) FROM steps", [], |r| r.get::<_, i64>(0))
      .unwrap(),
    0
  );
  drop(db);
  let barrier = Barrier::new(2);
  std::thread::scope(|threads| {
    let update = threads.spawn(|| {
      barrier.wait();
      b.rebase(&h, Human, &target, &[])
    });
    let edit = threads.spawn(|| {
      barrier.wait();
      b.apply(target.token, Agent, &[create(), rename("Agent wins")])
    });
    let outcomes = [update.join().unwrap(), edit.join().unwrap()];
    assert_eq!(
      outcomes
        .iter()
        .filter(|s| matches!(s, Err(Error::Stale { .. })))
        .count(),
      1
    );
    assert_eq!(
      outcomes.into_iter().find_map(Result::ok).unwrap(),
      b.state().unwrap()
    );
    assert_eq!(b.events(0).unwrap().len(), 1);
    assert_eq!(h.info().unwrap(), history);
  });
}
