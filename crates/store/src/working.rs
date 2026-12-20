use crate::{Actor, Error, History, Result, db};
use review_core::{Change, Edit, Entry, Id, Project};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

mod data;
use data::{advance, load, read_status, record};

#[derive(Clone, Debug)]
pub struct WorkingCopy {
  path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Snapshot {
  pub status: Status,
  pub project: Project,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Status {
  pub id: Uuid,
  pub project: Uuid,
  pub base: Uuid,
  pub token: Uuid,
  pub generation: i64,
  pub dirty: bool,
  pub can_undo: bool,
  pub can_redo: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Event {
  pub generation: i64,
  pub token: Uuid,
  pub base: Uuid,
  pub created_ms: i64,
  pub actor: Actor,
  pub action: Action,
  pub changed: Vec<Id>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
  Apply,
  Undo,
  Redo,
  Publish,
}

impl WorkingCopy {
  pub(crate) fn create(path: &Path, project: Uuid, base: Uuid, state: &Project) -> Result<Self> {
    let path = db::create(path, db::WORKING, |db| {
      db.execute_batch(include_str!("working.sql"))?;
      db.execute(
        "INSERT INTO work (single,id,project,base,snapshot,token) VALUES(1,?,?,?,?,?)",
        params![
          Uuid::new_v4(),
          project,
          base,
          serde_json::to_string(state)?,
          Uuid::new_v4()
        ],
      )?;
      Ok(())
    })?;
    Ok(Self { path })
  }

  pub fn open(path: impl AsRef<Path>) -> Result<Self> {
    let path = path.as_ref().canonicalize()?;
    db::open(&path, db::WORKING, false)?;
    Ok(Self { path })
  }

  pub fn status(&self) -> Result<Status> {
    read_status(&db::open(&self.path, db::WORKING, false)?)
  }

  pub fn state(&self) -> Result<Snapshot> {
    let mut db = db::open(&self.path, db::WORKING, false)?;
    let tx = db.transaction()?;
    let status = read_status(&tx)?;
    let (_, project) = load(&tx)?;
    Ok(Snapshot { status, project })
  }

  pub fn events(&self, after: i64) -> Result<Vec<Event>> {
    let db = db::open(&self.path, db::WORKING, false)?;
    let mut stmt = db.prepare(
      "SELECT generation,token,base,created_ms,actor,action,changed
      FROM events WHERE generation>? ORDER BY generation",
    )?;
    let mut rows = stmt.query([after])?;
    let mut events = vec![];
    while let Some(r) = rows.next()? {
      events.push(Event {
        generation: r.get(0)?,
        token: r.get(1)?,
        base: r.get(2)?,
        created_ms: r.get(3)?,
        actor: r.get(4)?,
        action: serde_json::from_str(&r.get::<_, String>(5)?)?,
        changed: serde_json::from_str(&r.get::<_, String>(6)?)?,
      });
    }
    Ok(events)
  }

  pub fn changes(&self) -> Result<Vec<Change>> {
    let mut db = db::open(&self.path, db::WORKING, false)?;
    let tx = db.transaction()?;
    let (base, work) = load(&tx)?;
    Ok(base.diff(&work))
  }

  pub fn history_diff(&self, history: &History, at: Uuid) -> Result<Vec<Change>> {
    let state = self.state()?;
    let (project, base) = history.snapshot(at)?;
    if state.status.project != project {
      return Err(Error::Unrelated);
    }
    Ok(base.diff(&state.project))
  }

  pub fn restore(
    &self,
    token: Uuid,
    actor: Actor,
    history: &History,
    at: Uuid,
    objects: &[Id],
  ) -> Result<Snapshot> {
    let state = self.state()?;
    let (project, base) = history.snapshot(at)?;
    if state.status.project != project {
      return Err(Error::Unrelated);
    }
    let mut edits = vec![];
    for id in objects {
      if state.project.get(id).is_err() && base.get(id).is_err() {
        return Err(review_core::Error::Missing(id.clone()).into());
      }
      edits.extend(state.project.restore(id, base.get(id).ok()));
    }
    self.apply(token, actor, &edits)
  }

  pub fn apply(&self, token: Uuid, actor: Actor, edits: &[Edit]) -> Result<Snapshot> {
    self.write(token, None, |db, _, base, current| {
      let next = current.edit(edits)?;
      let delta = current.diff(&next);
      db.execute("DELETE FROM redo", [])?;
      db.execute(
        "INSERT INTO steps(parent,delta) SELECT cursor,? FROM work WHERE single=1",
        [serde_json::to_string(&delta)?],
      )?;
      let step = db.last_insert_rowid();
      record(db, base, &next, &delta)?;
      advance(db, Some(step), Some(step), actor, Action::Apply, &delta)?;
      Ok(next)
    })
  }

  pub fn undo(&self, token: Uuid, actor: Actor) -> Result<Snapshot> {
    self.step(token, actor, Action::Undo)
  }

  pub fn redo(&self, token: Uuid, actor: Actor) -> Result<Snapshot> {
    self.step(token, actor, Action::Redo)
  }

  fn step(&self, token: Uuid, actor: Actor, action: Action) -> Result<Snapshot> {
    self.write(token, None, |db, _, base, current| {
      let undo = action == Action::Undo;
      let (query, why) = if undo {
        (
          "SELECT id,parent,delta FROM steps WHERE id=(SELECT cursor FROM work)",
          "undo",
        )
      } else {
        (
          "SELECT id,parent,delta FROM steps WHERE id=(SELECT min(step) FROM redo)",
          "redo",
        )
      };
      let (step, parent, body): (i64, Option<i64>, String) = db
        .query_row(query, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?
        .ok_or(Error::NoStep(why))?;
      let delta: Vec<Change> = serde_json::from_str(&body)?;
      let mut edits = vec![];
      for change in &delta {
        let (from, to) = if undo {
          (&change.after, &change.before)
        } else {
          (&change.before, &change.after)
        };
        if current.get(&change.id).ok() != from.as_ref() {
          return Err(Error::Invalid("history disagrees with the working state"));
        }
        edits.extend(current.restore(&change.id, to.as_ref()));
      }
      let next = current.edit(&edits)?;
      let cursor = if undo {
        db.execute("INSERT INTO redo VALUES (?)", [step])?;
        parent
      } else {
        db.execute("DELETE FROM redo WHERE step=?", [step])?;
        Some(step)
      };
      record(db, base, &next, &delta)?;
      advance(db, cursor, Some(step), actor, action, &delta)?;
      Ok(next)
    })
  }

  /// A single transaction advances the checked branch and rebases the working
  /// file. The generation guard protects concurrent writers to that same file.
  pub fn publish(
    &self,
    token: Uuid,
    history: &History,
    branch: &Id,
    actor: Actor,
    message: &str,
  ) -> Result<Snapshot> {
    if message.trim().is_empty() {
      return Err(Error::Message);
    }
    self.write(token, Some(history), |db, status, base, current| {
      if !status.dirty {
        return Err(Error::Clean);
      }
      let project: Uuid =
        db.query_row("SELECT id FROM history.project WHERE single=1", [], |r| {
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
      if head != status.base {
        return Err(Error::BranchMoved {
          branch: branch.clone(),
          base: status.base,
          head,
        });
      }
      let body: String = db.query_row(
        "SELECT body FROM history.revisions WHERE id=?",
        [head],
        |r| r.get(0),
      )?;
      if serde_json::from_str::<Project>(&body)? != *base {
        return Err(Error::Invalid("base snapshot differs from its revision"));
      }
      let id = Uuid::new_v4();
      let snapshot = serde_json::to_string(&current)?;
      db.execute(
        "INSERT INTO history.revisions VALUES (?,?,?,?,?,?)",
        params![id, head, db::now(), actor, message, snapshot],
      )?;
      let count = db.execute(
        "UPDATE history.branches SET head=? WHERE name=? AND head=?",
        params![id, branch.as_str(), head],
      )?;
      if count != 1 {
        return Err(Error::Invalid("branch could not advance"));
      }
      db.execute(
        "UPDATE work SET base=?,snapshot=? WHERE single=1",
        params![id, snapshot],
      )?;
      db.execute("DELETE FROM overlay", [])?;
      db.execute("DELETE FROM redo", [])?;
      advance(db, None, None, actor, Action::Publish, &base.diff(&current))?;
      Ok(current)
    })
  }

  fn write(
    &self,
    token: Uuid,
    history: Option<&History>,
    run: impl FnOnce(&Connection, &Status, &Project, Project) -> Result<Project>,
  ) -> Result<Snapshot> {
    let mut db = db::open(&self.path, db::WORKING, true)?;
    if let Some(history) = history {
      db::attach_history(&db, &history.path)?;
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let status = read_status(&tx)?;
    if token != status.token {
      return Err(Error::Stale {
        current: status.token,
      });
    }
    let (base, current) = load(&tx)?;
    let project = run(&tx, &status, &base, current)?;
    let status = read_status(&tx)?;
    tx.commit()?;
    Ok(Snapshot { status, project })
  }
}
