//! JSON control protocol shared by the standalone CLI and the native application.
#![deny(unsafe_code)]

use review_core::{Edit, Id, Project, Time};
use review_store::{Actor, History, WorkingCopy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use uuid::Uuid;

mod media;
mod response;
pub use media::{ImportItem, Origin};
#[cfg(target_os = "macos")]
pub mod transport;
pub use response::{Error, Response};

pub const MAX_REQUEST: usize = 16 * 1024 * 1024;
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
  ScanMedia {},
  FindSources {
    query: String,
    revision: Option<Uuid>,
  },
  MediaReport {
    revision: Option<Uuid>,
  },
  InspectMedia {
    path: String,
    #[serde(default)]
    full: bool,
  },
  Import {
    token: Uuid,
    items: Vec<ImportItem>,
    #[serde(default)]
    full: bool,
  },
  VerifyMedia {
    id: Id,
    revision: Option<Uuid>,
    path: Option<String>,
    #[serde(default)]
    full: bool,
  },
  Relink {
    token: Uuid,
    id: Id,
    path: String,
    #[serde(default)]
    full: bool,
  },
  RenderFrame {
    sequence: Id,
    at: Time,
    from: Origin,
  },
  Export {
    sequence: Id,
    from: Origin,
    #[serde(default)]
    hardware: bool,
  },
  Init {},
  History {},
  Checkout {
    revision: Uuid,
  },
  Checkpoint {
    name: Id,
    revision: Uuid,
  },
  Branch {
    name: Id,
    revision: Uuid,
  },
  Status {},
  State {
    revision: Option<Uuid>,
  },
  Events {
    #[serde(default)]
    after: i64,
  },
  Object {
    id: Id,
    revision: Option<Uuid>,
  },
  Uses {
    id: Id,
    revision: Option<Uuid>,
  },
  Occurrences {
    id: Id,
    revision: Option<Uuid>,
  },
  Cuts {
    sequence: Id,
    revision: Option<Uuid>,
  },
  Frame {
    sequence: Id,
    at: Time,
    revision: Option<Uuid>,
  },
  Picture {
    shot: Id,
    at: Time,
    revision: Option<Uuid>,
  },
  Diff {
    revision: Option<Uuid>,
  },
  Apply {
    token: Uuid,
    edits: Vec<Edit>,
  },
  Undo {
    token: Uuid,
  },
  Redo {
    token: Uuid,
  },
  Restore {
    token: Uuid,
    revision: Uuid,
    objects: Vec<Id>,
  },
  Publish {
    token: Uuid,
    branch: Id,
    message: String,
  },
}

/// Paths are supplied by the process that opens the editor. A request sent
/// through a socket cannot redirect an edit to another document.
#[derive(Clone, Debug, Default)]
pub struct Session {
  pub project: Option<PathBuf>,
  pub working: Option<PathBuf>,
  pub media_root: Option<PathBuf>,
  pub output: Option<PathBuf>,
}

impl Session {
  fn project_path(&self) -> Result<&Path> {
    self.project.as_deref().ok_or(Error::Path("--project"))
  }

  fn working_path(&self) -> Result<&Path> {
    self.working.as_deref().ok_or(Error::Path("--working"))
  }

  fn history(&self) -> Result<History> {
    Ok(History::open(self.project_path()?)?)
  }
  fn work(&self) -> Result<WorkingCopy> {
    Ok(WorkingCopy::open(self.working_path()?)?)
  }

  pub fn snapshot(&self, revision: Option<Uuid>) -> Result<Project> {
    Ok(match revision {
      Some(at) => self.history()?.revision(at)?,
      None => self.work()?.state()?.project,
    })
  }

  pub fn respond(&self, bytes: &[u8]) -> Response {
    let data = self.parse(bytes).and_then(|request| self.execute(request));
    Response::from(data)
  }

  pub fn parse(&self, bytes: &[u8]) -> Result<Request> {
    if bytes.len() > MAX_REQUEST {
      return Err(Error::TooLarge);
    }
    serde_json::from_slice(bytes).map_err(Error::Request)
  }

  pub fn execute(&self, request: Request) -> Result<Value> {
    use Request::*;
    let actor = Actor::Agent;
    match request {
      FindSources { query, revision } => {
        let (from, project) = self.versioned(revision)?;
        let index = review_core::SourceIndex::new(&project);
        let terms = review_core::SearchTerms::new(&query);
        Ok(json!({"from":from, "items":index.find(&terms).collect::<Vec<_>>() }))
      }
      ScanMedia {} => value(self.root()?.scan()?),
      MediaReport { revision } => self.media_report(revision),
      InspectMedia { path, full } => value(self.root()?.import(&path, full)?),
      Import { token, items, full } => value(self.import_media(actor, token, &items, full)?),
      VerifyMedia {
        id,
        path,
        full,
        revision,
      } => self.verify(&id, path, full, revision),
      Relink {
        token,
        id,
        path,
        full,
      } => value(self.relink_media(actor, token, &id, path, full)?),
      RenderFrame { sequence, at, from } => self.output(&sequence, from, Some(at), false),
      Export {
        sequence,
        from,
        hardware,
      } => self.output(&sequence, from, None, hardware),
      Init {} => value(review_store::History::create_as(self.project_path()?, actor)?.info()?),
      History {} => value(self.history()?.info()?),
      Checkout { revision } => value(
        self
          .history()?
          .checkout(revision, self.working_path()?)?
          .status()?,
      ),
      Checkpoint { name, revision } => {
        self.history()?.checkpoint(&name, revision)?;
        Ok(json!({"name":name,"revision":revision}))
      }
      Branch { name, revision } => {
        self.history()?.branch(&name, revision)?;
        Ok(json!({"name":name,"revision":revision}))
      }
      Status {} => value(self.work()?.status()?),
      State { revision: None } => value(self.work()?.state()?),
      State { revision: Some(at) } => {
        Ok(json!({"revision":at,"project":self.history()?.revision(at)?}))
      }
      Events { after } => value(self.work()?.events(after)?),
      Object { id, revision } => value(self.snapshot(revision)?.get(&id)?),
      Uses { id, revision } => {
        let state = self.snapshot(revision)?;
        state.get(&id)?;
        value(state.users(&id))
      }
      Occurrences { id, revision } => value(self.snapshot(revision)?.occurrences(&id)?),
      Cuts { sequence, revision } => value(self.snapshot(revision)?.cuts(&sequence)?),
      Frame {
        sequence,
        at,
        revision,
      } => value(self.snapshot(revision)?.frame(&sequence, at)?),
      Picture { shot, at, revision } => value(self.snapshot(revision)?.picture(&shot, at)?),
      Diff { revision: None } => value(self.work()?.changes()?),
      Diff { revision: Some(at) } => value(self.work()?.history_diff(&self.history()?, at)?),
      Apply { token, edits } => value(self.work()?.apply(token, actor, &edits)?.status),
      Undo { token } => value(self.work()?.undo(token, actor)?.status),
      Redo { token } => value(self.work()?.redo(token, actor)?.status),
      Restore {
        token,
        revision,
        objects,
      } => value(
        self
          .work()?
          .restore(token, actor, &self.history()?, revision, &objects)?
          .status,
      ),
      Publish {
        token,
        branch,
        message,
      } => value(
        self
          .work()?
          .publish(token, &self.history()?, &branch, actor, &message)?
          .status,
      ),
    }
  }
}

fn value(data: impl Serialize) -> Result<Value> {
  Ok(serde_json::to_value(data)?)
}
