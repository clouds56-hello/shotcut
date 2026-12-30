//! The picker or a locally entered network address grants a folder. The application asks
//! before remembering that folder or changing which originals it supplies.
use crate::{media_files::Group, model::Model, review::Review};
use anyhow::{Context as _, Result, ensure};
use gpui::Context;
use review_agent::{FolderCheck, FolderSummary, Folders, Session};
use review_core::{Id, Project};
use serde_json::{Value, json};
use std::{
  path::PathBuf,
  sync::{
    Arc,
    mpsc::{self, Receiver, TryRecvError},
  },
  thread,
};
use uuid::Uuid;

pub struct Proposal {
  pub directory: PathBuf,
  pub files: Vec<String>,
  pub check: FolderCheck,
  pub reconnect: bool,
  pub reference: Option<Arc<Project>>,
}

#[cfg(windows)]
pub struct NetworkAddress {
  pub folder: Option<Id>,
  pub input: gpui::Entity<crate::ui::field::Field>,
  pub copied: bool,
}

pub struct Browse {
  pub folder: Option<Id>,
  pub files: Vec<String>,
  pub group: Group,
}

pub enum Change {
  Confirm(Proposal),
  Browse(Browse),
  Saved {
    prior: Uuid,
    locations: Folders,
    browse: Option<Browse>,
  },
}

struct Job {
  // Only the panel owns this token. Dropping a pending check lets the
  // worker leave at the next member or verification range.
  _owner: Arc<()>,
  label: &'static str,
  result: Receiver<Result<Change>>,
}

pub struct Panel {
  pub open: bool,
  #[cfg(windows)]
  pub address: Option<NetworkAddress>,
  pub locations: Folders,
  pub rows: Vec<FolderSummary>,
  reference: Option<Arc<Project>>,
  pub proposal: Option<Proposal>,
  pub forget: Option<Id>,
  pub error: Option<String>,
  pub settings_error: Option<String>,
  picking: bool,
  job: Option<Job>,
}

impl Panel {
  pub fn new(locations: Folders, project: &Project) -> Self {
    let mut panel = Self {
      open: false,
      #[cfg(windows)]
      address: None,
      rows: vec![],
      reference: None,
      locations,
      proposal: None,
      forget: None,
      error: None,
      settings_error: None,
      picking: false,
      job: None,
    };
    panel.refresh(project);
    panel
  }

  pub fn refresh(&mut self, project: &Project) {
    let mut rows = self
      .locations
      .summary_with(project, self.reference.as_deref());
    rows.sort_by_cached_key(|row| self.name(&row.id).to_lowercase());
    self.rows = rows;
  }

  fn matches(&self, reference: Option<&Arc<Project>>) -> bool {
    match (&self.reference, reference) {
      (Some(a), Some(b)) => Arc::ptr_eq(a, b),
      (None, None) => true,
      _ => false,
    }
  }

  pub fn matches_proposal(&self, p: &Proposal) -> bool {
    !p.reconnect || self.matches(p.reference.as_ref())
  }

  /// Generated image comparisons use the same original inputs. A
  /// candidate file is provisional and cannot authorize a replacement.
  pub fn follow_comparison(&mut self, m: &Model) -> bool {
    let next = m
      .reference
      .as_ref()
      .filter(|r| !r.source.is_preview())
      .map(|r| &r.project);
    if self.matches(next) {
      return false;
    }
    self.reference = next.cloned();
    self.refresh(&m.project);
    if self.proposal.as_ref().is_some_and(|p| p.reconnect) || self.forget.is_some() {
      self.reset();
      self.error = Some("The comparison changed. Check the folder again.".into());
    }
    true
  }

  pub fn status(&self) -> Value {
    json!({
      "open": self.open, "generation":self.locations.generation, "folders":self.rows,
      "progress":self.progress(), "check":self.proposal.as_ref().map(|p|&p.check),
      "selected":self.proposal.as_ref().map(|p|p.files.len()), "forget":self.forget,
      "error": self.error.as_ref().or(self.settings_error.as_ref())
    })
  }

  pub fn progress(&self) -> Option<&'static str> {
    self
      .job
      .as_ref()
      .map(|j| j.label)
      .or(self.picking.then_some("Choosing a folder…"))
  }

  pub fn name(&self, id: &Id) -> String {
    self
      .locations
      .directory(id)
      .and_then(review_media::folder_name)
      .map_or_else(|| id.to_string(), |s| s.to_string_lossy().into_owned())
  }

  pub fn reset(&mut self) {
    #[cfg(windows)]
    {
      self.address = None;
    }
    self.proposal = None;
    self.forget = None;
    self.error = None;
  }

  fn start(
    &mut self,
    label: &'static str,
    work: impl FnOnce(&dyn Fn() -> bool) -> Result<Change> + Send + 'static,
  ) -> Result<()> {
    ensure!(
      self.progress().is_none(),
      "Finish the current folder operation first"
    );
    let (send, result) = mpsc::sync_channel(1);
    let owner = Arc::new(());
    let panel = Arc::downgrade(&owner);
    thread::Builder::new()
      .name("review-locations".into())
      .spawn(move || {
        let _ = send.send(work(&|| panel.strong_count() != 0));
      })?;
    self.reset();
    self.job = Some(Job {
      label,
      result,
      _owner: owner,
    });
    Ok(())
  }

  pub fn poll(&mut self) -> Option<Result<Change>> {
    let job = self.job.as_ref()?;
    let result = match job.result.try_recv() {
      Err(TryRecvError::Empty) => return None,
      Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("Folder operation interrupted")),
      Ok(result) => result,
    };
    self.job = None;
    Some(result)
  }

  pub fn check(
    &mut self,
    session: Session,
    token: Uuid,
    folder: Option<Id>,
    paths: Vec<PathBuf>,
  ) -> Result<()> {
    self.check_selection(session, token, folder, move |reconnect| {
      chosen_folder(&paths, reconnect)
    })
  }

  #[cfg(windows)]
  pub fn cancel_network(&mut self) {
    if self.address.is_some() {
      // This read-only job cannot change a mapping. Ignore a late result
      // if the panel has already been dismissed.
      self.job = None;
      self.reset();
    }
  }

  #[cfg(windows)]
  pub fn check_network(&mut self, session: Session, token: Uuid, location: PathBuf) -> Result<()> {
    let address = self
      .address
      .take()
      .context("Enter the network address again")?;
    let result = self.check_selection(session, token, address.folder.clone(), move |_| {
      if let Some(address) = review_media::RemoteAddress::from_host(&location)? {
        // The common check opens the grant on this worker. Do not sign in
        // twice or turn a private URI into an operating system path.
        return Ok((address.as_str().into(), vec![]));
      }
      let root = review_media::MediaRoot::new(location)
        .context("Cannot open this SMB folder. Check the address and Windows sign-in.")?;
      let folder = root.primary();
      ensure!(
        review_media::allowed_source_folder(folder),
        "Choose a named share or a subfolder"
      );
      Ok((folder.to_owned(), vec![]))
    });
    // Keep the entered location local while checking so a failed address can be corrected.
    self.address = Some(address);
    result
  }

  fn check_selection(
    &mut self,
    session: Session,
    token: Uuid,
    folder: Option<Id>,
    select: impl FnOnce(bool) -> Result<(PathBuf, Vec<String>)> + Send + 'static,
  ) -> Result<()> {
    let known = self.locations.clone();
    let reference = self.reference.clone();
    self.open = true;
    self.start("Checking originals…", move |current| {
      let (directory, files) = select(folder.is_some())?;
      let mut folder = folder;
      if folder.is_none() {
        let primary = session
          .media_root
          .as_deref()
          .is_some_and(|root| root == directory);
        let mapped = known.identify(&directory);
        // Entering a saved service address can mean the account was
        // changed. Offer a verified reconnect on the same folder ID.
        if mapped.is_some() && review_media::RemoteAddress::from_host(&directory)?.is_some() {
          folder = mapped;
        } else if primary || mapped.is_some() {
          return Ok(Change::Browse(Browse {
            folder: mapped,
            files,
            group: Group::New,
          }));
        }
      }
      let reconnect = folder.is_some();
      let reference = reference.filter(|_| reconnect);
      let id = folder.unwrap_or_else(Folders::new_id);
      let check =
        session.check_folder_while(token, &id, &directory, reference.as_deref(), current)?;
      ensure!(
        check.generation == known.generation,
        "Folders changed. Choose the folder again."
      );
      Ok(Change::Confirm(Proposal {
        directory,
        files,
        check,
        reconnect,
        reference,
      }))
    })
  }

  pub fn connect(&mut self, session: Session, allow_missing: bool) -> Result<()> {
    let p = self.proposal.take().context("Choose a folder first")?;
    ensure!(
      self.matches_proposal(&p) && p.check.eligible(allow_missing),
      "Choose a folder with matching originals"
    );
    self.start("Connecting folder…", move |_| {
      let prior = p.check.generation;
      let locations = session.connect_folder_with(
        p.check.token,
        &p.check.folder,
        prior,
        &p.directory,
        allow_missing,
        p.reference.as_deref(),
      )?;
      let group = if !p.check.working.problems.is_empty() {
        Group::Issues
      } else if p.reconnect && p.check.working.verified > 0 {
        Group::Linked
      } else {
        Group::New
      };
      // A directory only used by A has no linked working files. Keep the
      // folder list visible and leave the parked browser intact.
      let only_a = p.check.reference_only.is_some()
        && p.check.working.verified == 0
        && p.check.working.problems.is_empty();
      let browse = (!only_a).then_some(Browse {
        folder: Some(p.check.folder),
        files: p.files,
        group,
      });
      Ok(Change::Saved {
        prior,
        locations,
        browse,
      })
    })
  }

  pub fn disconnect(&mut self, session: Session, token: Uuid) -> Result<()> {
    let id = self.forget.take().context("Choose a folder first")?;
    let prior = self.locations.generation;
    self.start("Disconnecting folder…", move |_| {
      let locations = session.disconnect_folder(token, &id, prior)?;
      Ok(Change::Saved {
        prior,
        locations,
        browse: None,
      })
    })
  }
}

/// Never infer a wider common ancestor from several selections.
fn chosen_folder(paths: &[PathBuf], reconnect: bool) -> Result<(PathBuf, Vec<String>)> {
  let first = paths.first().context("Choose files or a folder")?;
  let mut files = Vec::new();
  let directory = if paths.len() == 1 && first.is_dir() {
    first.canonicalize()?
  } else {
    ensure!(!reconnect, "Choose one replacement folder");
    let parent = first
      .parent()
      .context("Choose files in one folder")?
      .canonicalize()?;
    for file in paths {
      ensure!(
        file.symlink_metadata()?.is_file() && file.canonicalize()?.parent() == Some(&parent),
        "Choose one folder or files in the same folder"
      );
      let name = file
        .file_name()
        .and_then(|s| s.to_str())
        .context("File name is not valid UTF-8")?;
      ensure!(
        !name.starts_with('.') && review_media::supported_file(file),
        "Choose supported media files or one folder"
      );
      files.push(name.to_owned());
    }
    parent
  };
  ensure!(
    review_media::allowed_source_folder(&directory),
    "Choose a media folder or a named share"
  );
  Ok((directory, files))
}

impl Review {
  pub fn choose_folder(&mut self, folder: Option<Id>, cx: &mut Context<Self>) {
    self.choose_media(folder, true, cx);
  }

  pub fn choose_media(&mut self, folder: Option<Id>, directories: bool, cx: &mut Context<Self>) {
    if self.offscreen || self.folders.progress().is_some() || self.files.editing() {
      return;
    }
    let reconnect = folder.is_some();
    let document = self.model.status.id;
    // The native Windows dialog cannot pick files and folders together.
    let files = !reconnect && (!cfg!(windows) || !directories);
    let pick = cx.prompt_for_paths(gpui::PathPromptOptions {
      files,
      directories,
      multiple: files,
      prompt: Some(
        if reconnect {
          "Check replacement folder"
        } else if !files {
          "Choose media folder"
        } else {
          "Choose media"
        }
        .into(),
      ),
    });
    self.folders.picking = true;
    cx.notify();
    cx.spawn(async move |view, cx| {
      let result = pick.await;
      let _ = view.update(cx, |v, cx| {
        if v.model.status.id != document {
          return;
        }
        v.folders.picking = false;
        let result = match result {
          Ok(Ok(Some(paths))) if !paths.is_empty() => v.active_session().and_then(|session| {
            v.folders
              .check(session, v.model.status.token, folder, paths)
          }),
          Ok(Err(e)) => Err(e),
          _ => Ok(()),
        };
        if let Err(e) = result {
          v.folders.open = true;
          v.folders.error = Some(e.to_string());
        }
        cx.notify();
      });
    })
    .detach();
  }
}
