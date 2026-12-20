use crate::{Error, Result, Session};
use review_core::{Edit, Id, Media, Object, Project, Time};
use review_media::{Engine, MediaRoot, export, save_png};
use review_store::{Actor, Snapshot, Status};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportItem {
  pub id: Id,
  pub name: String,
  pub path: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Origin {
  Working { token: Uuid },
  Revision { revision: Uuid },
}

fn source<'a>(project: &'a Project, id: &Id) -> Result<&'a Media> {
  match &project.get(id)?.object {
    Object::Media(media) => Ok(media),
    _ => Err(Error::Invalid("expected a media ID")),
  }
}

impl Session {
  pub(crate) fn root(&self) -> Result<MediaRoot> {
    Ok(MediaRoot::new(
      self
        .media_root
        .as_deref()
        .ok_or(Error::Path("--media-root"))?,
    )?)
  }

  fn checked(&self, token: Uuid) -> Result<Snapshot> {
    let state = self.work()?.state()?;
    if state.status.token != token {
      return Err(
        review_store::Error::Stale {
          current: state.status.token,
        }
        .into(),
      );
    }
    Ok(state)
  }

  pub(crate) fn versioned(&self, revision: Option<Uuid>) -> Result<(Origin, Project)> {
    Ok(match revision {
      Some(revision) => (
        Origin::Revision { revision },
        self.history()?.revision(revision)?,
      ),
      None => {
        let snapshot = self.work()?.state()?;
        (
          Origin::Working {
            token: snapshot.status.token,
          },
          snapshot.project,
        )
      }
    })
  }

  pub(crate) fn media_report(&self, revision: Option<Uuid>) -> Result<Value> {
    let (from, project) = self.versioned(revision)?;
    Ok(json!({"from": from, "report": self.root()?.report(&project)?}))
  }

  /// The local caller supplies the actor. Wire requests always use Agent.
  pub fn import_media(
    &self,
    actor: Actor,
    token: Uuid,
    items: &[ImportItem],
    full: bool,
  ) -> Result<Status> {
    self.checked(token)?;
    let root = self.root()?;
    let mut batch = Vec::with_capacity(items.len());
    for item in items {
      batch.push(Edit::Create {
        id: item.id.clone(),
        name: item.name.clone(),
        object: Object::Media(
          root
            .import(&item.path, full)
            .map_err(|err| err.context(format!("Could not import '{}'", item.path)))?,
        ),
      });
    }
    Ok(self.work()?.apply(token, actor, &batch)?.status)
  }

  pub(crate) fn verify(
    &self,
    id: &Id,
    path: Option<String>,
    full: bool,
    revision: Option<Uuid>,
  ) -> Result<Value> {
    let state = self.snapshot(revision)?;
    let input = source(&state, id)?;
    let path = path.as_deref().unwrap_or(&input.path);
    self.root()?.verify(input, path, full)?;
    Ok(json!({"id":id,"path":path,"match":if full{"full"}else{"sample"}}))
  }

  pub fn relink_media(
    &self,
    actor: Actor,
    token: Uuid,
    id: &Id,
    path: String,
    full: bool,
  ) -> Result<Status> {
    let state = self.checked(token)?;
    let mut input = source(&state.project, id)?.clone();
    self.root()?.verify(&input, &path, full)?;
    input.path = path;
    let batch = [Edit::Replace {
      id: id.clone(),
      object: Object::Media(input),
    }];
    Ok(self.work()?.apply(token, actor, &batch)?.status)
  }

  pub(crate) fn output(
    &self,
    sequence: &Id,
    from: Origin,
    at: Option<Time>,
    hardware: bool,
  ) -> Result<Value> {
    let target = self.output.as_deref().ok_or(Error::Path("--output"))?;
    let ext = if at.is_some() { "png" } else { "mp4" };
    if !target
      .extension()
      .and_then(|v| v.to_str())
      .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    {
      return Err(Error::Invalid(
        "use .png for render_frame or .mp4 for export",
      ));
    }
    let (project, revision) = match from {
      Origin::Working { token } => {
        let state = self.checked(token)?;
        (state.project, state.status.base)
      }
      Origin::Revision { revision } => (self.history()?.revision(revision)?, revision),
    };
    let root = self.root()?;
    let result = if let Some(at) = at {
      let pixels = Engine::new(root)?.pixels(&project, sequence, at)?;
      save_png(&pixels, target)?;
      json!({"at":at,"size":pixels.size})
    } else {
      let movie = export(root, &project, sequence, target, hardware)?;
      json!({"frames":movie.frames,"samples":movie.samples,"duration":movie.duration,"size":movie.size})
    };
    Ok(json!({"from":from,"base":revision,"sequence":sequence,"output":result}))
  }
}
