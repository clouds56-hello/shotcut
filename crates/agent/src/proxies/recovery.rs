//! A crashed encoder can leave a work directory or completed movies
//! on either side of the atomic index replacement. Only a job with an
//! explicit receipt can authorize reclaiming those particular files.
//! The live writer holds its directory lock until the transaction ends.
use super::*;
use rustix::fs::{Mode, OFlags};
use std::io::{Read, Write};

const PREFIX: &str = ".preparing-";
const RECEIPT: &str = "job.json";
const MAX_RECEIPT: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InterruptedJob {
  pub job: Uuid,
  pub bytes: u64,
  pub movies: usize,
}

/// Root movies have already finished encoding. A file replacing the
/// original must never inherit a receipt from a previous transaction.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Identity {
  dev: u64,
  ino: u64,
  size: u64,
  mtime: i64,
  nanos: i64,
}

impl Identity {
  fn of(m: &fs::Metadata) -> Self {
    Self {
      dev: m.dev(),
      ino: m.ino(),
      size: m.len(),
      mtime: m.mtime(),
      nanos: m.mtime_nsec(),
    }
  }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
  project: Uuid,
  job: Uuid,
  publishing: bool,
  /// Planned local output names, written before starting encoding.
  staging: BTreeSet<Uuid>,
  /// Completed inputs involved in publishing a new index.
  moving: BTreeMap<Uuid, Identity>,
}

pub(super) struct JobDir {
  temp: tempfile::TempDir,
  _lease: File,
}

impl JobDir {
  pub(super) fn path(&self) -> &std::path::Path {
    self.temp.path()
  }
  fn begin(
    store: &ProxyStore,
    publishing: bool,
    staging: BTreeSet<Uuid>,
    moving: BTreeMap<Uuid, Identity>,
  ) -> anyhow::Result<Self> {
    let job = Uuid::new_v4();
    let prefix = format!("{PREFIX}{job}-");
    let temp = tempfile::Builder::new()
      .prefix(&prefix)
      .permissions(fs::Permissions::from_mode(0o700))
      .tempdir_in(&store.dir)?;
    let lease = File::open(temp.path())?;
    lease.try_lock()?;
    let receipt = Receipt {
      project: store.project,
      job,
      publishing,
      staging,
      moving,
    };
    let bytes = serde_json::to_vec(&receipt)?;
    ensure!(
      bytes.len() as u64 <= MAX_RECEIPT,
      "too many preview files in one job"
    );
    let mut f = File::options()
      .write(true)
      .create_new(true)
      .mode(0o600)
      .open(temp.path().join(RECEIPT))?;
    f.write_all(&bytes)?;
    f.sync_all()?;
    lease.sync_all()?;
    Ok(Self {
      temp,
      _lease: lease,
    })
  }

  /// Keep a recovery receipt on disk if removing a retired movie fails.
  pub(super) fn abandon(self) {
    let _ = self.temp.keep();
  }
}

fn name(id: Uuid) -> String {
  format!("{id}.mp4")
}

impl ProxyStore {
  pub(super) fn encoding_job(&self, plan: &ProxyPlan) -> anyhow::Result<JobDir> {
    JobDir::begin(
      self,
      false,
      plan
        .tasks
        .iter()
        .filter(|t| !t.reuse)
        .map(|t| t.movie)
        .collect(),
      BTreeMap::new(),
    )
  }

  pub(super) fn publishing_job(
    &self,
    next: &Manifest,
    previous: &Manifest,
    staged: &BTreeMap<Uuid, PathBuf>,
  ) -> anyhow::Result<JobDir> {
    let mut files = BTreeMap::new();
    for (&id, from) in staged {
      files.insert(id, Identity::of(&from.symlink_metadata()?));
    }
    for &id in previous
      .movies
      .keys()
      .filter(|id| !next.movies.contains_key(id))
    {
      if self.present(id).is_some() {
        files.insert(id, Identity::of(&self.movie(id).symlink_metadata()?));
      }
    }
    JobDir::begin(self, true, BTreeSet::new(), files)
  }
}

struct Abandoned {
  entry: InterruptedJob,
  dir: PathBuf,
  lease: File,
  /// Only exact names from the receipt, held until the caller decides.
  files: Vec<(PathBuf, Identity)>,
}

fn exists_as(path: &std::path::Path, private_file: bool) -> anyhow::Result<Option<Identity>> {
  let m = match path.symlink_metadata() {
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
    other => other?,
  };
  ensure!(
    m.is_file()
      && m.nlink() == 1
      && m.uid() == rustix::process::geteuid().as_raw()
      && (!private_file || m.mode() & 0o077 == 0),
    "Unrecognized preview file"
  );
  Ok(Some(Identity::of(&m)))
}

impl Abandoned {
  fn inspect(store: &ProxyStore, manifest: &Manifest, dir: PathBuf) -> anyhow::Result<Self> {
    let lease = File::from(rustix::fs::open(
      &dir,
      OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW_ANY | OFlags::CLOEXEC,
      Mode::empty(),
    )?);
    let m = lease.metadata()?;
    ensure!(
      m.uid() == rustix::process::geteuid().as_raw() && m.mode() & 0o077 == 0,
      "Unknown job owner"
    );
    lease.try_lock()?;
    let mut buf = vec![];
    let file = File::from(rustix::fs::openat(
      &lease,
      RECEIPT,
      OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
      Mode::empty(),
    )?);
    let meta = file.metadata()?;
    ensure!(
      meta.is_file()
        && meta.nlink() == 1
        && meta.len() <= MAX_RECEIPT
        && meta.uid() == m.uid()
        && meta.mode() & 0o077 == 0,
      "Invalid job record"
    );
    file.take(MAX_RECEIPT + 1).read_to_end(&mut buf)?;
    let data: Receipt = serde_json::from_slice(&buf)?;
    let prefix = format!("{PREFIX}{}-", data.job);
    ensure!(
      data.project == store.project
        && !data.job.is_nil()
        && dir
          .file_name()
          .and_then(|v| v.to_str())
          .is_some_and(|s| s.starts_with(&prefix)),
      "Unexpected job record"
    );
    let mut files = vec![];
    let mut movies = 0usize;
    for item in fs::read_dir(&dir)? {
      let path = item?.path();
      if path.file_name().is_some_and(|s| s == RECEIPT) {
        continue;
      }
      if data.publishing && path.file_name().is_some_and(|s| s == "next.json") {
        if let Some(key) = exists_as(&path, true)? {
          files.push((path, key));
        }
        continue;
      }
      let id: Uuid = path
        .file_stem()
        .and_then(|s| s.to_str())
        .context("Invalid preview job item")?
        .parse()?;
      ensure!(
        data.staging.contains(&id) && path == dir.join(name(id)),
        "Unrecognized file in job"
      );
      if let Some(key) = exists_as(&path, false)? {
        movies += 1;
        files.push((path, key));
      }
    }
    for (id, expected) in data.moving {
      if manifest.movies.contains_key(&id) {
        continue;
      }
      let path = store.movie(id);
      if let Some(key) = exists_as(&path, true)? {
        ensure!(key == expected, "Preview movie changed since publication");
        movies += 1;
        files.push((path, key));
      }
    }
    let bytes = files
      .iter()
      .try_fold(0u64, |n, (_, f)| n.checked_add(f.size))
      .context("Preview size overflow")?;
    Ok(Self {
      entry: InterruptedJob {
        job: data.job,
        bytes,
        movies,
      },
      dir,
      lease,
      files,
    })
  }

  fn reclaim(self) -> anyhow::Result<()> {
    let m = self.lease.metadata()?;
    let current = self.dir.symlink_metadata()?;
    ensure!(
      current.is_dir() && current.dev() == m.dev() && current.ino() == m.ino(),
      "Preview job moved"
    );
    for (path, expected) in self.files {
      ensure!(
        exists_as(&path, false)?.as_ref() == Some(&expected),
        "Preview file changed"
      );
      fs::remove_file(path)?;
    }
    rustix::fs::unlinkat(&self.lease, RECEIPT, rustix::fs::AtFlags::empty())?;
    fs::remove_dir(self.dir)?;
    Ok(())
  }
}

impl ProxyStore {
  fn abandoned<'a>(&'a self, manifest: &'a Manifest) -> impl Iterator<Item = Abandoned> + 'a {
    fs::read_dir(&self.dir)
      .into_iter()
      .flatten()
      .filter_map(move |item| {
        let entry = item.ok()?;
        if !entry.file_name().to_str()?.starts_with(PREFIX) {
          return None;
        }
        // Busy, unrelated, malformed and externally changed jobs are
        // never cleanup candidates or reasons to deny ordinary playback.
        Abandoned::inspect(self, manifest, entry.path()).ok()
      })
  }

  pub(super) fn interrupted(&self, manifest: &Manifest) -> Vec<InterruptedJob> {
    let mut jobs = self
      .abandoned(manifest)
      .map(|job| job.entry)
      .collect::<Vec<_>>();
    jobs.sort_by_key(|j| j.job);
    jobs
  }

  pub fn reclaim(&self, generation: Uuid, jobs: &[Uuid]) -> anyhow::Result<ProxySummary> {
    ensure!(!jobs.is_empty(), "Select an interrupted job");
    let (_guard, manifest) = self.guard(generation)?;
    let requested = jobs.iter().copied().collect::<BTreeSet<_>>();
    let selected = self
      .abandoned(&manifest)
      .filter(|job| requested.contains(&job.entry.job))
      .collect::<Vec<_>>();
    ensure!(
      selected.len() == requested.len()
        && selected
          .iter()
          .map(|job| job.entry.job)
          .collect::<BTreeSet<_>>()
          == requested,
      "The interrupted jobs changed. Refresh local previews."
    );
    for job in selected {
      job.reclaim()?;
    }
    self.local(&manifest).map(|state| state.summary)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::os::unix::fs::symlink;

  fn store(root: &tempfile::TempDir) -> anyhow::Result<ProxyStore> {
    let project = Uuid::new_v4();
    let store = ProxyStore {
      dir: root
        .path()
        .canonicalize()?
        .join("previews")
        .join(project.to_string()),
      project,
    };
    store.directory(true)?;
    Ok(store)
  }
  fn publish(store: &ProxyStore, id: Uuid) -> anyhow::Result<JobDir> {
    let path = store.movie(id);
    fs::write(&path, b"take")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let files = BTreeMap::from([(id, Identity::of(&path.metadata()?))]);
    JobDir::begin(store, true, BTreeSet::new(), files)
  }

  #[test]
  fn inspect_receipts_offline_and_reclaim_only_the_requested_interruption() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let store = store(&root)?;
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    let editing = publish(&store, first)?;
    let done = publish(&store, second)?;
    let keep = store.movie(Uuid::new_v4());
    fs::write(&keep, b"keep")?;
    assert!(store.load()?.summary.interrupted.is_empty());
    done.abandon();
    let receipt = store.load()?.summary.interrupted;
    assert_eq!(receipt.len(), 1);
    assert_eq!(receipt[0].bytes, 4);
    let job = receipt[0].job;
    assert!(store.reclaim(Uuid::new_v4(), &[job]).is_err());
    assert!(store.reclaim(Uuid::nil(), &[job, Uuid::new_v4()]).is_err());
    assert!(store.movie(second).exists());
    let cleared = store.reclaim(Uuid::nil(), &[job])?;
    assert!(cleared.interrupted.is_empty());
    assert!(store.movie(first).exists());
    assert!(!store.movie(second).exists());
    assert_eq!(fs::read(keep)?, b"keep");
    assert!(store.reclaim(Uuid::nil(), &[job]).is_err());
    editing.abandon();
    let document = store.movie(first);
    fs::rename(&document, document.with_extension("old"))?;
    fs::write(&document, b"next")?;
    fs::set_permissions(&document, fs::Permissions::from_mode(0o600))?;
    assert!(store.load()?.summary.interrupted.is_empty());
    assert_eq!(fs::read(&document)?, b"next");
    Ok(())
  }

  #[test]
  fn avoid_links_unrecognized_items_and_a_damaged_index() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let store = store(&root)?;
    let id = Uuid::new_v4();
    let temp = JobDir::begin(&store, false, BTreeSet::from([id]), Default::default())?;
    let dir = temp.path().to_owned();
    temp.abandon();
    let outside = store.dir.join("unrelated.mp4");
    fs::write(&outside, b"safe")?;
    let movie = dir.join(name(id));
    symlink(&outside, &movie)?;
    assert!(store.load()?.summary.interrupted.is_empty());
    fs::remove_file(&movie)?;
    fs::write(&movie, b"preview")?;
    let extra = dir.join("working.notes");
    fs::write(&extra, b"keep")?;
    assert!(store.load()?.summary.interrupted.is_empty());
    fs::remove_file(extra)?;
    let summary = store.load()?.summary;
    assert_eq!(summary.interrupted.len(), 1);
    assert_eq!(summary.interrupted[0].bytes, 7);
    fs::write(store.dir.join("index.json"), b"incomplete")?;
    assert!(
      store
        .reclaim(Uuid::nil(), &[summary.interrupted[0].job])
        .is_err()
    );
    assert_eq!(fs::read(movie)?, b"preview");
    assert_eq!(fs::read(outside)?, b"safe");
    Ok(())
  }
}
