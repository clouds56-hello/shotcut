use super::*;
use review_storage::{Address, FileSystem};

/// A grant lives on the host. The project selects a grant by ID and can
/// only supply member names within it.
#[derive(Clone)]
pub struct MediaRoot {
  primary: PathBuf,
  drive: FileSystem,
  folders: std::sync::Arc<BTreeMap<Id, FileSystem>>,
  labels: std::sync::Arc<BTreeMap<Id, String>>,
  selected: Option<Id>,
}

impl MediaRoot {
  pub fn new(root: impl AsRef<Path>) -> Result<Self> {
    Self::new_while(root, || true)
  }

  pub fn new_while(root: impl AsRef<Path>, current: impl Fn() -> bool) -> Result<Self> {
    ensure!(current(), "folder check cancelled");
    if let Some(address) = Address::from_host(root.as_ref())? {
      let grant = Self::remote(address);
      grant.drive.check_blocking_while(current)?;
      return Ok(grant);
    }
    let root = crate::location::folder(root.as_ref())?.canonicalize()?;
    ensure!(root.is_dir(), "media root must be a directory");
    Ok(Self::new_grant(root.clone(), FileSystem::native(root)))
  }

  fn remote(address: Address) -> Self {
    Self::new_grant(address.as_str().into(), FileSystem::remote(address))
  }

  fn new_grant(primary: PathBuf, drive: FileSystem) -> Self {
    Self {
      primary,
      drive,
      folders: Default::default(),
      labels: Default::default(),
      selected: None,
    }
  }

  /// Saved mappings can be offline. Merely restoring a service address
  /// must not log in or wait for a network connection.
  pub fn configured(root: impl AsRef<Path>) -> Result<Self> {
    if let Some(address) = Address::from_host(root.as_ref())? {
      return Ok(Self::remote(address));
    }
    let path = crate::location::folder(root.as_ref())?;
    let dir = match path.canonicalize() {
      Ok(dir) => {
        ensure!(dir.is_dir(), "media root must be a directory");
        dir
      }
      Err(e) if crate::location::missing(&e) => std::path::absolute(path)?,
      Err(e) => return Err(e.into()),
    };
    Ok(Self::new_grant(dir.clone(), FileSystem::native(dir)))
  }

  /// Private host configuration only. This can be a service URI.
  pub fn primary(&self) -> &Path {
    &self.primary
  }

  pub fn folder_label(&self, folder: &Id) -> Option<&str> {
    self.labels.get(folder).map(String::as_str)
  }

  /// A disconnected folder ID must never fall back to another card
  /// containing a file with the same name.
  pub fn with_folders(self, folders: BTreeMap<Id, PathBuf>) -> Self {
    self.update_folders(folders, |_| false)
  }

  /// The host identifies sessions whose account generation survived a
  /// mapping change. A new address always creates a distinct grant.
  pub fn update_folders(
    mut self,
    folders: BTreeMap<Id, PathBuf>,
    unchanged: impl Fn(&Id) -> bool,
  ) -> Self {
    self.labels = std::sync::Arc::new(labels::labels(&self.primary, &folders));
    self.folders = std::sync::Arc::new(
      folders
        .into_iter()
        .filter_map(|(id, path)| {
          let drive = match Address::from_host(&path).ok()? {
            Some(address) => self
              .folders
              .get(&id)
              .filter(|old| unchanged(&id) && old.has_address(&address))
              .cloned()
              .unwrap_or_else(|| FileSystem::remote(address)),
            None => FileSystem::native(path),
          };
          Some((id, drive))
        })
        .collect(),
    );
    self
  }

  /// Planning a cut must never log into a service or resolve a path.
  pub fn has_services(&self) -> bool {
    self.drive.is_remote() || self.folders.values().any(FileSystem::is_remote)
  }

  pub fn on_service(&self, folder: Option<&Id>) -> bool {
    folder.map_or_else(
      || self.drive.is_remote(),
      |id| self.folders.get(id).is_some_and(FileSystem::is_remote),
    )
  }

  pub fn folder_id(&self) -> Option<&Id> {
    self.selected.as_ref()
  }

  pub fn select(&self, folder: Option<&Id>) -> Self {
    Self {
      selected: folder.cloned(),
      ..self.clone()
    }
  }

  pub(super) fn same_mapping(&self, other: &Self) -> bool {
    matches!((self.directory(),other.directory()), (Ok(a),Ok(b)) if a.same_mapping(b))
  }

  fn directory(&self) -> std::io::Result<&FileSystem> {
    match &self.selected {
      Some(id) => self.folders.get(id).ok_or_else(|| {
        std::io::Error::new(
          std::io::ErrorKind::NotFound,
          format!("folder '{id}' is disconnected"),
        )
      }),
      None => Ok(&self.drive),
    }
  }

  /// Only explicitly native consumers may request an OS path. Decoders,
  /// identity checks and scans all use the grant directly.
  pub fn resolve(&self, path: &str) -> Result<PathBuf> {
    let (file, _) = self.resolve_stamped(path)?;
    Ok(
      file
        .local_path()
        .context("No local path for this original")?
        .to_owned(),
    )
  }

  fn member_result<T>(&self, path: &str, result: std::io::Result<T>) -> Result<T> {
    result
      .with_context(|| format!("missing media '{path}'"))
      .map_err(|err| {
        if let Some(folder) = &self.selected
          && err
            .downcast_ref::<std::io::Error>()
            .is_some_and(crate::location::missing)
        {
          err.context(MissingOriginal {
            folder: folder.clone(),
            path: path.to_owned(),
          })
        } else {
          err
        }
      })
  }

  pub(crate) fn resolve_stamped(&self, path: &str) -> Result<(Member, Stamp)> {
    review_storage::member_name(path)?;
    self.member_result(
      path,
      self.directory().and_then(|drive| drive.stat_blocking(path)),
    )
  }

  pub(super) fn accepts(&self, check: &QueuedLookup, name: &str, stamp: Stamp) -> bool {
    self
      .directory()
      .is_ok_and(|drive| check.is_pending_for(drive, name, stamp))
  }

  pub(super) fn start_remote_stat(
    &self,
    path: &str,
    expected: Stamp,
  ) -> Result<Option<QueuedLookup>> {
    self.member_result(
      path,
      self
        .directory()
        .and_then(|drive| drive.start_remote_stat(path, expected)),
    )
  }

  pub(super) fn finish_stat(
    &self,
    path: &str,
    pending: QueuedLookup,
    queued: bool,
  ) -> Result<(Member, Stamp, Option<QueuedLookup>)> {
    // Avoid a second network request for brief waits at the end of decoding.
    let result = if queued && !pending.is_finished() {
      pending.finish_with_successor(std::time::Duration::from_millis(4))
    } else {
      pending
        .finish()
        .map(|(member, stamp)| (member, stamp, None))
    };
    self.member_result(path, result)
  }

  pub fn open_video(&self, path: &str) -> Result<Video> {
    let (file, stamp) = self.resolve_stamped(path)?;
    Video::open_member(&file, stamp)
  }

  pub fn inspect(&self, path: &str) -> Result<MediaKind> {
    let (file, stamp) = self.resolve_stamped(path)?;
    self.inspect_file(path, &file, stamp)
  }

  pub(crate) fn inspect_file(&self, path: &str, file: &Member, stamp: Stamp) -> Result<MediaKind> {
    if crate::is_cube_path(Path::new(path)) {
      let table = crate::cube::Cube::open(file, stamp)?;
      return Ok(MediaKind::Lut3d { cube: table.info });
    }
    if let Ok(format) = image::ImageFormat::from_path(path) {
      let input = file.open_blocking(stamp)?;
      let reader = image::ImageReader::with_format(std::io::BufReader::new(input.cursor()), format);
      if let Ok((width, height)) = reader.into_dimensions() {
        input.check_blocking()?;
        return Ok(MediaKind::Image {
          size: Size { width, height },
        });
      }
    }
    Video::open_member(file, stamp)?.kind()
  }

  pub fn scan(&self) -> Result<Vec<String>> {
    Ok(
      self
        .scan_while(|| true)?
        .into_iter()
        .map(|(path, _)| path)
        .collect(),
    )
  }

  pub(crate) fn scan_while(
    &self,
    current: impl Fn() -> bool,
  ) -> Result<Vec<(String, Option<u64>)>> {
    let drive = self.directory()?;
    let mut pending = vec![String::new()];
    let mut paths = vec![];
    let mut seen = 0;
    while let Some(dir) = pending.pop() {
      ensure!(current(), "media scan cancelled");
      for entry in drive.list_blocking_while(&dir, &current)? {
        ensure!(current(), "media scan cancelled");
        seen += 1;
        ensure!(seen <= 100_000, "select a smaller media root");
        let path = if dir.is_empty() {
          entry.name
        } else {
          format!("{dir}/{}", entry.name)
        };
        review_storage::member_name(&path)?;
        if entry.directory {
          ensure!(
            path.split('/').count() <= 256,
            "select a shallower media root"
          );
          pending.push(path);
        } else if supported_file(Path::new(&path)) {
          paths.push((path, entry.bytes));
        }
      }
    }
    paths.sort();
    Ok(paths)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_disconnected_grant_keeps_its_repair_route_even_if_the_primary_has_that_name() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let name = "001.png";
    std::fs::write(dir.path().join(name), b"another card")?;
    let root = MediaRoot::new(dir.path())?;
    let (_, stamp) = root.resolve_stamped(name)?;
    let folder: Id = "camera".parse().unwrap();
    let removed = root.select(Some(&folder));
    let repair = MissingOriginal {
      folder,
      path: name.into(),
    };
    for error in [
      removed.resolve_stamped(name).err().unwrap(),
      removed.start_remote_stat(name, stamp).err().unwrap(),
    ] {
      assert_eq!(error.downcast_ref::<MissingOriginal>(), Some(&repair));
      assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::NotFound
      );
    }
    for invalid in [removed.resolve("../001.png"), root.resolve("missing.png")] {
      assert!(
        invalid
          .unwrap_err()
          .downcast_ref::<MissingOriginal>()
          .is_none()
      );
    }
    Ok(())
  }

  #[test]
  fn rebuild_only_changed_grants_without_contacting_offline_accounts() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let camera: Id = "camera".parse().unwrap();
    let looks: Id = "looks".parse().unwrap();
    let mapping = BTreeMap::from([
      (camera.clone(), PathBuf::from("s3://sample/camera")),
      (
        looks.clone(),
        PathBuf::from("webdavs://store.example/tables"),
      ),
    ]);
    let root = MediaRoot::new(dir.path())?.with_folders(mapping.clone());
    let renewed = root
      .clone()
      .update_folders(mapping.clone(), |id| id != &looks);
    let same =
      |other: &MediaRoot, id: &Id| root.select(Some(id)).same_mapping(&other.select(Some(id)));
    assert!(same(&renewed, &camera));
    assert!(!same(&renewed, &looks));
    let removed = renewed.update_folders(
      [(camera.clone(), PathBuf::from("s3://sample/changed"))].into(),
      |_| true,
    );
    assert!(!same(&removed, &camera));
    assert!(!same(&removed, &looks));
    assert!(removed.select(Some(&looks)).directory().is_err());
    assert!(root.same_mapping(&removed));
    Ok(())
  }
}
