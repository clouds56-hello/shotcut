use super::*;

pub(super) fn read_status(db: &Connection) -> Result<Status> {
  Ok(db.query_row(
    "SELECT id,project,base,token,generation,EXISTS(SELECT 1 FROM overlay),
    cursor IS NOT NULL,EXISTS(SELECT 1 FROM redo) FROM work WHERE single=1",
    [],
    |r| {
      Ok(Status {
        id: r.get(0)?,
        project: r.get(1)?,
        base: r.get(2)?,
        token: r.get(3)?,
        generation: r.get(4)?,
        dirty: r.get(5)?,
        can_undo: r.get(6)?,
        can_redo: r.get(7)?,
      })
    },
  )?)
}

pub(super) fn read_base(db: &Connection) -> Result<Project> {
  let body: String = db.query_row("SELECT snapshot FROM work WHERE single=1", [], |r| r.get(0))?;
  Ok(serde_json::from_str(&body)?)
}

pub(super) fn load(db: &Connection) -> Result<(Project, Project)> {
  let base = read_base(db)?;
  let mut stmt = db.prepare("SELECT id,body FROM overlay ORDER BY id")?;
  let mut rows = stmt.query([])?;
  let mut edits = vec![];
  while let Some(row) = rows.next()? {
    let id: Id = row.get::<_, String>(0)?.parse().map_err(Error::Invalid)?;
    let entry: Option<Entry> = row
      .get::<_, Option<String>>(1)?
      .map(|body| serde_json::from_str(&body))
      .transpose()?;
    let ops = base.restore(&id, entry.as_ref());
    if ops.is_empty() {
      return Err(Error::Invalid("redundant working entry"));
    }
    edits.extend(ops);
  }
  let current = if edits.is_empty() {
    base.clone()
  } else {
    base.replay(&edits)?
  };
  Ok((base, current))
}

pub(super) fn record(
  db: &Connection,
  base: &Project,
  next: &Project,
  changes: &[Change],
) -> Result<()> {
  let mut erase = db.prepare("DELETE FROM overlay WHERE id=?")?;
  let mut save = db.prepare(
    "INSERT INTO overlay(id,body) VALUES(?,?) ON CONFLICT(id) DO UPDATE SET body=excluded.body",
  )?;
  for change in changes {
    let id = &change.id;
    let entry = next.get(id).ok();
    let original = base.get(id).ok();
    if let (Some(old), Some(new)) = (original, entry) {
      old.object.check_replacement(id, &new.object)?;
    }
    if original == entry {
      erase.execute([id.as_str()])?;
    } else {
      save.execute(params![
        id.as_str(),
        entry.map(serde_json::to_string).transpose()?
      ])?;
    }
  }
  Ok(())
}

pub(super) fn advance(
  db: &Connection,
  cursor: Option<i64>,
  step: Option<i64>,
  actor: Actor,
  action: Action,
  delta: &[Change],
) -> Result<()> {
  db.execute(
    "UPDATE work SET cursor=?,token=?,generation=generation+1 WHERE single=1",
    params![cursor, Uuid::new_v4()],
  )?;
  let changed = delta.iter().map(|change| &change.id).collect::<Vec<_>>();
  db.execute(
    "INSERT INTO events SELECT generation,token,base,?,?,?,?,? FROM work WHERE single=1",
    params![
      db::now(),
      actor,
      serde_json::to_string(&action)?,
      step,
      serde_json::to_string(&changed)?
    ],
  )?;
  Ok(())
}
