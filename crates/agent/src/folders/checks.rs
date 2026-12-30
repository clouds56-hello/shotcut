//! Keep the working edit authoritative. A comparison can add originals
//! which have disappeared from it, including a different version of a
//! file at the same relative path.
use super::*;
use review_core::{Media, MediaKind};
use std::collections::BTreeSet;

#[derive(Serialize)]
pub struct FolderSummary {
  pub id: Id,
  pub connected: bool,
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub network: bool,
  pub files: usize,
  pub reference_only: usize,
  #[serde(skip)]
  pub example: Option<Id>,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct FolderFiles {
  pub verified: usize,
  pub full: usize,
  pub problems: BTreeMap<Id, LinkState>,
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  pub failed_members: BTreeMap<Id, String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FolderCheck {
  pub folder: Id,
  pub generation: Uuid,
  pub token: Uuid,
  /// Omit local directories from all responses.
  pub current_location: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub assigned_to: Option<Id>,
  #[serde(flatten)]
  pub working: FolderFiles,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub reference_only: Option<FolderFiles>,
}

impl FolderCheck {
  pub fn verified(&self) -> usize {
    self.working.verified + self.reference_only.as_ref().map_or(0, |f| f.verified)
  }
  pub fn full(&self) -> usize {
    self.working.full + self.reference_only.as_ref().map_or(0, |f| f.full)
  }
  pub fn unresolved(&self) -> usize {
    self.working.problems.len() + self.reference_only.as_ref().map_or(0, |f| f.problems.len())
  }
  pub fn eligible(&self, allow_missing: bool) -> bool {
    self.assigned_to.is_none()
      && (self.unresolved() == 0
        || (allow_missing
          && self.verified() > 0
          && self
            .working
            .problems
            .values()
            .chain(self.reference_only.iter().flat_map(|r| r.problems.values()))
            .all(|v| *v == LinkState::Missing)))
  }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Original<'a> {
  folder: &'a Id,
  path: &'a str,
  identity: Option<(u64, &'a str, Option<&'a str>)>,
  table: bool,
}

fn originals(project: &Project) -> impl Iterator<Item = (&Id, &Media, Original<'_>)> {
  project.entries().filter_map(|(id, entry)| {
    let Object::Media(m) = &entry.object else {
      return None;
    };
    let folder = m.folder.as_ref()?;
    let key = Original {
      folder,
      path: &m.path,
      table: matches!(m.media, MediaKind::Lut3d { .. }),
      identity: m
        .identity
        .as_ref()
        .map(|s| (s.bytes, s.sample_sha256.as_str(), s.sha256.as_deref())),
    };
    Some((id, m, key))
  })
}

// A key has no project-local media ID. Renaming the entry or importing
// the same original twice does not require a second read of the file.
fn visit<'a>(
  project: &'a Project,
  reference: Option<&'a Project>,
  folder: Option<&Id>,
  mut record: impl FnMut(&Id, &Id, &Media, bool),
) {
  let mut checked = BTreeSet::new();
  for (state, earlier) in [(Some(project), false), (reference, true)] {
    let Some(graph) = state else { continue };
    for (id, media, key) in originals(graph) {
      let root = key.folder;
      if folder.is_none_or(|f| f == root) && checked.insert(key) {
        record(root, id, media, earlier);
      }
    }
  }
}

impl Folders {
  pub fn summary(&self, project: &Project) -> Vec<FolderSummary> {
    self.summary_with(project, None)
  }

  pub fn summary_with(&self, project: &Project, reference: Option<&Project>) -> Vec<FolderSummary> {
    let row = |id: &Id| FolderSummary {
      id: id.clone(),
      connected: self.paths.contains_key(id),
      network: self
        .directory(id)
        .is_some_and(review_media::is_network_folder),
      files: 0,
      reference_only: 0,
      example: None,
    };
    let mut counts: BTreeMap<_, _> = self.paths.keys().map(|id| (id.clone(), row(id))).collect();
    visit(project, reference, None, |root, id, _, earlier| {
      let item = counts.entry(root.clone()).or_insert_with(|| row(root));
      if earlier {
        item.reference_only += 1
      } else {
        item.files += 1
      }
      if item.example.is_none() {
        item.example = Some(id.clone());
      }
    });
    counts.into_values().collect()
  }

  pub(super) fn check(
    &self,
    token: Uuid,
    folder: &Id,
    target: &MediaRoot,
    project: &Project,
    reference: Option<&Project>,
    current: &dyn Fn() -> bool,
  ) -> Result<FolderCheck> {
    let mapped = self.identify(target.primary());
    let mut check = FolderCheck {
      folder: folder.clone(),
      token,
      generation: self.generation,
      current_location: mapped.as_ref() == Some(folder),
      assigned_to: mapped.filter(|id| id != folder),
      working: FolderFiles::default(),
      reference_only: None,
    };
    let stopped = std::cell::Cell::new(false);
    let current = || {
      stopped.set(stopped.get() || !current());
      !stopped.get()
    };
    visit(project, reference, Some(folder), |_, id, m, earlier| {
      if !current() {
        return;
      }
      let group = if earlier {
        check.reference_only.get_or_insert_default()
      } else {
        &mut check.working
      };
      group.verify(id, m, target, &current);
    });
    if !current() {
      return Err(Error::Invalid("Folder check cancelled"));
    }
    Ok(check)
  }
}

impl FolderFiles {
  fn verify(&mut self, id: &Id, media: &Media, target: &MediaRoot, current: &dyn Fn() -> bool) {
    let Some(saved) = &media.identity else {
      self.problems.insert(id.clone(), LinkState::Unverified);
      return;
    };
    let full = saved.sha256.is_some();
    match target.verify_while(media, &media.path, full, current) {
      Ok(()) => {
        self.verified += 1;
        self.full += usize::from(full);
      }
      Err(e) => {
        let kind = match e.downcast_ref::<std::io::Error>() {
          Some(err) if err.kind() == std::io::ErrorKind::NotFound => LinkState::Missing,
          Some(_) => LinkState::Unreadable,
          None => LinkState::Different,
        };
        if let Some(failure) = e.downcast_ref::<review_media::FrameFailure>() {
          self.failed_members.insert(id.clone(), failure.path.clone());
        }
        self.problems.insert(id.clone(), kind);
      }
    }
  }
}
