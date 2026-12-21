//! A movie can be matched or recovered from an explicitly selected local
//! file. Server requests cannot grant access to an arbitrary destination.
use super::{Error, Origin, Result, Session};
use review_core::{Id, SourceIdentity, Time};
use review_media::{Engine, encode, save_png};
use review_store::{Delivery, Encoding, History};
use serde_json::{Value, json};
use std::path::Path;
use uuid::Uuid;

fn quick_match(record: &Delivery, input: &SourceIdentity) -> bool {
  record.identity.bytes == input.bytes && record.identity.sample_sha256 == input.sample_sha256
}

#[derive(Debug, serde::Serialize)]
pub struct MatchedMovie {
  pub project: Uuid,
  pub identity: SourceIdentity,
  pub matches: Vec<MovieMatch>,
}

#[derive(Debug, serde::Serialize)]
pub struct MovieMatch {
  pub delivery: Delivery,
  pub complete: bool,
  #[serde(rename = "match")]
  pub strength: MatchStrength,
}

#[derive(Clone, Copy, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MatchStrength {
  Sample,
  Full,
}

pub fn identify_movie(history: &History, path: &Path) -> Result<MatchedMovie> {
  let probe = review_media::file_identity(path, false)?;
  let (project, done, pending) = history.movie_records()?;
  let candidates = done
    .into_iter()
    .map(|d| (d, true))
    .chain(pending.into_iter().map(|d| (d, false)))
    .filter(|(entry, _)| quick_match(entry, &probe))
    .collect::<Vec<_>>();
  // Bounded reads suffice for a miss. Hash the complete file at most once
  // even if many matching exports have full digests.
  let identity = if candidates.iter().any(|(d, _)| d.identity.sha256.is_some()) {
    let current = review_media::file_identity(path, true)?;
    if current.bytes != probe.bytes || current.sample_sha256 != probe.sample_sha256 {
      return Err(Error::Invalid("movie changed during the check"));
    }
    current
  } else {
    probe
  };
  let mut matches = Vec::new();
  for (delivery, complete) in candidates {
    let strength = if delivery.identity.sha256.is_some() {
      if delivery.identity.sha256 != identity.sha256 {
        continue;
      }
      MatchStrength::Full
    } else {
      MatchStrength::Sample
    };
    matches.push(MovieMatch {
      delivery,
      complete,
      strength,
    });
  }
  Ok(MatchedMovie {
    project,
    identity,
    matches,
  })
}

impl Session {
  fn destination(&self, extension: &str) -> Result<&Path> {
    let target = self.output.as_deref().ok_or(Error::Path("--output"))?;
    if !target
      .extension()
      .and_then(|v| v.to_str())
      .is_some_and(|s| s.eq_ignore_ascii_case(extension))
    {
      return Err(Error::Invalid(
        "use .png for render_frame or .mp4 for export",
      ));
    }
    Ok(target)
  }

  pub(crate) fn still(&self, sequence: &Id, from: Origin, at: Time) -> Result<Value> {
    let target = self.destination("png")?;
    let version = self.read_version(&from)?;
    let root = self
      .folder_store(version.project_id)
      .load()?
      .bind(self.primary_root()?);
    let pixels = Engine::new(root)?.pixels(&version.project, sequence, at)?;
    save_png(&pixels, target)?;
    Ok(
      json!({"from":from,"base":version.base,"sequence":sequence,"output":{"at":at,"size":pixels.size}}),
    )
  }

  pub(crate) fn movie(
    &self,
    sequence: &Id,
    from: Origin,
    hardware: bool,
    record: Option<bool>,
    full: bool,
  ) -> Result<Value> {
    let target = self.destination("mp4")?;
    let version = self.read_version(&from)?;
    let capture = if record.unwrap_or(self.project.is_some()) {
      let history = self.history()?;
      let input = history.prepare_delivery(&version, &from, sequence)?;
      Some((history, input))
    } else {
      None
    };
    let root = self
      .folder_store(version.project_id)
      .load()?
      .bind(self.primary_root()?);
    let staged = encode(root, &version.project, sequence, target, hardware)?;
    let details = staged.details();
    let identity = staged.identity(full)?;
    let pending = if let Some((history, input)) = capture {
      let item = history.stage_delivery(
        input,
        Encoding {
          frames: details.frames,
          samples: details.samples,
          identity: identity.clone(),
          hardware_required: hardware,
        },
      )?;
      Some((history, item))
    } else {
      None
    };
    if let Err(error) = staged.publish() {
      if let Some((history, item)) = &pending {
        history.abandon_delivery(item)?;
      }
      return Err(Error::Media(error));
    }
    let delivery = if let Some((history, item)) = pending {
      complete(&history, &item)?;
      Some(item)
    } else {
      None
    };
    Ok(json!({"from":from,"base":version.base,"sequence":sequence,
      "output":details,"identity":identity,"delivery":delivery}))
  }

  fn movie_path(&self) -> Result<&Path> {
    self.movie.as_deref().ok_or(Error::Path("--movie"))
  }

  pub(crate) fn match_movie(&self) -> Result<Value> {
    Ok(json!(identify_movie(&self.history()?, self.movie_path()?)?))
  }

  pub(crate) fn recover_movie(&self, id: Uuid) -> Result<Value> {
    let history = self.history()?;
    let item = history
      .deliveries(false)?
      .into_iter()
      .find(|d| d.id == id)
      .ok_or(review_store::Error::Delivery(id))?;
    recover_delivery(&history, &item, self.movie_path()?)?;
    Ok(json!(item))
  }
}

pub fn recover_delivery(history: &History, item: &Delivery, path: &Path) -> Result<()> {
  let actual = review_media::file_identity(path, item.identity.sha256.is_some())?;
  if actual != item.identity {
    return Err(Error::Invalid(
      "the selected movie does not match this pending export",
    ));
  }
  history.complete_delivery(item)?;
  Ok(())
}

fn complete(history: &History, delivery: &Delivery) -> Result<()> {
  history
    .complete_delivery(delivery)
    .map_err(|reason| Error::Pending {
      id: delivery.id,
      reason,
    })?;
  Ok(())
}
