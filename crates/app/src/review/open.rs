//! A private client may select an existing project inside the local workspace.
//! Selection never grants access to a new media directory through the socket.
use super::Review;
use crate::{control::OpenWorking, workspace::Document};
use anyhow::{Context as _, Result, ensure};
use gpui::Context;
use std::path::Path;
use uuid::Uuid;

impl OpenWorking {
  fn document(&self, workspace: &Path) -> Result<Document> {
    // All three names are single IDs. Never resolve an absolute path, a
    // relative traversal or a symlink supplied by a remote request.
    let root = workspace
      .parent()
      .context("Missing local workspace")?
      .join(self.folder.as_str());
    let project = root.join(format!("{}.review", self.project));
    let working = root.join(format!("{}.changes", self.working));
    ensure!(
      root.symlink_metadata()?.is_dir()
        && project.symlink_metadata()?.is_file()
        && working.symlink_metadata()?.is_file(),
      "Choose regular project and working files in a local project folder"
    );
    let doc = Document::open(&working, Some(&project), Some(&root), None)?;
    ensure!(
      doc.session.working.as_ref() == Some(&working)
        && doc.session.project.as_ref() == Some(&project)
        && doc.session.media_root.as_ref() == Some(&root)
        && doc.model.info.is_some(),
      "Project or working file moved during open"
    );
    ensure!(
      doc.model.status.token == self.target,
      "Target working file changed"
    );
    Ok(doc)
  }
}

impl Review {
  pub(super) fn ready_to_leave(&self) -> Result<()> {
    ensure!(
      !self.opening
        && !self.versions.busy()
        && !self.comments.busy()
        && !self.proxies.busy()
        && !self.files.editing()
        && !self.files.has_imports()
        && self.folders.progress().is_none()
        && !self.versions.movie.busy()
        && self.drag.is_none(),
      "A viewer operation is in progress"
    );
    Ok(())
  }

  fn can_switch(&self, token: Uuid) -> Result<()> {
    self.ready_to_leave()?;
    ensure!(
      !self.transport.playing() && !self.comments.composing(),
      "Pause playback and finish any comment before switching"
    );
    ensure!(
      self.model.status.token == token && self.work.status()?.token == token,
      "The working file changed"
    );
    Ok(())
  }

  pub(super) fn open_working(
    &mut self,
    request: OpenWorking,
    cx: &mut Context<Self>,
  ) -> Result<()> {
    self.can_switch(request.token)?;
    let path = self
      .workspace
      .clone()
      .context("Open a local workspace first")?;
    ensure!(
      request.token != request.target,
      "Already viewing this working file"
    );
    self.opening = true;
    self.error = None;
    cx.notify();
    let token = request.token;
    let target = request.target;
    cx.spawn(async move |view, cx| {
      let result = cx
        .background_executor()
        .spawn(async move { request.document(&path) })
        .await;
      let _ = view.update(cx, |v, cx| {
        v.opening = false;
        let opened = result.and_then(|doc| {
          v.can_switch(token)?;
          ensure!(
            doc.work.status()?.token == target,
            "Target working file changed"
          );
          v.switch_document(doc)
        });
        if let Err(err) = opened {
          v.error = Some(format!("Could not open working file · {err:#}"));
        }
        cx.notify();
      });
    })
    .detach();
    Ok(())
  }
}
