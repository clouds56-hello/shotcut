//! Sparse, immutable render inputs shared by movie records and review
//! threads. Store original bytes so new defaults cannot change a digest.
use crate::{Error, History, RebaseTarget, Result, db};
use review_core::{Entry, Id, Project, Resolution};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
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
  Thread {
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
  Thread,
}

impl Origin {
  pub fn kind(&self) -> OriginKind {
    match self {
      Self::Working { .. } => OriginKind::Working,
      Self::Revision { .. } => OriginKind::Revision,
      Self::Base { .. } => OriginKind::Base,
      Self::Rebase { .. } => OriginKind::Rebase,
      Self::Delivery { .. } => OriginKind::Delivery,
      Self::Thread { .. } => OriginKind::Thread,
    }
  }
}

pub struct RenderSource {
  pub project_id: Uuid,
  pub base: Uuid,
  pub project: Project,
}

type Overlay = BTreeMap<Id, Option<Entry>>;

// Hash the original stored representation. A later reader can add defaults
// to the schema without invalidating movies made by earlier builds.
pub(crate) fn input_hash(base: &str, origin: &str, overlay: &str) -> String {
  let mut digest = Sha256::new();
  for part in [base, origin, overlay] {
    digest.update((part.len() as u64).to_le_bytes());
    digest.update(part.as_bytes());
  }
  format!("{:x}", digest.finalize())
}

pub(crate) fn revision_body(db: &Connection, id: Uuid) -> Result<String> {
  db.query_row("SELECT body FROM revisions WHERE id=?", [id], |r| r.get(0))
    .optional()?
    .ok_or(Error::Revision(id))
}

pub(crate) struct Frozen {
  pub digest: String,
  pub changed: usize,
  pub overlay: String,
  pub origin: String,
}

impl History {
  pub(crate) fn freeze(&self, source: &RenderSource, from: &Origin) -> Result<Frozen> {
    // Check the project before beginning a long task. No locks or
    // transactions survive the original read.
    let db = db::open(&self.path, db::HISTORY, true)?;
    let project = crate::history::identity(&db)?;
    if project != source.project_id {
      return Err(Error::Unrelated);
    }
    let original = revision_body(&db, source.base)?;
    drop(db);
    let base: Project = serde_json::from_str(&original)?;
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
      Origin::Thread { id } => {
        let saved = self.thread_source(*id)?;
        saved.base == source.base && saved.project == source.project && saved.project_id == project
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

    Ok(Frozen {
      digest: input_hash(&original, &origin, &overlay),
      changed,
      overlay,
      origin,
    })
  }
}

pub(crate) fn restore(
  original: &str,
  from: &str,
  overlay: &str,
  changed: usize,
) -> Result<(Project, Origin, Project)> {
  let from: Origin = serde_json::from_str(from)?;
  let overlay: Overlay = serde_json::from_str(overlay)?;
  let base: Project = serde_json::from_str(original)?;
  if changed != overlay.len() {
    return Err(Error::Invalid("invalid saved change count"));
  }
  let mut edits = vec![];
  for (key, entry) in overlay {
    let ops = base.restore(&key, entry.as_ref());
    if ops.is_empty() {
      return Err(Error::Invalid("redundant saved change"));
    }
    edits.extend(ops);
  }
  let project = if edits.is_empty() {
    base.clone()
  } else {
    base.edit(&edits)?
  };

  Ok((base, from, project))
}
