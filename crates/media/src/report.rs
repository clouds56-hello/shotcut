//! Resolve a project against one local folder without changing either.
//! Location, byte count and sampled content are separate checks. Searching
//! for matches uses bounded samples for recordings and full digests for LUTs.
use crate::MediaRoot;
use anyhow::{Result, ensure};
use review_core::{Id, Media, MediaKind, Object, Project, SourceIdentity};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
  Missing,
  Different,
  Unreadable,
  Unverified,
  Sample,
  Full,
}

impl LinkState {
  pub fn offline(self) -> bool {
    matches!(self, Self::Missing | Self::Different | Self::Unreadable)
  }
}

#[derive(Debug, Serialize)]
pub struct Link {
  pub folder: Option<Id>,
  pub path: String,
  pub state: LinkState,
  pub saved: Option<SourceIdentity>,
}

#[derive(Debug, Serialize)]
pub struct MediaFile {
  pub path: String,
  pub bytes: u64,
}

#[derive(Default, Debug, Serialize)]
pub struct MediaReport {
  /// A detached card stops discovery but its linked entries must stay visible.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub folder_problem: Option<LinkState>,
  pub sources: BTreeMap<Id, Link>,
  pub available: Vec<MediaFile>,
  /// Recordings use their sample digest. Tables use a prefixed full digest
  /// so different looks cannot be suggested for the same missing input.
  pub candidates: BTreeMap<String, Vec<String>>,
  pub unreadable: Vec<String>,
}

impl MediaReport {
  pub fn matches(&self, identity: &SourceIdentity) -> &[String] {
    identity
      .sha256
      .as_ref()
      .and_then(|hash| self.candidates.get(&format!("sha256:{hash}")))
      .or_else(|| self.candidates.get(&identity.sample_sha256))
      .map_or(&[], Vec::as_slice)
  }
}

type Samples<'a> = BTreeMap<(Option<&'a Id>, &'a str, bool), Option<SourceIdentity>>;

impl MediaRoot {
  fn link_state<'a>(&self, media: &'a Media, samples: &mut Samples<'a>) -> LinkState {
    let result = self
      .resolve(&media.path)
      .and_then(|file| Ok(file.metadata()?.len()));
    let bytes = match result {
      Ok(bytes) => bytes,
      Err(e)
        if e
          .downcast_ref::<std::io::Error>()
          .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
      {
        return LinkState::Missing;
      }
      Err(_) => return LinkState::Unreadable,
    };
    let Some(saved) = &media.identity else {
      return LinkState::Unverified;
    };
    if bytes != saved.bytes {
      return LinkState::Different;
    }
    let full = matches!(media.media, MediaKind::Lut3d { .. });
    match samples
      .entry((media.folder.as_ref(), &media.path, full))
      .or_insert_with(|| self.read_identity(&media.path, full).ok())
    {
      Some(actual) if actual.sample_sha256 != saved.sample_sha256 => LinkState::Different,
      Some(actual) if full && actual.sha256 != saved.sha256 => LinkState::Different,
      Some(_) if full => LinkState::Full,
      Some(_) => LinkState::Sample,
      None => LinkState::Unreadable,
    }
  }

  pub fn report(&self, project: &Project) -> Result<MediaReport> {
    self.report_while(project, || true)
  }

  pub fn report_while(&self, project: &Project, current: impl Fn() -> bool) -> Result<MediaReport> {
    let mut report = MediaReport::default();
    // Retain samples only for referenced files and only during this scan.
    // Several IDs and missing-media searches can share a single read.
    let mut samples = BTreeMap::new();
    let mut saved_paths = BTreeSet::new();
    let mut wanted_sizes = BTreeSet::new();
    let mut table_sizes = BTreeSet::new();
    for (id, entry) in project.entries() {
      let Object::Media(media) = &entry.object else {
        continue;
      };
      ensure!(current(), "media scan cancelled");
      if self.folder_id() == media.folder.as_ref() {
        saved_paths.insert(&media.path);
      }
      let state = self
        .select(media.folder.as_ref())
        .link_state(media, &mut samples);
      if state.offline()
        && let Some(identity) = &media.identity
      {
        wanted_sizes.insert(identity.bytes);
        let key = if matches!(media.media, MediaKind::Lut3d { .. }) {
          table_sizes.insert(identity.bytes);
          format!("sha256:{}", identity.sha256.as_deref().unwrap_or_default())
        } else {
          identity.sample_sha256.clone()
        };
        report.candidates.entry(key).or_default();
      }
      report.sources.insert(
        id.clone(),
        Link {
          folder: media.folder.clone(),
          path: media.path.clone(),
          state,
          saved: media.identity.clone(),
        },
      );
    }

    let paths = match self.scan_while(&current) {
      Ok(paths) => paths,
      Err(e) => {
        let Some(io) = e.downcast_ref::<std::io::Error>() else {
          return Err(e);
        };
        report.folder_problem = Some(if io.kind() == std::io::ErrorKind::NotFound {
          LinkState::Missing
        } else {
          LinkState::Unreadable
        });
        return Ok(report);
      }
    };
    for path in paths {
      ensure!(current(), "media scan cancelled");
      let Ok(bytes) = self
        .resolve(&path)
        .and_then(|file| Ok(file.metadata()?.len()))
      else {
        report.unreadable.push(path);
        continue;
      };
      if wanted_sizes.contains(&bytes) {
        let full = table_sizes.contains(&bytes) && crate::cube::supported(path.as_ref());
        let Some(identity) = samples
          .get(&(self.folder_id(), path.as_str(), full))
          .cloned()
          .unwrap_or_else(|| self.read_identity(&path, full).ok())
        else {
          report.unreadable.push(path);
          continue;
        };
        let key = identity
          .sha256
          .map_or(identity.sample_sha256, |hash| format!("sha256:{hash}"));
        if let Some(matches) = report.candidates.get_mut(&key) {
          matches.push(path);
          continue;
        }
      }
      if !saved_paths.contains(&path) {
        report.available.push(MediaFile { path, bytes });
      }
    }
    Ok(report)
  }
}
