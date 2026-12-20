//! Resolve a project against one local folder without changing either.
//! Location, byte count and sampled content are separate checks. Searching
//! for matches uses bounded samples without decoding or full verification.
use crate::MediaRoot;
use anyhow::{Result, ensure};
use review_core::{Id, Media, Object, Project, SourceIdentity};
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
  /// Group possible locations by the *saved sample*, so repeated references
  /// to the same original cost one list and no additional file reads.
  pub candidates: BTreeMap<String, Vec<String>>,
  pub unreadable: Vec<String>,
}

impl MediaReport {
  pub fn matches(&self, identity: &SourceIdentity) -> &[String] {
    self
      .candidates
      .get(&identity.sample_sha256)
      .map_or(&[], Vec::as_slice)
  }
}

type Samples<'a> = BTreeMap<(Option<&'a Id>, &'a str), Option<SourceIdentity>>;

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
    match samples
      .entry((media.folder.as_ref(), &media.path))
      .or_insert_with(|| self.sample_identity(&media.path).ok())
    {
      Some(actual) if actual.sample_sha256 == saved.sample_sha256 => LinkState::Sample,
      Some(_) => LinkState::Different,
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
        report
          .candidates
          .entry(identity.sample_sha256.clone())
          .or_default();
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
        let Some(identity) = samples
          .get(&(self.folder_id(), path.as_str()))
          .cloned()
          .unwrap_or_else(|| self.sample_identity(&path).ok())
        else {
          report.unreadable.push(path);
          continue;
        };
        if let Some(matches) = report.candidates.get_mut(&identity.sample_sha256) {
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
