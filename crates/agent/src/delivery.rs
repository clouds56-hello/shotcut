//! A movie can be matched or recovered from an explicitly selected local
//! file. Server requests cannot grant access to an arbitrary destination.
use super::{Error, Origin, Result, Session};
use review_core::{Id, SourceIdentity, Time};
use review_media::{Engine, encode, save_png};
use review_store::{Delivery, Encoding, History, HistoryInfo};
use serde_json::{Value, json};
use std::path::Path;
use uuid::Uuid;

pub(crate) struct SourceOptions {
  pub layer: Option<Id>,
  pub suggested: bool,
  pub panorama: Option<review_core::Camera>,
  pub free_look: bool,
  pub gate: Option<review_core::Size>,
  pub preview_edge: Option<u32>,
}

fn quick_match(record: &Delivery, input: &SourceIdentity) -> bool {
  record.identity.bytes == input.bytes && record.identity.sample_sha256 == input.sample_sha256
}

/// Export policy for a single movie. The default follows the presence
/// of a project file. A working file alone can still render independently.
#[derive(Clone, Copy, Debug, Default)]
pub struct MovieOptions {
  pub hardware: bool,
  pub record: Option<bool>,
  pub full: bool,
}

#[derive(Debug, serde::Serialize)]
pub struct ExportedMovie {
  pub from: Origin,
  pub base: Uuid,
  pub sequence: Id,
  pub output: review_media::Movie,
  pub identity: SourceIdentity,
  pub delivery: Option<Delivery>,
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

impl MatchedMovie {
  /// Follow completed exports in the same project without reading the
  /// selected movie on every update. True means a new candidate needs a
  /// full digest we did not collect when the user selected the file.
  pub fn refresh_completed(&mut self, info: &HistoryInfo) -> Result<bool> {
    if info.project != self.project {
      return Err(Error::Invalid(
        "the selected movie belongs to another project",
      ));
    }
    let mut pending = self
      .matches
      .iter()
      .filter(|m| !m.complete)
      .map(|m| m.delivery.id)
      .collect::<std::collections::BTreeSet<_>>();
    let mut completed = Vec::new();
    let mut needs_full = false;
    for delivery in &info.deliveries {
      pending.remove(&delivery.id);
      if quick_match(delivery, &self.identity) {
        needs_full |= delivery.identity.sha256.is_some() && self.identity.sha256.is_none();
        if let Some(found) = self.verified(delivery, true) {
          completed.push(found);
        }
      }
    }
    self.matches.retain(|m| pending.contains(&m.delivery.id));
    self.matches.extend(completed);
    self.rank();
    Ok(needs_full)
  }

  // Only called for candidates that passed the sampled check.
  fn verified(&self, delivery: &Delivery, complete: bool) -> Option<MovieMatch> {
    let strength = if delivery.identity.sha256.is_some() {
      if delivery.identity.sha256 != self.identity.sha256 {
        return None;
      }
      MatchStrength::Full
    } else {
      MatchStrength::Sample
    };
    Some(MovieMatch {
      delivery: delivery.clone(),
      complete,
      strength,
    })
  }

  /// Keep playable results ahead of pending publications. Within each
  /// group prefer the strongest verification, then the newest recording.
  pub fn rank(&mut self) {
    self.matches.sort_by_key(|r| {
      (
        !r.complete,
        r.strength != MatchStrength::Full,
        std::cmp::Reverse(r.delivery.created_ms),
      )
    });
  }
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
  let mut found = MatchedMovie {
    project,
    identity,
    matches: Vec::new(),
  };
  for (delivery, complete) in candidates {
    if let Some(item) = found.verified(&delivery, complete) {
      found.matches.push(item);
    }
  }
  found.rank();
  Ok(found)
}

impl Session {
  fn destination(&self, extension: &str) -> Result<&Path> {
    let target = self.output.as_deref().ok_or(Error::Path("--output"))?;
    if !target
      .extension()
      .and_then(|v| v.to_str())
      .is_some_and(|s| s.eq_ignore_ascii_case(extension))
    {
      return Err(Error::Invalid("use .png for a still or .mp4 for a movie"));
    }
    Ok(target)
  }

  pub(crate) fn render_source(
    &self,
    id: &Id,
    from: Origin,
    at: Time,
    options: SourceOptions,
  ) -> Result<Value> {
    let SourceOptions {
      layer,
      suggested,
      panorama,
      free_look,
      gate,
      preview_edge,
    } = options;
    let target = self.destination("png")?;
    let version = self.read_version(&from)?;
    let project = &version.project;
    if free_look && panorama.is_none() {
      return Err(Error::Invalid("free_look requires a panorama camera"));
    }
    let picture = if let Some(camera) = panorama {
      if layer.is_some() || suggested {
        return Err(Error::Invalid(
          "a panorama view cannot use a layer or a camera suggestion",
        ));
      }
      let mut picture = project.source_picture(id, at)?;
      let review_core::Content::Panorama { view, .. } = &mut picture.content else {
        return Err(Error::Invalid(
          "choose a panorama recording, trim or shooting camera",
        ));
      };
      if free_look {
        if camera.panorama().is_some_and(|lens| lens.follow.is_some()) {
          return Err(Error::Invalid(
            "free_look cannot follow a person or heading",
          ));
        }
        *view = review_core::PanoramaView::FreeLook;
      }
      if let Some(size) = gate {
        if !(1..=16384).contains(&size.width) || !(1..=16384).contains(&size.height) {
          return Err(Error::Invalid(
            "panorama gate dimensions must be between 1 and 16384",
          ));
        }
        picture.size = size;
      }
      picture.camera = project.panorama_view_in(
        camera.checked_panorama(id, picture.camera.projection)?,
        &picture.content,
        picture.size,
      )?;
      picture
    } else if let Some(part) = &layer {
      if gate.is_some() || suggested {
        return Err(Error::Invalid(
          "a placed model has its own inspection camera",
        ));
      }
      project.instance_picture(id, part, at)?
    } else if suggested {
      project.suggested_picture(id, at, gate)?
    } else {
      if gate.is_some() {
        return Err(Error::Invalid("gate requires a suggested camera"));
      }
      project.source_picture(id, at)?
    };
    let size = crate::media::inspection_size(picture.size, preview_edge)?;
    let root = self
      .folder_store(version.project_id)
      .load()?
      .bind(self.primary_root()?);
    let mut engine = Engine::new(root)?;
    let image = engine.picture(project, &picture, size)?;
    let angles = image.panorama_gate(&picture).map(|gate| gate.angles());
    let pixels = engine.renderer.capture(&image)?;
    save_png(&pixels, target)?;
    Ok(
      json!({"from":from,"base":version.base,"id":id,"layer":layer,"suggested":suggested,
      "gate":picture.size,"camera":picture.camera,"panorama_angles":angles,"output":{"at":at,"size":pixels.size}}),
    )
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

  /// Pin the input, render to a private file and publish the movie and
  /// its optional history entry using the same path as the JSON command.
  pub fn export_movie(
    &self,
    sequence: &Id,
    from: Origin,
    options: MovieOptions,
  ) -> Result<ExportedMovie> {
    let MovieOptions {
      hardware,
      record,
      full,
    } = options;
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
    Ok(ExportedMovie {
      from,
      base: version.base,
      sequence: sequence.clone(),
      output: details,
      identity,
      delivery,
    })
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
