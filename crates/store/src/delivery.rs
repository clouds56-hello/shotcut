//! Export records share immutable revisions. Keep only the overlay required
//! to restore a working input. File locations and picker state stay local.
use crate::{Actor, Error, History, RebaseTarget, Result, WorkingCopy, db};
use review_core::{Entry, Id, Project, Resolution, Size, SourceIdentity, Time};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Origin {
  Working {
    token: Uuid,
  },
  Revision {
    revision: Uuid,
  },
  Base {
    token: Uuid,
  },
  Rebase {
    target: RebaseTarget,
    #[serde(default)]
    resolutions: Vec<Resolution>,
  },
  Delivery {
    id: Uuid,
  },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OriginKind {
  Working,
  Revision,
  Base,
  Rebase,
  Delivery,
}

impl Origin {
  pub fn kind(&self) -> OriginKind {
    match self {
      Self::Working { .. } => OriginKind::Working,
      Self::Revision { .. } => OriginKind::Revision,
      Self::Base { .. } => OriginKind::Base,
      Self::Rebase { .. } => OriginKind::Rebase,
      Self::Delivery { .. } => OriginKind::Delivery,
    }
  }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
  pub id: Uuid,
  pub project: Uuid,
  pub base: Uuid,
  pub created_ms: i64,
  pub sequence: Id,
  pub name: String,
  pub kind: OriginKind,
  /// Integrity of the exact bytes used for replay, including its revision.
  pub input_sha256: String,
  pub changed: usize,
  pub size: Size,
  pub frame_duration: Time,
  pub duration: Time,
  pub frames: u64,
  pub samples: u64,
  pub hardware_required: bool,
  pub identity: SourceIdentity,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Delivered {
  pub delivery: Delivery,
  pub from: Origin,
  pub project: Project,
}

pub struct RenderSource {
  pub project_id: Uuid,
  pub base: Uuid,
  pub project: Project,
}

pub struct Encoding {
  pub frames: u64,
  pub samples: u64,
  pub hardware_required: bool,
  pub identity: SourceIdentity,
}

type Overlay = BTreeMap<Id, Option<Entry>>;

fn present(db: &Connection) -> Result<bool> {
  Ok(db.query_row(
    "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type='table' AND name='deliveries')",
    [],
    |r| r.get(0),
  )?)
}

fn parse_summary(id: Uuid, base: Uuid, raw: String, project: Uuid) -> Result<Delivery> {
  let info: Delivery = serde_json::from_str(&raw)?;
  if info.id != id || info.base != base || info.project != project || !info.identity.valid() {
    return Err(Error::Invalid("invalid export record"));
  }
  Ok(info)
}

pub(crate) fn list(db: &Connection, project: Uuid, complete: bool) -> Result<Vec<Delivery>> {
  if !present(db)? {
    return Ok(Vec::new());
  }
  let mut statement =
    db.prepare("SELECT id,base,summary FROM deliveries WHERE complete=? ORDER BY rowid DESC")?;
  let mut rows = statement.query([complete])?;
  let mut items = Vec::new();
  while let Some(row) = rows.next()? {
    items.push(parse_summary(
      row.get(0)?,
      row.get(1)?,
      row.get(2)?,
      project,
    )?);
  }
  Ok(items)
}

/// The caller may retain this value during encoding. It holds neither a
/// connection nor a transaction and cannot follow a later working change.
pub struct Capture {
  project: Uuid,
  base: Uuid,
  from: Origin,
  sequence: Id,
  name: String,
  size: Size,
  duration: Time,
  frame_duration: Time,
  changed: usize,
  overlay: String,
  has_audio: bool,
  input_sha256: String,
}

// Hash the original stored representation. A later reader can add defaults
// to the schema without invalidating movies made by earlier builds.
fn input_hash(base: &str, origin: &str, overlay: &str) -> String {
  let mut digest = Sha256::new();
  for part in [base, origin, overlay] {
    digest.update((part.len() as u64).to_le_bytes());
    digest.update(part.as_bytes());
  }
  format!("{:x}", digest.finalize())
}

fn revision_body(db: &Connection, id: Uuid) -> Result<String> {
  db.query_row("SELECT body FROM revisions WHERE id=?", [id], |r| r.get(0))
    .optional()?
    .ok_or(Error::Revision(id))
}

fn verify_counts(delivery: &Delivery) -> Result<()> {
  let duration = delivery.duration;
  let step = delivery.frame_duration;
  let frames = delivery.frames;
  if frames == 0
    || duration == Time::ZERO
    || step == Time::ZERO
    || !step.times(frames).is_ok_and(|t| t >= duration)
    || !step.times(frames - 1).is_ok_and(|t| t < duration)
    || (delivery.samples != 0 && duration.units_ceil(48000).ok() != Some(delivery.samples))
    || !delivery.identity.valid()
  {
    return Err(Error::Invalid(
      "movie counts or identity disagree with the render input",
    ));
  }
  Ok(())
}

struct Stored {
  delivery: Delivery,
  from: String,
  overlay: String,
  original: String,
}

fn stored(db: &Connection, id: Uuid, complete: bool) -> Result<Stored> {
  if !present(db)? {
    return Err(Error::Delivery(id));
  }
  let (base, raw, from, overlay, original): (Uuid, String, String, String, String) = db
    .query_row(
      "SELECT d.base,d.summary,d.origin,d.overlay,r.body FROM deliveries d
       JOIN revisions r ON r.id=d.base WHERE d.id=? AND d.complete=?",
      params![id, complete],
      |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )
    .optional()?
    .ok_or(Error::Delivery(id))?;
  let identity = crate::history::identity(db)?;
  let delivery = parse_summary(id, base, raw, identity)?;
  if input_hash(&original, &from, &overlay) != delivery.input_sha256 {
    return Err(Error::Invalid("export inputs have changed"));
  }
  verify_counts(&delivery)?;
  Ok(Stored {
    delivery,
    from,
    overlay,
    original,
  })
}

impl History {
  pub fn prepare_delivery(&self, source: &RenderSource, from: &Origin, id: &Id) -> Result<Capture> {
    // Fail before a long encode when the selected project is unrelated or
    // read-only. An existing project needs no eager schema write.
    let db = db::open(&self.path, db::HISTORY, true)?;
    let project = crate::history::identity(&db)?;
    if project != source.project_id {
      return Err(Error::Unrelated);
    }
    let original = revision_body(&db, source.base)?;
    drop(db);
    let base: Project = serde_json::from_str(&original)?;
    let seq = source.project.sequence(id)?;
    let name = source.project.get(id)?.name.clone();
    let duration = source
      .project
      .duration(id)?
      .ok_or(Error::Invalid("missing sequence duration"))?;
    let overlay = base
      .diff(&source.project)
      .into_iter()
      .map(|c| (c.id, c.after))
      .collect::<Overlay>();
    let consistent = match from {
      Origin::Revision { revision } => *revision == source.base && overlay.is_empty(),
      Origin::Base { .. } => overlay.is_empty(),
      Origin::Delivery { id } => {
        let saved = self.delivery(*id)?;
        saved.delivery.base == source.base && saved.project == source.project
      }
      Origin::Rebase { target, .. } => target.head == source.base,
      Origin::Working { .. } => true,
    };
    if !consistent {
      return Err(Error::Invalid("render input disagrees with its origin"));
    }
    let changed = overlay.len();
    let overlay = serde_json::to_string(&overlay)?;
    let origin = serde_json::to_string(from)?;
    Ok(Capture {
      input_sha256: input_hash(&original, &origin, &overlay),
      project,
      base: source.base,
      from: from.clone(),
      sequence: id.clone(),
      name,
      frame_duration: seq.frame_duration,
      size: seq.size,
      duration,
      changed,
      overlay,
      has_audio: !seq.audio.is_empty(),
    })
  }

  /// Commit a recoverable input only after the encoder has flushed the
  /// complete movie. A pending entry is never an ordinary playback source.
  pub fn stage_delivery(&self, input: Capture, output: Encoding) -> Result<Delivery> {
    let record = Delivery {
      id: Uuid::new_v4(),
      created_ms: db::now(),
      project: input.project,
      base: input.base,
      sequence: input.sequence,
      name: input.name,
      kind: input.from.kind(),
      input_sha256: input.input_sha256,
      changed: input.changed,
      size: input.size,
      frame_duration: input.frame_duration,
      duration: input.duration,
      frames: output.frames,
      samples: output.samples,
      hardware_required: output.hardware_required,
      identity: output.identity,
    };
    verify_counts(&record)?;
    if input.has_audio != (record.samples > 0) {
      return Err(Error::Invalid(
        "movie audio differs from the rendered sequence",
      ));
    }
    let mut db = db::open(&self.path, db::HISTORY, true)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if crate::history::identity(&tx)? != record.project {
      return Err(Error::Unrelated);
    }
    let origin = serde_json::to_string(&input.from)?;
    let original = revision_body(&tx, record.base)?;
    if input_hash(&original, &origin, &input.overlay) != record.input_sha256 {
      return Err(Error::Invalid("export base changed during encoding"));
    }
    if !present(&tx)? {
      tx.execute_batch(include_str!("delivery.sql"))?;
    }
    tx.execute(
      "INSERT INTO deliveries(id,base,summary,origin,overlay,complete) VALUES(?,?,?,?,?,0)",
      params![
        record.id,
        record.base,
        serde_json::to_string(&record)?,
        origin,
        input.overlay
      ],
    )?;
    tx.commit()?;
    Ok(record)
  }

  /// A lookup observes both sets in a single read transaction. Finalizing an
  /// export concurrently cannot make the same row appear twice or disappear.
  pub fn movie_records(&self) -> Result<(Uuid, Vec<Delivery>, Vec<Delivery>)> {
    let mut db = db::open(&self.path, db::HISTORY, false)?;
    let tx = db.transaction()?;
    let project = crate::history::identity(&tx)?;
    Ok((
      project,
      list(&tx, project, true)?,
      list(&tx, project, false)?,
    ))
  }

  pub fn deliveries(&self, complete: bool) -> Result<Vec<Delivery>> {
    let mut db = db::open(&self.path, db::HISTORY, false)?;
    let tx = db.transaction()?;
    list(&tx, crate::history::identity(&tx)?, complete)
  }

  fn resolve_delivery(&self, record: &Delivery, commit: bool) -> Result<()> {
    let mut db = db::open(&self.path, db::HISTORY, true)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if crate::history::identity(&tx)? != record.project {
      return Err(Error::Unrelated);
    }
    if commit {
      // The writer and the user recovering an interrupted publication
      // may both finish after the file becomes visible. Only the same
      // validated record can count as a successful second completion.
      let (item, completed) = match stored(&tx, record.id, false) {
        Ok(item) => (item, false),
        Err(Error::Delivery(_)) => (stored(&tx, record.id, true)?, true),
        Err(e) => return Err(e),
      };
      if item.delivery != *record {
        return Err(Error::Delivery(record.id));
      }
      if completed {
        tx.commit()?;
        return Ok(());
      }
    }
    let sql = if commit {
      "UPDATE deliveries SET complete=1"
    } else {
      "DELETE FROM deliveries"
    };
    if !present(&tx)?
      || tx.execute(
        &format!("{sql} WHERE id=? AND summary=? AND complete=0"),
        params![record.id, serde_json::to_string(record)?],
      )? != 1
    {
      return Err(Error::Delivery(record.id));
    }
    tx.commit()?;
    Ok(())
  }

  pub fn complete_delivery(&self, record: &Delivery) -> Result<()> {
    self.resolve_delivery(record, true)
  }

  pub fn abandon_delivery(&self, record: &Delivery) -> Result<()> {
    self.resolve_delivery(record, false)
  }

  fn unpack_delivery(&self, id: Uuid) -> Result<(Project, Delivered)> {
    let mut db = db::open(&self.path, db::HISTORY, false)?;
    let tx = db.transaction()?;
    let Stored {
      delivery,
      from,
      overlay,
      original,
    } = stored(&tx, id, true)?;
    drop(tx);
    let from: Origin = serde_json::from_str(&from)?;
    let overlay: Overlay = serde_json::from_str(&overlay)?;
    let base: Project = serde_json::from_str(&original)?;
    if from.kind() != delivery.kind || delivery.changed != overlay.len() {
      return Err(Error::Invalid("invalid export origin or change count"));
    }
    let mut edits = vec![];
    for (key, entry) in overlay {
      let ops = base.restore(&key, entry.as_ref());
      if ops.is_empty() {
        return Err(Error::Invalid("redundant export overlay entry"));
      }
      edits.extend(ops);
    }
    let project = if edits.is_empty() {
      base.clone()
    } else {
      base.edit(&edits)?
    };
    let sequence = project.sequence(&delivery.sequence)?;
    if sequence.audio.is_empty() != (delivery.samples == 0)
      || sequence.size != delivery.size
      || sequence.frame_duration != delivery.frame_duration
      || project.duration(&delivery.sequence)? != Some(delivery.duration)
      || project.get(&delivery.sequence)?.name != delivery.name
    {
      return Err(Error::Invalid("saved export disagrees with its sequence"));
    }
    Ok((
      base,
      Delivered {
        delivery,
        from,
        project,
      },
    ))
  }

  pub fn delivery(&self, id: Uuid) -> Result<Delivered> {
    Ok(self.unpack_delivery(id)?.1)
  }

  pub fn checkout_delivery(
    &self,
    id: Uuid,
    path: impl AsRef<Path>,
    actor: Actor,
  ) -> Result<WorkingCopy> {
    let (base, snapshot) = self.unpack_delivery(id)?;
    WorkingCopy::create_with_changes(
      path.as_ref(),
      snapshot.delivery.project,
      snapshot.delivery.base,
      &base,
      Some((&snapshot.project, actor)),
    )
  }
}
