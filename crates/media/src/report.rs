//! Resolve a project against one granted folder without changing either.
//! Location, byte count and sampled content are separate checks. Searching
//! for matches uses bounded samples for recordings and full digests for LUTs.
use crate::{FrameRun, MediaRoot};
use anyhow::{Context, Result, ensure};
use review_core::{FrameSequence, Id, MediaKind, NumberedPng, Object, Project, SourceIdentity};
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
  /// Keep the first locator for relinking. Report the missing or changed
  /// member separately so a broken middle frame can be found by name.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub failed_member: Option<String>,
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
  /// Contiguous suggestions in the selected folder. Keep stills available
  /// separately until a person or agent explicitly chooses a range.
  pub frame_runs: Vec<FrameRun>,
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

type Samples = BTreeMap<(Option<Id>, String, bool), Option<SourceIdentity>>;

impl MediaRoot {
  fn file_state(
    &self,
    path: &str,
    saved: Option<&SourceIdentity>,
    full: bool,
    samples: &mut Samples,
    current: &impl Fn() -> bool,
  ) -> LinkState {
    let result = self.resolve_stamped(path).map(|(_, stamp)| stamp.len);
    let bytes = match result {
      Ok(bytes) => bytes,
      Err(e)
        if e
          .downcast_ref::<std::io::Error>()
          .is_some_and(crate::location::missing) =>
      {
        return LinkState::Missing;
      }
      Err(_) => return LinkState::Unreadable,
    };
    let Some(saved) = saved else {
      return LinkState::Unverified;
    };
    if bytes != saved.bytes {
      return LinkState::Different;
    }
    match samples
      .entry((self.folder_id().cloned(), path.to_owned(), full))
      .or_insert_with(|| self.read_identity_while(path, full, current).ok())
    {
      Some(actual) if actual.sample_sha256 != saved.sample_sha256 => LinkState::Different,
      Some(actual) if full && actual.sha256 != saved.sha256 => LinkState::Different,
      Some(_) if full => LinkState::Full,
      Some(_) => LinkState::Sample,
      None => LinkState::Unreadable,
    }
  }

  fn frame_state(
    &self,
    frames: &FrameSequence,
    name: NumberedPng<'_>,
    full: bool,
    samples: &mut Samples,
    current: &impl Fn() -> bool,
  ) -> Result<(LinkState, Option<String>)> {
    let mut state = LinkState::Unverified;
    for (i, saved) in frames.members.iter().enumerate() {
      ensure!(current(), "media scan cancelled");
      let path = name.member(i).context("frame number overflow")?;
      state = self.file_state(&path, Some(saved), full, samples, current);
      if state.offline() {
        return Ok((state, Some(path)));
      }
    }
    Ok((state, None))
  }

  /// Match a range inside a longer render even if the numbering changed.
  /// Reuse matching prefixes after a miss or an overlap. A long transparent
  /// hold should require one scan, not a fresh read at each possible start.
  fn find_renders(
    &self,
    runs: &[FrameRun],
    frames: &FrameSequence,
    samples: &mut Samples,
    current: &impl Fn() -> bool,
    mut matched: impl FnMut(String, Option<String>),
  ) -> Result<()> {
    let saved = &frames.members;
    let count = saved.len();
    ensure!(count > 0, "empty render");
    let mut fallback = vec![0; count];
    for i in 1..count {
      let mut n = fallback[i - 1];
      while n > 0 && saved[i] != saved[n] {
        n = fallback[n - 1];
      }
      fallback[i] = n + usize::from(saved[i] == saved[n]);
    }
    for run in runs.iter().filter(|r| r.count >= count) {
      let name = NumberedPng::parse(&run.path).context("expected a numbered PNG")?;
      let mut n = 0;
      let mut covered = 0;
      for i in 0..run.count {
        ensure!(current(), "media scan cancelled");
        let file = name.member(i).context("frame number overflow")?;
        loop {
          if self.file_state(&file, Some(&saved[n]), true, samples, current) == LinkState::Full {
            n += 1;
            break;
          }
          if n == 0 {
            break;
          }
          n = fallback[n - 1];
        }
        if n == count {
          let begin = i + 1 - count;
          let mut first = name.member(begin);
          for j in begin.max(covered)..=i {
            matched(
              name.member(j).context("frame number overflow")?,
              first.take(),
            );
          }
          covered = i + 1;
          n = fallback[n - 1];
        }
      }
    }
    Ok(())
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
    let mut missing_renders = BTreeMap::new();
    for (id, entry) in project.entries() {
      let Object::Media(media) = &entry.object else {
        continue;
      };
      ensure!(current(), "media scan cancelled");
      let local = self.folder_id() == media.folder.as_ref();
      let source = self.select(media.folder.as_ref());
      let (state, failed_member) = if let MediaKind::Frames(frames) = &media.media {
        let name = NumberedPng::parse(&media.path).context("expected a numbered PNG")?;
        if local {
          for i in 0..frames.members.len() {
            saved_paths.insert(name.member(i).context("frame number overflow")?);
          }
        }
        source.frame_state(frames, name, false, &mut samples, &current)?
      } else {
        if local {
          saved_paths.insert(media.path.clone());
        }
        (
          source.file_state(
            &media.path,
            media.identity.as_ref(),
            matches!(media.media, MediaKind::Lut3d { .. }),
            &mut samples,
            &current,
          ),
          None,
        )
      };
      if state.offline()
        && let Some(identity) = &media.identity
      {
        let key = match &media.media {
          MediaKind::Frames(frames) => {
            let key = format!(
              "sha256:{}",
              identity
                .sha256
                .as_deref()
                .context("missing render digest")?
            );
            missing_renders.insert(key.clone(), frames);
            key
          }
          MediaKind::Lut3d { .. } => {
            table_sizes.insert(identity.bytes);
            wanted_sizes.insert(identity.bytes);
            format!("sha256:{}", identity.sha256.as_deref().unwrap_or_default())
          }
          _ => {
            wanted_sizes.insert(identity.bytes);
            identity.sample_sha256.clone()
          }
        };
        report.candidates.entry(key).or_default();
      }
      report.sources.insert(
        id.clone(),
        Link {
          folder: media.folder.clone(),
          path: media.path.clone(),
          state,
          failed_member,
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
        if io.kind() == std::io::ErrorKind::Interrupted {
          return Err(e);
        }
        report.folder_problem = Some(if crate::location::missing(io) {
          LinkState::Missing
        } else {
          LinkState::Unreadable
        });
        return Ok(report);
      }
    };
    let runs = if missing_renders.is_empty() {
      vec![]
    } else {
      FrameRun::ranges(paths.iter().map(|(path, _)| path.as_str()), 1)
    };
    for (key, frames) in missing_renders {
      let matches = report.candidates.get_mut(&key).expect("offline render");
      self.find_renders(&runs, frames, &mut samples, &current, |path, first| {
        if let Some(start) = first {
          matches.push(start);
        }
        saved_paths.insert(path);
      })?;
      matches.sort();
    }
    for (path, listed) in paths {
      ensure!(current(), "media scan cancelled");
      let Some(bytes) = listed.or_else(|| self.resolve_stamped(&path).ok().map(|(_, s)| s.len))
      else {
        report.unreadable.push(path);
        continue;
      };
      if wanted_sizes.contains(&bytes) {
        let full = table_sizes.contains(&bytes) && crate::cube::supported(path.as_ref());
        let Some(identity) = samples
          .get(&(self.folder_id().cloned(), path.clone(), full))
          .cloned()
          .unwrap_or_else(|| self.read_identity_while(&path, full, &current).ok())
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
    ensure!(current(), "media scan cancelled");
    report.frame_runs = FrameRun::find(report.available.iter().map(|file| file.path.as_str()));
    Ok(report)
  }
}
