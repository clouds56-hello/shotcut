use super::*;
use review_core::{Reconciliation, Resolution};

/// Select the branch by name, but never apply an update to a moving name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RebaseTarget {
  pub token: Uuid,
  pub branch: Id,
  pub head: Uuid,
}

#[derive(Clone, Debug)]
pub struct RebasePlan {
  pub target: RebaseTarget,
  pub working: Snapshot,
  pub published: Project,
  pub result: Reconciliation,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BaseChange {
  pub from: Uuid,
  pub to: Uuid,
  pub base_delta: Vec<Change>,
  pub delta: Vec<Change>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Step {
  Edit(Vec<Change>),
  Rebase(BaseChange),
}

impl RebasePlan {
  pub fn into_preview(self) -> Result<Project> {
    validated(self.result)
  }
}

fn validated(result: Reconciliation) -> Result<Project> {
  result.preview.ok_or_else(|| match result.problem {
    Some(problem) => Error::Incompatible(problem),
    None => Error::Unresolved(result.unresolved),
  })
}

impl WorkingCopy {
  pub fn recorded_base(&self, token: Uuid) -> Result<(Status, Project)> {
    let mut db = db::open(&self.path, db::WORKING, false)?;
    let tx = db.transaction()?;
    let status = read_status(&tx)?;
    check_token(&status, token)?;
    let base = data::read_base(&tx)?;
    Ok((status, base))
  }

  /// Pin both inputs in one read transaction. Subsequent choices must
  /// identify the exact same target, even when previewing a second time.
  pub fn plan_rebase(
    &self,
    history: &History,
    target: &RebaseTarget,
    choices: &[Resolution],
  ) -> Result<RebasePlan> {
    let mut db = db::open(&self.path, db::WORKING, false)?;
    db::attach_history(&db, &history.path, false)?;
    let tx = db.transaction()?;
    let status = read_status(&tx)?;
    check_token(&status, target.token)?;
    let (base, project) = load(&tx)?;
    let published = destination(&tx, &status, &base, target)?;
    // Release read locks before evaluating the composition.
    tx.commit()?;
    let result = base.reconcile(&project, &published, choices)?;
    Ok(RebasePlan {
      target: target.clone(),
      working: Snapshot { status, project },
      published,
      result,
    })
  }

  pub fn rebase(
    &self,
    history: &History,
    actor: Actor,
    target: &RebaseTarget,
    choices: &[Resolution],
  ) -> Result<Snapshot> {
    self.write(target.token, Some(history), |db, status, base, current| {
      let published = destination(db, status, base, target)?;
      let result = base.reconcile(&current, &published, choices)?;
      let next = validated(result)?;
      let update = BaseChange {
        from: status.base,
        to: target.head,
        base_delta: base.diff(&published),
        delta: current.diff(&next),
      };
      let step = push(db, &update)?;
      change_base(db, target.head, &published, &next)?;
      advance(
        db,
        Some(step),
        Some(step),
        actor,
        Action::Rebase,
        &update.delta,
      )?;
      Ok(next)
    })
  }
}

fn destination(
  db: &Connection,
  status: &Status,
  base: &Project,
  target: &RebaseTarget,
) -> Result<Project> {
  check_history(db, status, base, &target.branch, target.head)?;
  if target.head == status.base {
    return Err(Error::UpToDate);
  }
  let descendant: bool = db.query_row(
    "WITH RECURSIVE ancestors(id) AS (
      SELECT ? UNION
      SELECT r.parent FROM history.revisions r JOIN ancestors a ON r.id=a.id
      WHERE r.parent IS NOT NULL
    ) SELECT EXISTS(SELECT 1 FROM ancestors WHERE id=?)",
    params![target.head, status.base],
    |r| r.get(0),
  )?;
  if !descendant {
    return Err(Error::Diverged);
  }
  let head = revision(db, target.head)?;
  for (id, entry) in base.entries() {
    if let Ok(target) = head.get(id) {
      entry.object.check_replacement(id, &target.object)?;
    }
  }
  Ok(head)
}

fn revision(db: &Connection, id: Uuid) -> Result<Project> {
  let body: String = db
    .query_row("SELECT body FROM history.revisions WHERE id=?", [id], |r| {
      r.get(0)
    })
    .optional()?
    .ok_or(Error::Revision(id))?;
  Ok(serde_json::from_str(&body)?)
}

pub(super) fn check_history(
  db: &Connection,
  status: &Status,
  base: &Project,
  branch: &Id,
  expected: Uuid,
) -> Result<()> {
  let project: Uuid = db.query_row("SELECT id FROM history.project WHERE single=1", [], |r| {
    r.get(0)
  })?;
  if project != status.project {
    return Err(Error::Unrelated);
  }
  let head: Uuid = db
    .query_row(
      "SELECT head FROM history.branches WHERE name=?",
      [branch.as_str()],
      |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| Error::Branch(branch.clone()))?;
  if head != expected {
    return Err(Error::BranchMoved {
      branch: branch.clone(),
      base: expected,
      head,
    });
  }
  if revision(db, status.base)? != *base {
    return Err(Error::Invalid("base snapshot differs from its revision"));
  }
  Ok(())
}

pub(super) fn check_token(status: &Status, token: Uuid) -> Result<()> {
  if token != status.token {
    return Err(Error::Stale {
      current: status.token,
    });
  }
  Ok(())
}

pub(super) fn push(db: &Connection, body: &impl Serialize) -> Result<i64> {
  db.execute("DELETE FROM redo", [])?;
  db.execute(
    "INSERT INTO steps(parent,delta) SELECT cursor,? FROM work WHERE single=1",
    [serde_json::to_string(body)?],
  )?;
  Ok(db.last_insert_rowid())
}

pub(super) fn replay(project: &Project, delta: &[Change], undo: bool) -> Result<Project> {
  if delta.is_empty() {
    return Ok(project.clone());
  }
  let mut edits = vec![];
  for change in delta {
    let (from, to) = if undo {
      (&change.after, &change.before)
    } else {
      (&change.before, &change.after)
    };
    if project.get(&change.id).ok() != from.as_ref() {
      return Err(Error::Invalid("history disagrees with the working state"));
    }
    edits.extend(project.restore(&change.id, to.as_ref()));
  }
  Ok(project.replay(&edits)?)
}

pub(super) fn change_base(db: &Connection, id: Uuid, base: &Project, next: &Project) -> Result<()> {
  db.execute(
    "UPDATE work SET base=?,snapshot=? WHERE single=1",
    params![id, serde_json::to_string(base)?],
  )?;
  db.execute("DELETE FROM overlay", [])?;
  record(db, base, next, &base.diff(next))
}

impl BaseChange {
  pub(super) fn restore(
    &self,
    db: &Connection,
    id: Uuid,
    base: &Project,
    next: &Project,
    undo: bool,
  ) -> Result<()> {
    let (from, to) = if undo {
      (self.to, self.from)
    } else {
      (self.from, self.to)
    };
    if id != from {
      return Err(Error::Invalid("undo step has a different base"));
    }
    let restored = replay(base, &self.base_delta, undo)?;
    change_base(db, to, &restored, next)
  }
}
