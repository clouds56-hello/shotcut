//! Review notes are explicit project writes, separate from the working
//! graph. Opening a thread never needs the original working file.
use crate::{
  Actor, Error, History, Origin, OriginKind, RenderSource, Result, db, history,
  source::{input_hash, restore, revision_body},
};
use review_core::{Id, PointRequest, ReviewPoint};
use rusqlite::{Connection, Row, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const COMMENT_CHARS: usize = 4096;
const MAX_PAGE: usize = 100;

/// An idle viewer only needs counts and the latest event number.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct ThreadCounts {
  pub total: i64,
  pub open: i64,
  pub latest: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThreadSubject {
  pub project: Uuid,
  pub point: ReviewPoint,
  pub sequence_name: String,
  pub shot_name: String,
  pub kind: OriginKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ThreadHead {
  pub id: Uuid,
  #[serde(flatten)]
  pub subject: ThreadSubject,
  pub base: Uuid,
  pub changed: usize,
  pub version: i64,
  pub resolved: bool,
  pub updated: i64,
  pub author: Actor,
  pub created_ms: i64,
  pub last_actor: Actor,
  pub last_ms: i64,
  pub preview: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
  Comment,
  Reply,
  Resolve,
  Reopen,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ThreadMessage {
  pub version: i64,
  pub actor: Actor,
  pub created_ms: i64,
  pub kind: MessageKind,
  #[serde(skip_serializing_if = "String::is_empty")]
  pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ThreadPage {
  pub project: Uuid,
  pub counts: ThreadCounts,
  pub threads: Vec<ThreadHead>,
  /// Pass as before to fetch older entries.
  pub next: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Conversation {
  pub head: ThreadHead,
  /// Ascending version order within this page. Omit before for the latest.
  pub messages: Vec<ThreadMessage>,
  pub next: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreadChange {
  Reply(String),
  Resolve,
  Reopen,
}

fn present(db: &Connection) -> Result<bool> {
  Ok(db.query_row(
    "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type='table' AND name='review_threads')",
    [],
    |row| row.get(0),
  )?)
}

pub(crate) fn counts(db: &Connection) -> Result<ThreadCounts> {
  if !present(db)? {
    return Ok(ThreadCounts::default());
  }
  Ok(db.query_row(
    "SELECT (SELECT count(*) FROM review_threads),
            (SELECT count(*) FROM review_threads WHERE resolved=0),
            COALESCE((SELECT max(number) FROM review_messages),0)",
    [],
    |r| {
      Ok(ThreadCounts {
        total: r.get(0)?,
        open: r.get(1)?,
        latest: r.get(2)?,
      })
    },
  )?)
}

fn body(text: &str) -> Result<&str> {
  let text = text.trim();
  if text.is_empty()
    || text.chars().count() > COMMENT_CHARS
    || text
      .chars()
      .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
  {
    return Err(Error::Invalid(
      "write a comment of 1 to 4096 printable characters",
    ));
  }
  Ok(text)
}

fn page_size(limit: usize) -> Result<usize> {
  if !(1..=MAX_PAGE).contains(&limit) {
    return Err(Error::Invalid(
      "expected a discussion page size between 1 and 100",
    ));
  }
  Ok(limit)
}

// Read the subject and a short excerpt without loading the saved overlay
// or the potentially long discussion. Indexed lookups serve both ends.
const HEAD: &str = "
  SELECT t.id,t.subject,i.base,i.changes,t.version,t.resolved,t.updated,
         a.actor,a.created_ms,z.actor,z.created_ms,substr(a.body,1,160),t.sequence
    FROM review_threads t
    JOIN review_inputs i ON i.digest=t.digest
    JOIN review_messages a ON a.thread=t.id AND a.version=1
    JOIN review_messages z ON z.thread=t.id AND z.version=t.version AND z.number=t.updated";

fn parse_head(r: &Row<'_>, project: Uuid) -> Result<ThreadHead> {
  let subject: ThreadSubject = serde_json::from_str(&r.get::<_, String>(1)?)?;
  if subject.project != project || subject.point.sequence.as_str() != r.get::<_, String>(12)? {
    return Err(Error::Invalid("invalid review subject"));
  }
  Ok(ThreadHead {
    id: r.get(0)?,
    subject,
    base: r.get(2)?,
    changed: usize::try_from(r.get::<_, i64>(3)?)
      .map_err(|_| Error::Invalid("invalid discussion change count"))?,
    version: r.get(4)?,
    resolved: r.get(5)?,
    updated: r.get(6)?,
    author: r.get(7)?,
    created_ms: r.get(8)?,
    last_actor: r.get(9)?,
    last_ms: r.get(10)?,
    preview: r.get(11)?,
  })
}

fn head(db: &Connection, id: Uuid, project: Uuid) -> Result<ThreadHead> {
  if !present(db)? {
    return Err(Error::Thread(id));
  }
  let mut query = db.prepare(&format!("{HEAD} WHERE t.id=?"))?;
  let mut rows = query.query([id])?;
  parse_head(rows.next()?.ok_or(Error::Thread(id))?, project)
}

impl History {
  /// Fetch every open anchor for a timeline in one read. List pagination
  /// and filters belong to the discussion panel. A timeline never loads
  /// the messages, snapshots or other sequences to place its markers.
  pub fn open_anchors(&self, project: Uuid, sequence: &Id) -> Result<Vec<(Uuid, ReviewPoint)>> {
    let mut db = db::open(&self.path, db::HISTORY, false)?;
    let tx = db.transaction()?;
    if history::identity(&tx)? != project {
      return Err(Error::Unrelated);
    }
    if !present(&tx)? {
      return Ok(Vec::new());
    }
    let mut query = tx.prepare(
      "SELECT id,subject FROM review_threads WHERE sequence=? AND resolved=0 ORDER BY updated DESC",
    )?;
    let mut rows = query.query([sequence.as_str()])?;
    let mut result = Vec::new();
    while let Some(r) = rows.next()? {
      let subject: ThreadSubject = serde_json::from_str(&r.get::<_, String>(1)?)?;
      if subject.project != project || &subject.point.sequence != sequence {
        return Err(Error::Invalid("invalid review subject"));
      }
      result.push((r.get(0)?, subject.point));
    }
    Ok(result)
  }

  pub fn threads(
    &self,
    sequence: Option<&Id>,
    resolved: Option<bool>,
    before: Option<i64>,
    limit: usize,
  ) -> Result<ThreadPage> {
    let limit = page_size(limit)?;
    let mut db = db::open(&self.path, db::HISTORY, false)?;
    let tx = db.transaction()?;
    let project = history::identity(&tx)?;
    let mut page = ThreadPage {
      project,
      counts: counts(&tx)?,
      threads: Vec::new(),
      next: None,
    };
    if page.counts.total == 0 {
      return Ok(page);
    }
    // Use constant predicates when a filter is absent so SQLite can
    // choose an ordered index without materializing every subject.
    let mut sql = format!("{HEAD} WHERE t.updated < ?1");
    if sequence.is_some() {
      sql.push_str(" AND t.sequence=?2")
    }
    if resolved.is_some() {
      sql.push_str(" AND t.resolved=?3")
    }
    sql.push_str(" ORDER BY t.updated DESC LIMIT ?4");
    let mut stmt = tx.prepare(&sql)?;
    let mut rows = stmt.query(params![
      before.unwrap_or(i64::MAX),
      sequence.map(Id::as_str),
      resolved,
      (limit + 1) as i64
    ])?;
    while let Some(r) = rows.next()? {
      if page.threads.len() == limit {
        page.next = page.threads.last().map(|t| t.updated);
        break;
      }
      page.threads.push(parse_head(r, project)?);
    }
    Ok(page)
  }

  pub fn thread(&self, id: Uuid, before: Option<i64>, limit: usize) -> Result<Conversation> {
    let limit = page_size(limit)?;
    let mut db = db::open(&self.path, db::HISTORY, false)?;
    let tx = db.transaction()?;
    let head = head(&tx, id, history::identity(&tx)?)?;
    let mut stmt = tx.prepare(
      "SELECT version,actor,created_ms,action,body FROM review_messages
       WHERE thread=? AND version<? ORDER BY version DESC LIMIT ?",
    )?;
    let last = head
      .version
      .checked_add(1)
      .ok_or(Error::Invalid("invalid thread version"))?;
    let end = before.unwrap_or(last).clamp(1, last);
    let mut rows = stmt.query(params![id, end, limit as i64])?;
    let mut messages = Vec::new();
    let mut expected = end.saturating_sub(1);
    while let Some(r) = rows.next()? {
      let version = r.get(0)?;
      let kind = match r.get::<_, String>(3)?.as_str() {
        "comment" if version == 1 => MessageKind::Comment,
        "reply" if version > 1 => MessageKind::Reply,
        "resolve" if version > 1 => MessageKind::Resolve,
        "reopen" if version > 1 => MessageKind::Reopen,
        _ => return Err(Error::Invalid("invalid discussion event")),
      };
      let text: String = r.get(4)?;
      if version != expected
        || match kind {
          MessageKind::Comment | MessageKind::Reply => body(&text)? != text,
          MessageKind::Resolve | MessageKind::Reopen => !text.is_empty(),
        }
      {
        return Err(Error::Invalid("invalid discussion message"));
      }
      expected -= 1;
      messages.push(ThreadMessage {
        version,
        actor: r.get(1)?,
        created_ms: r.get(2)?,
        kind,
        text,
      });
    }
    if expected > 0 && messages.len() < limit {
      return Err(Error::Invalid("discussion has missing messages"));
    }
    messages.reverse();
    let next = (expected > 0).then_some(expected + 1);
    Ok(Conversation {
      head,
      messages,
      next,
    })
  }
  pub fn comment(
    &self,
    source: &RenderSource,
    from: &Origin,
    target: &PointRequest,
    actor: Actor,
    text: &str,
  ) -> Result<ThreadHead> {
    let text = body(text)?;
    let point = source.project.review_point(target)?;
    let subject = ThreadSubject {
      project: source.project_id,
      shot_name: source.project.get(&point.shot)?.name.clone(),
      sequence_name: source.project.get(&point.sequence)?.name.clone(),
      point,
      kind: from.kind(),
    };
    let frozen = self.freeze(source, from)?;
    let changes = i64::try_from(frozen.changed).map_err(|_| Error::Invalid("too many changes"))?;
    let mut db = db::open(&self.path, db::HISTORY, true)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if history::identity(&tx)? != subject.project {
      return Err(Error::Unrelated);
    }
    let original = revision_body(&tx, source.base)?;
    if input_hash(&original, &frozen.origin, &frozen.overlay) != frozen.digest {
      return Err(Error::Invalid(
        "review input changed while adding a comment",
      ));
    }
    if !present(&tx)? {
      tx.execute_batch(include_str!("discussion.sql"))?
    }
    // An identical capture can have any number of subjects. Verify a
    // reused row in case the earlier project copy was incomplete.
    if tx.execute(
      "INSERT INTO review_inputs(digest,base,origin,overlay,changes) VALUES(?,?,?,?,?)
       ON CONFLICT(digest) DO NOTHING",
      params![
        frozen.digest,
        source.base,
        frozen.origin,
        frozen.overlay,
        changes
      ],
    )? == 0
    {
      let same: bool = tx.query_row(
        "SELECT base=? AND origin=? AND overlay=? AND changes=? FROM review_inputs WHERE digest=?",
        params![
          source.base,
          frozen.origin,
          frozen.overlay,
          changes,
          frozen.digest
        ],
        |r| r.get(0),
      )?;
      if !same {
        return Err(Error::Invalid(
          "saved discussion input differs from the original",
        ));
      }
    }
    let id = Uuid::new_v4();
    tx.execute(
      "INSERT INTO review_threads(id,digest,sequence,subject,version,resolved,updated)
       VALUES(?,?,?,?,1,0,0)",
      params![
        id,
        frozen.digest,
        target.sequence.as_str(),
        serde_json::to_string(&subject)?
      ],
    )?;
    let result = record(&tx, id, 1, actor, "comment", text)?;
    tx.commit()?;
    Ok(result)
  }

  pub fn change_thread(
    &self,
    id: Uuid,
    version: i64,
    actor: Actor,
    change: ThreadChange,
  ) -> Result<ThreadHead> {
    let mut db = db::open(&self.path, db::HISTORY, true)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current = head(&tx, id, history::identity(&tx)?)?;
    if current.version != version {
      return Err(Error::ThreadChanged {
        id,
        version: current.version,
      });
    }
    let (action, text) = match (&change, current.resolved) {
      (ThreadChange::Reply(s), false) => ("reply", body(s)?),
      (ThreadChange::Resolve, false) => ("resolve", ""),
      (ThreadChange::Reopen, true) => ("reopen", ""),
      (_, true) => return Err(Error::Invalid("reopen this discussion first")),
      (_, false) => return Err(Error::Invalid("this discussion is already open")),
    };
    let next = version
      .checked_add(1)
      .ok_or(Error::Invalid("invalid thread version"))?;
    let result = record(&tx, id, next, actor, action, text)?;
    tx.commit()?;
    Ok(result)
  }

  /// Read the exact input, even after the submitting working file and
  /// the active sequence have gone away. Resolve the anchor a second
  /// time against that graph before allowing it into comparison.
  pub fn thread_source(&self, id: Uuid) -> Result<RenderSource> {
    let mut db = db::open(&self.path, db::HISTORY, false)?;
    let tx = db.transaction()?;
    let project_id = history::identity(&tx)?;
    let head = head(&tx, id, project_id)?;
    let (digest, origin, overlay): (String, String, String) = tx.query_row(
      "SELECT i.digest,i.origin,i.overlay FROM review_threads t
       JOIN review_inputs i ON i.digest=t.digest WHERE t.id=?",
      [id],
      |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let original = revision_body(&tx, head.base)?;
    drop(tx);
    if input_hash(&original, &origin, &overlay) != digest {
      return Err(Error::Invalid("saved discussion input has changed"));
    }
    let (_, from, project) = restore(&original, &origin, &overlay, head.changed)?;
    let subject = head.subject;
    if from.kind() != subject.kind
      || project.review_point(&subject.point.request())? != subject.point
      || project.get(&subject.point.shot)?.name != subject.shot_name
      || project.get(&subject.point.sequence)?.name != subject.sequence_name
    {
      return Err(Error::Invalid(
        "saved discussion does not match its subject",
      ));
    }
    Ok(RenderSource {
      project_id,
      base: head.base,
      project,
    })
  }
}

fn record(
  tx: &Connection,
  id: Uuid,
  version: i64,
  actor: Actor,
  action: &str,
  text: &str,
) -> Result<ThreadHead> {
  tx.execute(
    "INSERT INTO review_messages(thread,version,actor,created_ms,action,body) VALUES(?,?,?,?,?,?)",
    params![id, version, actor, db::now(), action, text],
  )?;
  let cursor = tx.last_insert_rowid();
  tx.execute(
    "UPDATE review_threads SET version=?,resolved=?,updated=? WHERE id=?",
    params![version, action == "resolve", cursor, id],
  )?;
  head(tx, id, history::identity(tx)?)
}
