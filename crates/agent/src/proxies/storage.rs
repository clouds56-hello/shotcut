use super::*;
use std::io::{BufReader, ErrorKind, Read, Write};

// The bound applies to all sample clocks together. The private manifest
// contains no file names and is never part of the project.
const LIMIT: u64 = 128 * 1024 * 1024;
const NOFOLLOW: i32 = rustix::fs::OFlags::NOFOLLOW.bits() as i32;

fn private(m: &fs::Metadata) -> bool {
  m.uid() == rustix::process::geteuid().as_raw() && m.mode() & 0o077 == 0
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProxyStamp(u64, u64, i64, i64);

impl ProxyStore {
  fn manifest(&self) -> PathBuf {
    self.dir.join("index.json")
  }

  pub(super) fn movie(&self, id: Uuid) -> PathBuf {
    self.dir.join(format!("{id}.mp4"))
  }

  pub(super) fn present(&self, id: Uuid) -> Option<u64> {
    let meta = self.movie(id).symlink_metadata().ok()?;
    (meta.is_file() && private(&meta) && meta.nlink() == 1).then_some(meta.len())
  }

  pub fn stamp(&self) -> Option<ProxyStamp> {
    let m = self.manifest().symlink_metadata().ok()?;
    Some(ProxyStamp(m.ino(), m.len(), m.ctime(), m.ctime_nsec()))
  }

  pub(super) fn directory(&self, create: bool) -> anyhow::Result<bool> {
    for dir in [self.dir.parent().unwrap(), &self.dir] {
      if create {
        fs::DirBuilder::new()
          .recursive(true)
          .mode(0o700)
          .create(dir)?;
      }
      let m = match dir.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound && !create => return Ok(false),
        result => result?,
      };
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
      ..Default::default()
    };
    let files = manifest.movies.iter().map(|(&id, record)| {
      let index = &record.index;
      let bytes = self.present(id);
      summary.bytes += bytes.unwrap_or_default();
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
    Ok(LocalProxies { summary, files })
  }

  pub fn load(&self) -> anyhow::Result<LocalProxies> {
    self.local(&self.read()?)
  }

  pub(super) fn guard(&self, generation: Uuid) -> anyhow::Result<(File, Manifest)> {
    self.directory(true)?;
    let file = File::options()
      .write(true)
      .create(true)
      .truncate(false)
      .mode(0o600)
      .custom_flags(NOFOLLOW)
      .open(self.dir.join("index.lock"))?;
    let meta = file.metadata()?;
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
    let mut index = tempfile::NamedTempFile::new_in(&self.dir)?;
    {
      let mut writer = std::io::BufWriter::new(index.as_file_mut());
      serde_json::to_writer(&mut writer, &next)?;
      writer.flush()?;
    }
    ensure!(
      index.as_file().metadata()?.len() <= LIMIT,
      "Preview index is full. Clear some selections."
    );
    index.as_file().sync_all()?;
    let mut created = vec![];
    let publish = || -> anyhow::Result<ProxySummary> {
      for (&id, from) in staged {
        let to = self.movie(id);
        fs::hard_link(from, &to)?;
        created.push(to);
        fs::remove_file(from)?;
      }
      let summary = self.local(&next)?.summary;
      index.persist(self.manifest())?;
      Ok(summary)
    };
    let result = publish();
    if result.is_err() {
      for path in created {
        let _ = fs::remove_file(path);
      }
      return result;
    }
    for id in previous
      .movies
      .keys()
      .filter(|id| !next.movies.contains_key(id))
    {
      if self.present(*id).is_some() {
        fs::remove_file(self.movie(*id))
          .context("Preview removed from index but failed to reclaim disk space")?;
      }
    }
    File::open(&self.dir)?.sync_all()?;
    result
  }

  /// This action remains available offline and after a selection has
  /// disappeared from the current version of the project.
  pub fn clear(&self, generation: Uuid, ids: &[Id]) -> anyhow::Result<ProxySummary> {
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
    for record in next.movies.values_mut() {
      record.owners.retain(|id| !ids.contains(id));
    }
    self.save(next, &previous, &BTreeMap::new())
  }
}
