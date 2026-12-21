//! Per-machine directory mappings. Opening a project never reads a sidecar
//! from the media folder. The host chooses a trusted settings directory.
use crate::{Error, Result, Session};
use anyhow::{Context, ensure};
use review_core::{Id, Object, Project};
use review_media::{LinkState, MediaRoot};
use serde::{Deserialize, Serialize};
use std::{
  collections::BTreeMap,
  fs::{self, File},
  os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
  path::{Path, PathBuf},
};
use uuid::Uuid;

pub fn default_locations() -> PathBuf {
  std::env::home_dir()
    .expect("a home directory is required for private folder settings")
    .join("Library")
    .join("Application Support")
    .join("Clip Review V2")
    .join("Folders")
}

#[derive(Clone, Debug)]
pub struct FolderStore {
  dir: PathBuf,
  project: Uuid,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Folders {
  project: Uuid,
  pub generation: Uuid,
  paths: BTreeMap<Id, PathBuf>,
}

mod checks;
pub use checks::{FolderCheck, FolderFiles, FolderSummary};

impl FolderStore {
  pub fn new(dir: PathBuf, project: Uuid) -> Self {
    Self { dir, project }
  }
  fn path(&self) -> PathBuf {
    self.dir.join(format!("{}.json", self.project))
  }

  pub fn load(&self) -> anyhow::Result<Folders> {
    let path = self.path();
    let attrs = match path.symlink_metadata() {
      Ok(attrs) => attrs,
      Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
        return Ok(Folders {
          project: self.project,
          generation: Uuid::nil(),
          paths: BTreeMap::new(),
        });
      }
      Err(e) => return Err(e.into()),
    };
    self.check_dir()?;
    ensure!(
      attrs.file_type().is_file()
        && attrs.uid() == rustix::process::geteuid().as_raw()
        && attrs.mode() & 0o077 == 0
        && attrs.len() <= 1024 * 1024,
      "invalid local folder settings file"
    );
    let saved: Folders = serde_json::from_slice(&fs::read(&path)?)?;
    ensure!(
      saved.project == self.project
        && saved
          .paths
          .values()
          .all(|p| p.is_absolute() && p.parent().is_some()),
      "invalid project folder mapping"
    );
    Ok(saved)
  }

  fn check_dir(&self) -> anyhow::Result<()> {
    let meta = self.dir.symlink_metadata()?;
    ensure!(
      meta.is_dir()
        && meta.mode() & 0o077 == 0
        && meta.uid() == rustix::process::geteuid().as_raw(),
      "folder settings need a private directory owned by the current user"
    );
    Ok(())
  }

  fn lockfile(&self) -> anyhow::Result<File> {
    fs::DirBuilder::new()
      .recursive(true)
      .mode(0o700)
      .create(&self.dir)?;
    self.check_dir()?;
    let lock = File::options()
      .write(true)
      .create(true)
      .truncate(false)
      .mode(0o600)
      .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
      .open(self.path().with_extension("lock"))?;
    Ok(lock)
  }

  /// Keep the mapping stable only across the final database write. Decoding
  /// and full-file verification may be slow and must not block a reconnect.
  pub(crate) fn guard(&self, expected: Uuid) -> anyhow::Result<File> {
    let lock = self.lockfile()?;
    lock.lock_shared()?;
    ensure!(
      self.load()?.generation == expected,
      "Folder locations changed. Refresh the selection."
    );
    Ok(lock)
  }

  fn change(&self, id: &Id, path: Option<PathBuf>, expected: Uuid) -> anyhow::Result<Folders> {
    let lock = self.lockfile()?;
    lock.lock()?;
    let mut saved = self.load()?;
    ensure!(
      saved.generation == expected,
      "folder locations changed. Check the folder again"
    );
    if let Some(path) = path {
      ensure!(
        saved.paths.iter().all(|(k, p)| k == id || *p != path),
        "already connected under a different folder ID"
      );
      if saved.paths.get(id) == Some(&path) {
        return Ok(saved);
      }
      saved.paths.insert(id.clone(), path);
    } else {
      ensure!(saved.paths.remove(id).is_some(), "folder is not connected");
    }
    saved.generation = Uuid::new_v4();
    let mut temp = tempfile::NamedTempFile::new_in(&self.dir)?;
    serde_json::to_writer(&mut temp, &saved)?;
    ensure!(
      temp.as_file().metadata()?.len() <= 1024 * 1024,
      "too many local folder mappings"
    );
    temp.as_file().sync_all()?;
    temp.persist(self.path())?;
    File::open(&self.dir)?.sync_all()?;
    Ok(saved)
  }
}

impl Folders {
  pub fn directory(&self, id: &Id) -> Option<&Path> {
    self.paths.get(id).map(PathBuf::as_path)
  }
  pub fn bind(&self, root: MediaRoot) -> MediaRoot {
    root.with_folders(self.paths.clone())
  }

  pub fn identify(&self, path: &Path) -> Option<Id> {
    self
      .paths
      .iter()
      .find(|(_, p)| p.as_path() == path)
      .map(|(id, _)| id.clone())
  }
  pub fn new_id() -> Id {
    let uuid = Uuid::new_v4().simple().to_string();
    format!("card-{}", &uuid[..12]).parse().unwrap()
  }
}

impl Session {
  pub fn folder_store(&self, project: Uuid) -> FolderStore {
    FolderStore::new(
      self.locations.clone().unwrap_or_else(default_locations),
      project,
    )
  }

  pub(crate) fn folder_reference(
    &self,
    reference: Option<&crate::Origin>,
  ) -> Result<Option<Project>> {
    let Some(reference) = reference else {
      return Ok(None);
    };
    let version = self.read_version(reference)?;
    if version.project_id != self.work()?.status()?.project {
      return Err(review_store::Error::Unrelated.into());
    }
    Ok(Some(version.project))
  }

  pub fn check_folder(&self, token: Uuid, folder: &Id, directory: &Path) -> Result<FolderCheck> {
    self.check_folder_with(token, folder, directory, None)
  }

  pub fn check_folder_with(
    &self,
    token: Uuid,
    folder: &Id,
    directory: &Path,
    reference: Option<&Project>,
  ) -> Result<FolderCheck> {
    let state = self.checked(token)?;
    let known = self.folder_store(state.status.project).load()?;
    let target = MediaRoot::new(directory)?;
    Ok(known.check(token, folder, &target, &state.project, reference))
  }

  pub fn connect_folder(
    &self,
    token: Uuid,
    folder: &Id,
    generation: Uuid,
    directory: &Path,
    allow_missing: bool,
  ) -> Result<Folders> {
    self.connect_folder_with(token, folder, generation, directory, allow_missing, None)
  }

  pub fn connect_folder_with(
    &self,
    token: Uuid,
    folder: &Id,
    generation: Uuid,
    directory: &Path,
    allow_missing: bool,
    reference: Option<&Project>,
  ) -> Result<Folders> {
    let directory = directory.canonicalize()?;
    if directory.parent().is_none() {
      return Err(Error::Invalid(
        "select a media folder, not the filesystem root",
      ));
    }
    let check = self.check_folder_with(token, folder, &directory, reference)?;
    if check.assigned_to.is_some() {
      return Err(Error::Invalid(
        "directory already connected to another source folder",
      ));
    }
    if !check.eligible(allow_missing) {
      return Err(Error::Invalid(
        "folder contains missing, unverified or different originals. Inspect the folder check first",
      ));
    }
    let state = self.checked(token)?;
    Ok(
      self
        .folder_store(state.status.project)
        .change(folder, Some(directory), generation)?,
    )
  }

  pub fn disconnect_folder(&self, token: Uuid, folder: &Id, generation: Uuid) -> Result<Folders> {
    let state = self.checked(token)?;
    Ok(
      self
        .folder_store(state.status.project)
        .change(folder, None, generation)?,
    )
  }

  pub(crate) fn folder_argument(&self) -> Result<&Path> {
    Ok(
      self
        .source_folder
        .as_deref()
        .context("use --source-folder on a direct call to choose a local directory")?,
    )
  }
}
