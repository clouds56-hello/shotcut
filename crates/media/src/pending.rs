//! Defer the inexpensive filesystem recheck until every item in a
//! transaction has finished reading. No local receipt enters the project.
use crate::{MediaRoot, identity::Stamp};
use anyhow::{Context, Result, ensure};
use review_core::{Media, MediaKind, NumberedPng};
use std::{borrow::Cow, path::PathBuf};

#[must_use = "finish the file checks before committing the import"]
pub struct PendingMedia {
  root: MediaRoot,
  media: Media,
  files: Vec<(PathBuf, Stamp)>,
}

impl PendingMedia {
  pub(crate) fn new(root: &MediaRoot, media: Media, files: Vec<(PathBuf, Stamp)>) -> Self {
    Self {
      root: root.clone(),
      media,
      files,
    }
  }

  /// The logical locator must still resolve to the same file in the same
  /// folder. Only metadata is read in this final pass, even for a movie.
  pub fn finish_while(self, mut current: impl FnMut() -> bool) -> Result<Media> {
    let pattern = match &self.media.media {
      MediaKind::Frames(frames) => {
        ensure!(
          self.files.len() == frames.members.len() && !self.files.is_empty(),
          "incomplete render import"
        );
        Some(NumberedPng::parse(&self.media.path).context("expected a numbered PNG")?)
      }
      _ => {
        ensure!(self.files.len() == 1, "incomplete file import");
        None
      }
    };
    for (i, (file, stamp)) in self.files.into_iter().enumerate() {
      ensure!(current(), "media import cancelled");
      let path = match pattern {
        Some(first) => Cow::Owned(first.member(i).context("frame number overflow")?),
        None => Cow::Borrowed(self.media.path.as_str()),
      };
      let resolved = self.root.resolve(&path)?;
      ensure!(
        resolved == file
          && Stamp::from(
            resolved
              .metadata()
              .with_context(|| format!("check source '{path}'"))?
          ) == stamp,
        "source '{path}' changed during import"
      );
    }
    Ok(self.media)
  }
}
