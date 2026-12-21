use crate::{Actor, Error, Result, WorkingCopy, db};
use review_core::{Id, Project};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::{
  collections::BTreeMap,
  path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct History {
  pub(crate) path: PathBuf,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct HistoryInfo {
  pub project: Uuid,
  pub branches: BTreeMap<Id, Uuid>,
  pub checkpoints: BTreeMap<Id, Uuid>,
  pub revisions: Vec<Revision>,
  pub deliveries: Vec<crate::Delivery>,
  pub discussion: crate::ThreadCounts,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Revision {
  pub id: Uuid,
  pub parent: Option<Uuid>,
  pub created_ms: i64,
  pub actor: Actor,
  pub message: String,
}

impl History {
  pub fn create(path: impl AsRef<Path>) -> Result<Self> {
    Self::create_as(path, Actor::Human)
  }

  pub fn create_as(path: impl AsRef<Path>, actor: Actor) -> Result<Self> {
    let path = db::create(path.as_ref(), db::HISTORY, |db| {
      db.execute_batch(include_str!("project.sql"))?;
      db.execute("INSERT INTO project VALUES (1,?)", [Uuid::new_v4()])?;
      let id = Uuid::new_v4();
      db.execute(
        "INSERT INTO revisions VALUES (?,NULL,?,?,'Initial project',?)",
        params![
          id,
          db::now(),
          actor,
          serde_json::to_string(&Project::default())?
        ],
      )?;
      db.execute("INSERT INTO branches VALUES ('main',?)", [id])?;
      Ok(())
    })?;
    Ok(Self { path })
  }

  pub fn open(path: impl AsRef<Path>) -> Result<Self> {
    let path = path.as_ref().canonicalize()?;
    db::open(&path, db::HISTORY, false)?;
    Ok(Self { path })
  }

  /// A cheap hint for an idle viewer. Always use info() for authoritative
  /// project identity and revision membership after a change.
  pub fn modified(&self) -> Result<std::time::SystemTime> {
    Ok(self.path.metadata()?.modified()?)
  }

  pub fn project_id(&self) -> Result<Uuid> {
    let db = db::open(&self.path, db::HISTORY, false)?;
    identity(&db)
  }

  pub fn info(&self) -> Result<HistoryInfo> {
    let mut db = db::open(&self.path, db::HISTORY, false)?;
    let tx = db.transaction()?;
    let project = identity(&tx)?;
    let branches = refs(&tx, "branches")?;
    let checkpoints = refs(&tx, "checkpoints")?;
    let mut stmt =
      tx.prepare("SELECT id,parent,created_ms,actor,message FROM revisions ORDER BY rowid")?;
    let revisions = stmt
      .query_map([], |r| {
        Ok(Revision {
          id: r.get(0)?,
          parent: r.get(1)?,
          created_ms: r.get(2)?,
          actor: r.get(3)?,
          message: r.get(4)?,
        })
      })?
      .collect::<rusqlite::Result<_>>()?;
    Ok(HistoryInfo {
      project,
      branches,
      checkpoints,
      revisions,
      deliveries: crate::delivery::list(&tx, project, true)?,
      discussion: crate::discussion::counts(&tx)?,
    })
  }

  pub fn head(&self, name: &Id) -> Result<Uuid> {
    let db = db::open(&self.path, db::HISTORY, false)?;
    db.query_row(
      "SELECT head FROM branches WHERE name=?",
      [name.as_str()],
      |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| Error::Branch(name.clone()))
  }

  pub fn revision(&self, at: Uuid) -> Result<Project> {
    Ok(self.snapshot(at)?.1)
  }

  pub fn snapshot(&self, at: Uuid) -> Result<(Uuid, Project)> {
    let db = db::open(&self.path, db::HISTORY, false)?;
    let (project, body): (Uuid, String) = db
      .query_row(
        "SELECT project.id,body FROM project,revisions WHERE project.single=1 AND revisions.id=?",
        [at],
        |r| Ok((r.get(0)?, r.get(1)?)),
      )
      .optional()?
      .ok_or(Error::Revision(at))?;
    Ok((project, serde_json::from_str(&body)?))
  }

  pub fn checkout(&self, at: Uuid, path: impl AsRef<Path>) -> Result<WorkingCopy> {
    let (project, body) = self.snapshot(at)?;
    WorkingCopy::create(path.as_ref(), project, at, &body)
  }

  pub fn branch(&self, name: &Id, at: Uuid) -> Result<()> {
    let db = db::open(&self.path, db::HISTORY, true)?;
    db.execute(
      "INSERT INTO branches (name,head) VALUES (?,?)",
      params![name.as_str(), at],
    )?;
    Ok(())
  }

  pub fn checkpoint(&self, name: &Id, at: Uuid) -> Result<()> {
    let db = db::open(&self.path, db::HISTORY, true)?;
    db.execute(
      "INSERT INTO checkpoints (name,head) VALUES (?,?)",
      params![name.as_str(), at],
    )?;
    Ok(())
  }
}

pub(crate) fn identity(db: &Connection) -> Result<Uuid> {
  Ok(db.query_row("SELECT id FROM project WHERE single=1", [], |r| r.get(0))?)
}

fn refs(db: &Connection, table: &'static str) -> Result<BTreeMap<Id, Uuid>> {
  let mut stmt = db.prepare(&format!("SELECT name,head FROM {table}"))?;
  let mut rows = stmt.query([])?;
  let mut out = BTreeMap::new();
  while let Some(row) = rows.next()? {
    out.insert(
      row.get::<_, String>(0)?.parse().map_err(Error::Invalid)?,
      row.get(1)?,
    );
  }
  Ok(out)
}
