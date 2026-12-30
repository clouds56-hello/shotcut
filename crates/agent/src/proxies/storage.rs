use super::*;
use std::io::{BufReader, ErrorKind, Read, Write};

// The bound applies to all sample clocks together. The private manifest
// contains no file names and is never part of the project.
const LIMIT: u64 = 128 * 1024 * 1024;
#[cfg(windows)]
const NOFOLLOW: u32 = windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
#[cfg(unix)]
const NOFOLLOW: i32 = rustix::fs::OFlags::NOFOLLOW.bits() as i32;

#[cfg(unix)]
fn private(m: &fs::Metadata) -> bool {
  m.uid() == rustix::process::geteuid().as_raw() && m.mode() & 0o077 == 0
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProxyStamp(Option<(u64, u64, i64, i64)>, u64, i64, i64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct MovieStamp {
  device: u64,
  inode: u64,
  bytes: u64,
  changed: i64,
  nanos: i64,
}

impl ProxyStore {
  fn manifest(&self) -> PathBuf {
    self.dir.join("index.json")
  }

  pub(super) fn movie(&self, id: Uuid) -> PathBuf {
    self.dir.join(format!("{id}.mp4"))
  }

  pub(super) fn present(&self, id: Uuid) -> Option<u64> {
    self.movie_stamp(id).map(|stamp| stamp.bytes)
  }
  fn movie_stamp(&self, id: Uuid) -> Option<MovieStamp> {
    let meta = self.movie(id).symlink_metadata().ok()?;
    #[cfg(windows)]
    {
      use std::os::windows::fs::MetadataExt;
      let (device, inode) = crate::windows::inspect(&self.movie(id), false).ok()?;
      Some(MovieStamp {
        device,
        inode,
        bytes: meta.len(),
        changed: meta.last_write_time() as i64,
        nanos: meta.creation_time() as i64,
      })
    }
    #[cfg(unix)]
    (meta.is_file() && private(&meta) && meta.nlink() == 1).then(|| MovieStamp {
      device: meta.dev(),
      inode: meta.ino(),
      bytes: meta.len(),
      changed: meta.ctime(),
      nanos: meta.ctime_nsec(),
    })
  }

  pub fn stamp(&self) -> Option<ProxyStamp> {
    let directory = self.dir.symlink_metadata().ok()?;
    #[cfg(windows)]
    {
      use std::os::windows::fs::MetadataExt;
      let index = self
        .manifest()
        .symlink_metadata()
        .ok()
        .map(|m| (m.creation_time(), m.len(), m.last_write_time() as i64, 0));
      Some(ProxyStamp(
        index,
        directory.creation_time(),
        directory.last_write_time() as i64,
        0,
      ))
    }
    #[cfg(unix)]
    {
      let index = self
        .manifest()
        .symlink_metadata()
        .ok()
        .map(|m| (m.ino(), m.len(), m.ctime(), m.ctime_nsec()));
      Some(ProxyStamp(
        index,
        directory.ino(),
        directory.mtime(),
        directory.mtime_nsec(),
      ))
    }
  }

  pub(super) fn directory(&self, create: bool) -> anyhow::Result<bool> {
    let previews = self.dir.parent().unwrap();
    // An explicit Windows locations folder also holds the mapping lock.
    // Preparing a preview can be the first operation to create this root.
    #[cfg(windows)]
    let directories = [previews.parent().unwrap(), previews, &self.dir];
    #[cfg(unix)]
    let directories = [previews, &self.dir];
    for dir in directories {
      if create {
        #[cfg(windows)]
        crate::windows::create_private_dir(dir)?;
        #[cfg(unix)]
        fs::DirBuilder::new()
          .recursive(true)
          .mode(0o700)
          .create(dir)?;
      }
      let m = match dir.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound && !create => return Ok(false),
        result => result?,
      };
      #[cfg(windows)]
      {
        ensure!(m.is_dir(), "expected a local preview directory");
        crate::windows::inspect(dir, true)?;
      }
      #[cfg(unix)]
      ensure!(
        m.is_dir() && private(&m),
        "expected a private local preview directory"
      );
    }
    Ok(true)
  }

  pub(super) fn read(&self) -> anyhow::Result<Manifest> {
    let empty = || Manifest {
      project: self.project,
      generation: Uuid::nil(),
      schema: 1,
      movies: BTreeMap::new(),
    };
    if !self.directory(false)? {
      return Ok(empty());
    }
    let path = self.manifest();
    match path.symlink_metadata() {
      Err(e) if e.kind() == ErrorKind::NotFound => return Ok(empty()),
      result => ensure!(result?.is_file(), "expected a regular preview index"),
    }
    let file = File::options()
      .read(true)
      .custom_flags(NOFOLLOW)
      .open(path)?;
    let meta = file.metadata()?;
    #[cfg(windows)]
    {
      crate::windows::check(&file, false)?;
      ensure!(meta.len() <= LIMIT, "invalid local preview index");
    }
    #[cfg(unix)]
    ensure!(
      private(&meta) && meta.is_file() && meta.nlink() == 1 && meta.len() <= LIMIT,
      "invalid local preview index"
    );
    let manifest: Manifest = serde_json::from_reader(BufReader::new(file.take(LIMIT + 1)))?;
    ensure!(
      manifest.schema == 1 && manifest.project == self.project && !manifest.generation.is_nil(),
      "unexpected local preview index"
    );
    for record in manifest.movies.values() {
      ensure!(!record.owners.is_empty(), "missing preview selection");
      record.index.validate()?;
    }
    Ok(manifest)
  }

  pub(super) fn local(&self, manifest: &Manifest) -> anyhow::Result<LocalProxies> {
    let mut summary = ProxySummary {
      generation: manifest.generation,
      interrupted: self.interrupted(manifest),
      ..Default::default()
    };
    summary.interrupted_bytes = summary
      .interrupted
      .iter()
      .try_fold(0u64, |n, job| n.checked_add(job.bytes))
      .context("Interrupted preview size overflow")?;
    let mut inputs = Vec::with_capacity(manifest.movies.len());
    let files = manifest.movies.iter().map(|(&id, record)| {
      let index = &record.index;
      let stamp = self.movie_stamp(id);
      inputs.push((id, stamp));
      let bytes = stamp.map(|s| s.bytes);
      summary.bytes += bytes.unwrap_or_default();
      for owner in &record.owners {
        summary.selections.entry(owner.clone()).or_default().record(
          bytes.unwrap_or_default(),
          record.owners.len() > 1,
          bytes == Some(index.movie.bytes),
        );
      }
      summary.pieces.push(ProxyPiece {
        index: index.clone(),
        media: index.media.clone(),
        window: index.window,
        owners: record.owners.clone(),
        frames: index.pts.len(),
        bytes: bytes.unwrap_or_default(),
        available: bytes == Some(index.movie.bytes),
      });
      ProxyFile {
        index: index.clone(),
        path: self.movie(id),
      }
    });
    let files = ProxyFiles::new(files)?;
    summary
      .pieces
      .sort_by(|a, b| (&a.media, a.window).cmp(&(&b.media, b.window)));
    Ok(LocalProxies {
      summary,
      files,
      inputs,
    })
  }

  pub fn load(&self) -> anyhow::Result<LocalProxies> {
    self.local(&self.read()?)
  }

  pub(super) fn guard(&self, generation: Uuid) -> anyhow::Result<(File, Manifest)> {
    self.directory(true)?;
    #[cfg(windows)]
    let file = crate::windows::lock_file(&self.dir.join("index.lock"))?;
    #[cfg(unix)]
    let file = File::options()
      .write(true)
      .create(true)
      .truncate(false)
      .mode(0o600)
      .custom_flags(NOFOLLOW)
      .open(self.dir.join("index.lock"))?;
    #[cfg(unix)]
    let meta = file.metadata()?;
    #[cfg(unix)]
    ensure!(
      meta.is_file() && private(&meta) && meta.nlink() == 1,
      "invalid preview lock"
    );
    file.lock()?;
    let saved = self.read()?;
    ensure!(
      saved.generation == generation,
      "The local previews changed. Refresh the selection."
    );
    Ok((file, saved))
  }

  /// The caller owns the exclusive guard. Put each new UUID into
  /// place without replacing any previous movie. Publish the new
  /// index last and only then unlink the retired movies.
  pub(super) fn save(
    &self,
    mut next: Manifest,
    previous: &Manifest,
    staged: &BTreeMap<Uuid, PathBuf>,
  ) -> anyhow::Result<ProxySummary> {
    next.generation = Uuid::new_v4();
    next.movies.retain(|_, record| !record.owners.is_empty());
    let publishing = self.publishing_job(&next, previous, staged)?;
    let index_path = publishing.path().join("next.json");
    let mut options = File::options();
    #[cfg(unix)]
    options.mode(0o600);
    let mut index = options.write(true).create_new(true).open(&index_path)?;
    {
      let mut writer = std::io::BufWriter::new(&mut index);
      serde_json::to_writer(&mut writer, &next)?;
      writer.flush()?;
    }
    ensure!(
      index.metadata()?.len() <= LIMIT,
      "Preview index is full. Clear some selections."
    );
    index.sync_all()?;
    drop(index);
    let mut created = vec![];
    let mut publish = || -> anyhow::Result<ProxySummary> {
      for (&id, from) in staged {
        let to = self.movie(id);
        #[cfg(windows)]
        {
          fs::hard_link(from, &to)?;
          created.push(to);
          fs::remove_file(from)?;
        }
        #[cfg(unix)]
        {
          rustix::fs::renameat_with(
            rustix::fs::CWD,
            from,
            rustix::fs::CWD,
            &to,
            rustix::fs::RenameFlags::NOREPLACE,
          )?;
          created.push(to);
        }
      }
      let summary = self.local(&next)?.summary;
      fs::rename(&index_path, self.manifest())?;
      Ok(summary)
    };
    let result = publish();
    if result.is_err() {
      let mut leftovers = false;
      for path in created {
        leftovers |= fs::remove_file(path).is_err();
      }
      if leftovers {
        publishing.abandon();
      }
      return result;
    }
    for id in previous
      .movies
      .keys()
      .filter(|id| !next.movies.contains_key(id))
    {
      if self.present(*id).is_some()
        && let Err(e) = fs::remove_file(self.movie(*id))
      {
        publishing.abandon();
        return Err(e).context("Preview removed from index but failed to reclaim disk space");
      }
    }
    #[cfg(unix)]
    File::open(&self.dir)?.sync_all()?;
    result
  }

  /// This action remains available offline and after a selection has
  /// disappeared from the current version of the project.
  pub fn clear(&self, generation: Uuid, ids: &[Id]) -> anyhow::Result<ProxyRemoval> {
    ensure!(!ids.is_empty(), "select at least one clip or shot to clear");
    let (_guard, previous) = self.guard(generation)?;
    let ids = ids.iter().collect::<BTreeSet<_>>();
    let owners = previous
      .movies
      .values()
      .flat_map(|item| &item.owners)
      .collect::<BTreeSet<_>>();
    ensure!(ids.is_subset(&owners), "unknown local preview selection");
    let mut next = previous.clone();
    let mut shared_kept = 0;
    let mut removed_bytes = 0u64;
    for (movie, record) in &mut next.movies {
      let before = record.owners.len();
      record.owners.retain(|id| !ids.contains(id));
      if before != record.owners.len()
        && let Some(bytes) = self.present(*movie)
      {
        if record.owners.is_empty() {
          removed_bytes = removed_bytes
            .checked_add(bytes)
            .context("Preview size overflow")?;
        } else {
          shared_kept += 1;
        }
      }
    }
    let local = self.save(next, &previous, &BTreeMap::new())?;
    Ok(ProxyRemoval {
      local,
      removed_bytes,
      shared_kept,
    })
  }
}
