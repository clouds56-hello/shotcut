//! Local, opt-in preview movies. A request is limited to the exact
//! recording intervals of the chosen clips and shots. All file names
//! come from the host and locally generated UUIDs.
use crate::{Error, Result, Session};
use anyhow::{Context, ensure};
use review_core::{Id, Object, Project, SampleWindow, SourceIdentity, Time};
use review_media::{
  MediaRoot, ProxyEncoder, ProxyFile, ProxyFiles, ProxyIndex, Video, file_identity,
};
use serde::{Deserialize, Serialize};
use std::{
  collections::{BTreeMap, BTreeSet},
  fs::{self, File},
  path::PathBuf,
  sync::Arc,
};
use uuid::Uuid;

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;

mod plan;
mod recovery;
mod storage;
pub use recovery::InterruptedJob;

#[derive(Clone, Debug, Serialize)]
pub struct ProxyPiece {
  #[serde(skip)]
  index: Arc<ProxyIndex>,
  pub media: Id,
  pub window: SampleWindow,
  pub owners: BTreeSet<Id>,
  pub bytes: u64,
  pub frames: usize,
  pub available: bool,
}

/// Reclaimable storage when just this selection is removed. Shared
/// figures intentionally overlap. The project total counts each file once.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ProxyUsage {
  pub pieces: usize,
  pub missing: usize,
  pub exclusive_bytes: u64,
  pub shared_bytes: u64,
}

impl ProxyUsage {
  fn record(&mut self, bytes: u64, shared: bool, available: bool) {
    self.pieces += 1;
    self.missing += usize::from(!available);
    if shared {
      self.shared_bytes += bytes;
    } else {
      self.exclusive_bytes += bytes;
    }
  }
}

/// Logical bytes unlinked and shared files left in use are independent.
/// Clearing an unavailable entry can have zero of both.
#[derive(Clone, Debug, Serialize)]
pub struct ProxyRemoval {
  pub removed_bytes: u64,
  pub shared_kept: usize,
  #[serde(flatten)]
  pub local: ProxySummary,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ProxySummary {
  pub generation: Uuid,
  pub pieces: Vec<ProxyPiece>,
  pub selections: BTreeMap<Id, ProxyUsage>,
  pub interrupted: Vec<InterruptedJob>,
  /// Unpublished work listed in interrupted jobs.
  pub interrupted_bytes: u64,
  /// Unique indexed movie sizes, independent of their owner count.
  pub bytes: u64,
}

/// Coverage of the current selection by indexed files. Actual input
/// verification still happens on a worker before the picture is shown.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyCoverage {
  #[default]
  NoVideo,
  Empty,
  Partial,
  Full,
}

impl ProxySummary {
  pub fn coverage(&self, project: &Project, id: &Id) -> Result<ProxyCoverage> {
    let needed = project.video_windows(id)?;
    if needed.is_empty() {
      return Ok(ProxyCoverage::NoVideo);
    }
    let mut ready = BTreeMap::<&Id, Vec<SampleWindow>>::new();
    for piece in &self.pieces {
      if piece.available
        && needed.contains_key(&piece.media)
        && let Object::Media(media) = &project.get(&piece.media)?.object
        && piece.index.matches(media)
      {
        ready.entry(&piece.media).or_default().push(piece.window);
      }
    }
    let mut complete = true;
    let mut any = false;
    for (input, ranges) in needed {
      let Some(ready) = ready.get_mut(&input) else {
        complete = false;
        continue;
      };
      SampleWindow::merge(ready);
      let mut at = 0;
      for wanted in ranges {
        while at < ready.len() && ready[at].end <= wanted.start && !ready[at].contains(wanted.start)
        {
          at += 1;
        }
        let Some(available) = ready.get(at) else {
          complete = false;
          break;
        };
        any |= available.contains(wanted.start) || wanted.contains(available.start);
        complete &= available.covers(wanted);
      }
    }
    Ok(if complete {
      ProxyCoverage::Full
    } else if any {
      ProxyCoverage::Partial
    } else {
      ProxyCoverage::Empty
    })
  }
}

#[derive(Clone, Debug, Default)]
pub struct LocalProxies {
  pub summary: ProxySummary,
  pub files: ProxyFiles,
  inputs: Vec<(Uuid, Option<storage::MovieStamp>)>,
}

impl LocalProxies {
  /// A published movie keeps its ID and sample table for its entire
  /// lifetime. Its owners can change without touching the decoder.
  pub fn same_inputs(&self, other: &Self) -> bool {
    self.inputs == other.inputs
  }
}

#[derive(Clone, Debug, Serialize)]
pub struct ProxyTask {
  pub media: Id,
  pub window: SampleWindow,
  pub owners: BTreeSet<Id>,
  pub reuse: bool,
  #[serde(skip)]
  movie: Uuid,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProxyPlan {
  pub generation: Uuid,
  pub tasks: Vec<ProxyTask>,
  pub skipped: BTreeMap<Id, String>,
}

#[derive(Debug, Serialize)]
pub struct ProxyReport {
  pub local: ProxySummary,
  pub plan: ProxyPlan,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProxyProgress {
  pub media: Id,
  pub window: SampleWindow,
  pub at: Time,
  pub frames: u64,
  pub piece: usize,
  pub total: usize,
}

#[derive(Clone, Debug)]
pub struct ProxyStore {
  dir: PathBuf,
  project: Uuid,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
  schema: u32,
  project: Uuid,
  generation: Uuid,
  movies: BTreeMap<Uuid, Record>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record {
  index: Arc<ProxyIndex>,
  owners: BTreeSet<Id>,
}

impl Session {
  pub fn proxy_store(&self, project: Uuid) -> ProxyStore {
    let root = self.locations.clone().unwrap_or_else(|| {
      #[cfg(windows)]
      return crate::folders::windows_root();
      #[cfg(unix)]
      std::env::home_dir()
        .expect("a home directory is required for preview copies")
        .join("Library")
        .join("Caches")
        .join("Clip Review V2")
    });
    ProxyStore {
      dir: root.join("Previews").join(project.to_string()),
      project,
    }
  }
}

pub use storage::ProxyStamp;

impl Session {
  pub fn plan_proxies(&self, token: Uuid, ids: &[Id]) -> Result<ProxyPlan> {
    let state = self.checked(token)?;
    let store = self.proxy_store(state.status.project);
    let root = self
      .folder_store(state.status.project)
      .load()?
      .bind(self.primary_root()?);
    Ok(store.plan(&state.project, &root, ids)?.plan)
  }

  /// Prepare into a private staging directory. The callback may stop
  /// between samples by returning false. Replacing a selection keeps
  /// other owners of the same interval.
  pub fn prepare_proxies(
    &self,
    token: Uuid,
    ids: &[Id],
    mut progress: impl FnMut(ProxyProgress) -> bool,
  ) -> Result<ProxyReport> {
    let state = self.checked(token)?;
    let store = self.proxy_store(state.status.project);
    let folders = self.folder_store(state.status.project);
    let mapping = folders.load()?;
    let root = mapping.bind(self.primary_root()?);
    let plan::Selection {
      plan,
      originals,
      damaged,
    } = store.plan(&state.project, &root, ids)?;
    if plan.tasks.is_empty() {
      return Ok(ProxyReport {
        local: store.load()?.summary,
        plan,
      });
    }
    let total = plan.tasks.iter().filter(|t| !t.reuse).count();
    let mut prepared = BTreeMap::new();
    let mut staged = BTreeMap::new();
    store.directory(true)?;
    let staging = (total > 0).then(|| store.encoding_job(&plan)).transpose()?;
    let mut last = None;
    if let Some(staging) = &staging {
      let mut encoder = ProxyEncoder::new()?;
      for (i, task) in plan.tasks.iter().filter(|task| !task.reuse).enumerate() {
        let path = staging.path().join(format!("{}.mp4", task.movie));
        let index = encoder.encode(
          &root,
          &state.project,
          &task.media,
          task.window,
          &path,
          |at, frames| {
            let update = ProxyProgress {
              media: task.media.clone(),
              window: task.window,
              at,
              frames,
              piece: i + 1,
              total,
            };
            ensure!(progress(update.clone()), "Preview preparation cancelled");
            last = Some(update);
            Ok(())
          },
        )?;
        if index.source != originals[&task.media] {
          return Err(Error::Invalid(
            "recording changed during preview preparation",
          ));
        }
        let file = File::options().write(true).open(&path)?;
        #[cfg(unix)]
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.sync_all()?;
        prepared.insert(
          task.movie,
          Record {
            index: Arc::new(index),
            owners: task.owners.clone(),
          },
        );
        staged.insert(task.movie, path);
      }
    }
    plan::verify(&state.project, &root, &originals)?;
    let final_check = last.unwrap_or_else(|| {
      let first = &plan.tasks[0];
      ProxyProgress {
        media: first.media.clone(),
        window: first.window,
        at: first.window.end,
        frames: 0,
        piece: 0,
        total,
      }
    });
    if !progress(final_check) {
      return Err(Error::Invalid("Preview preparation cancelled"));
    }
    let _mapping = folders.guard(mapping.generation)?;
    let (_guard, previous) = store.guard(plan.generation)?;
    self.checked(token)?;
    let mut next = previous.clone();
    let selected = plan
      .tasks
      .iter()
      .flat_map(|t| &t.owners)
      .collect::<BTreeSet<_>>();
    next.movies.retain(|id, _| !damaged.contains(id));
    for record in next.movies.values_mut() {
      record.owners.retain(|id| !selected.contains(id));
    }
    for task in plan.tasks.iter().filter(|task| task.reuse) {
      let record = next
        .movies
        .get_mut(&task.movie)
        .context("Preview no longer available")?;
      record.owners.extend(task.owners.iter().cloned());
    }
    next.movies.append(&mut prepared);
    let unchanged = staged.is_empty()
      && damaged.is_empty()
      && next
        .movies
        .iter()
        .all(|(id, record)| record.owners == previous.movies[id].owners);
    let local = if unchanged {
      store.local(&previous)?.summary
    } else {
      store.save(next, &previous, &staged)?
    };
    Ok(ProxyReport { local, plan })
  }
}
