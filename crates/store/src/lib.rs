//! Immutable project history and independent, portable working files.
#![forbid(unsafe_code)]

mod db;
mod delivery;
mod discussion;
pub use discussion::*;
mod history;
mod source;
pub use delivery::{Capture, Delivered, Delivery, Encoding};
pub use source::{Origin, OriginKind, RenderSource};
mod working;
pub use history::{History, HistoryInfo, Revision};
pub use working::{Action, Event, RebasePlan, RebaseTarget, Snapshot, Status, WorkingCopy};

use review_core::Id;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum Error {
  #[error(transparent)]
  Edit(#[from] review_core::Error),
  #[error(transparent)]
  File(#[from] std::io::Error),
  #[error(transparent)]
  Database(#[from] rusqlite::Error),
  #[error(transparent)]
  Data(#[from] serde_json::Error),
  #[error("invalid document: {0}")]
  Invalid(&'static str),
  #[error("working file has changed, read state again (current token {current})")]
  Stale { current: Uuid },
  #[error("branch '{branch}' moved from {base} to {head}")]
  BranchMoved { branch: Id, base: Uuid, head: Uuid },
  #[error("this working file belongs to another project")]
  Unrelated,
  #[error("no changes to publish")]
  Clean,
  #[error("already based on this revision")]
  UpToDate,
  #[error("the branch does not descend from this base, compare it or publish to another branch")]
  Diverged,
  #[error("choose a side for each of the {0} remaining conflicts")]
  Unresolved(usize),
  #[error("the combined edit is invalid: {0}")]
  Incompatible(String),
  #[error("nothing to {0}")]
  NoStep(&'static str),
  #[error("unknown or unavailable export {0}")]
  Delivery(Uuid),
  #[error("unknown or unavailable discussion {0}")]
  Thread(Uuid),
  #[error("discussion {id} changed, read it again at version {version}")]
  ThreadChanged { id: Uuid, version: i64 },
  #[error("unknown revision {0}")]
  Revision(Uuid),
  #[error("unknown branch '{0}'")]
  Branch(Id),
  #[error("a publication needs a message")]
  Message,
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
  Human,
  Agent,
}

impl ToSql for Actor {
  fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
    Ok(ToSqlOutput::from(match self {
      Self::Agent => "agent",
      Self::Human => "human",
    }))
  }
}

impl FromSql for Actor {
  fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
    match value.as_str()? {
      "agent" => Ok(Self::Agent),
      "human" => Ok(Self::Human),
      _ => Err(FromSqlError::InvalidType),
    }
  }
}
