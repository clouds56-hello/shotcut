use crate::{Error, Result, Session};
use review_core::{Edit, Id, Media, Object, Project, Time};
use review_media::{Engine, MediaRoot};
use review_store::Origin;
use review_store::{Actor, Snapshot, Status};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

pub(crate) fn inspection_size(
  size: review_core::Size,
  edge: Option<u32>,
) -> Result<review_core::Size> {
  match edge {
    Some(limit) if (2..=8192).contains(&limit) && limit % 2 == 0 => {
      Ok(review_media::preview_size(size, limit))
    }
    Some(_) => Err(Error::Invalid(
      "preview edge must be even between 2 and 8192",
    )),
    None => Ok(size),
  }
}

/// A user or agent can tie the selection to a particular local folder map.
/// The working token continues to protect the authored project separately.
#[derive(Clone, Copy, Debug)]
pub struct MediaWrite {
  pub actor: Actor,
  pub token: Uuid,
  pub folder_generation: Option<Uuid>,
  pub full: bool,
}

/// A caller may cancel up to and including the final commit request.
/// The counter covers physical files, including individual render frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportStep {
  Checking(usize),
  Commit,
}

#[derive(Clone, Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImportItem {
  pub id: Id,
  pub name: String,
  pub path: String,
  pub folder: Option<Id>,
  pub frames: Option<review_media::FrameRange>,
}

impl ImportItem {
  /// Number of physical files the reader and the final metadata pass visit.
  pub fn file_count(items: &[Self]) -> Result<usize> {
    if items.is_empty() {
      return Err(Error::Invalid("Choose at least one file"));
    }
    items.iter().try_fold(0usize, |count, item| {
      let n = item.frames.map_or(1, |range| range.count);
      if n == 0 {
        return Err(Error::Invalid("Empty render range"));
      }
      count.checked_add(n).ok_or(Error::Invalid("Too many files"))
    })
  }
}

fn source<'a>(project: &'a Project, id: &Id) -> Result<&'a Media> {
  match &project.get(id)?.object {
    Object::Media(media) => Ok(media),
    _ => Err(Error::Invalid("expected a media ID")),
  }
}

impl Session {
  pub(crate) fn primary_root(&self) -> Result<MediaRoot> {
    Ok(MediaRoot::configured(
      self
        .media_root
        .as_deref()
        .ok_or(Error::Path("--media-root"))?,
    )?)
  }

  pub(crate) fn root(&self) -> Result<MediaRoot> {
    self.root_for(false)
  }

  pub(crate) fn root_for(&self, historical: bool) -> Result<MediaRoot> {
    let root = self.primary_root()?;
    let id = if !historical && self.working.as_ref().is_some_and(|p| p.is_file()) {
      self.work()?.status()?.project
    } else if self.project.as_ref().is_some_and(|p| p.is_file()) {
      self.history()?.project_id()?
    } else {
      return Ok(root);
    };
    Ok(self.folder_store(id).load()?.bind(root))
  }

  pub(crate) fn checked(&self, token: Uuid) -> Result<Snapshot> {
    let state = self.work()?.state()?;
    if state.status.token != token {
      return Err(
        review_store::Error::Stale {
          current: state.status.token,
        }
        .into(),
      );
    }
    Ok(state)
  }

  pub(crate) fn versioned(&self, revision: Option<Uuid>) -> Result<(Origin, Project)> {
    Ok(match revision {
      Some(revision) => (
        Origin::Revision { revision },
        self.history()?.revision(revision)?,
      ),
      None => {
        let snapshot = self.work()?.state()?;
        (
          Origin::Working {
            token: snapshot.status.token,
          },
          snapshot.project,
        )
      }
    })
  }

  pub(crate) fn media_report(&self, revision: Option<Uuid>, folder: Option<&Id>) -> Result<Value> {
    let (from, project) = self.versioned(revision)?;
    Ok(
      json!({"from": from, "folder":folder, "report": self.root_for(revision.is_some())?.select(folder).report(&project)?}),
    )
  }

  fn selected_root(
    &self,
    options: MediaWrite,
    state: &Snapshot,
    external: bool,
  ) -> Result<(MediaRoot, Option<Uuid>)> {
    let root = self.primary_root()?;
    if !external {
      return Ok((root, None));
    }
    let folders = self.folder_store(state.status.project).load()?;
    if options
      .folder_generation
      .is_some_and(|expected| expected != folders.generation)
    {
      return Err(Error::Invalid(
        "Folder locations changed. Refresh the selection.",
      ));
    }
    Ok((folders.bind(root), Some(folders.generation)))
  }

  fn apply_media(
    &self,
    options: MediaWrite,
    state: &Snapshot,
    generation: Option<Uuid>,
    batch: &[Edit],
  ) -> Result<Status> {
    let _lock = generation
      .map(|expected| self.folder_store(state.status.project).guard(expected))
      .transpose()?;
    Ok(
      self
        .work()?
        .apply(options.token, options.actor, batch)?
        .status,
    )
  }

  /// The local caller supplies the actor. Wire requests always use Agent.
  pub fn import_media(&self, options: MediaWrite, items: &[ImportItem]) -> Result<Status> {
    self.import_media_while(options, items, |_| true)
  }

  pub fn import_media_while(
    &self,
    options: MediaWrite,
    items: &[ImportItem],
    mut accept: impl FnMut(ImportStep) -> bool,
  ) -> Result<Status> {
    let state = self.checked(options.token)?;
    let (root, generation) =
      self.selected_root(options, &state, items.iter().any(|i| i.folder.is_some()))?;
    let total = ImportItem::file_count(items)?;
    let mut pending = Vec::with_capacity(items.len());
    let mut complete = 0usize;
    for item in items {
      let selected = root.select(item.folder.as_ref());
      let media = match item.frames {
        Some(range) => selected.prepare_frames_while(&item.path, range, |position| {
          accept(ImportStep::Checking(complete + position))
        }),
        None => {
          if !accept(ImportStep::Checking(complete)) {
            return Err(Error::Invalid("Import cancelled"));
          }
          selected.prepare_file(&item.path, options.full)
        }
      }
      .map_err(|err| err.context(format!("Could not import '{}'", item.path)))?;
      complete += item.frames.map_or(1, |range| range.count);
      pending.push(media);
    }
    // Sources from the first item may have changed while reading the last.
    let mut batch = Vec::with_capacity(items.len());
    for (item, receipt) in items.iter().zip(pending) {
      let media = receipt
        .finish_while(|| accept(ImportStep::Checking(total)))
        .map_err(|err| err.context(format!("Could not import '{}'", item.path)))?;
      batch.push(Edit::Create {
        id: item.id.clone(),
        name: item.name.clone(),
        object: Object::Media(media),
      });
    }
    if !accept(ImportStep::Commit) {
      return Err(Error::Invalid("Import cancelled"));
    }
    self.apply_media(options, &state, generation, &batch)
  }

  pub(crate) fn verify(
    &self,
    id: &Id,
    path: Option<String>,
    folder: Option<Id>,
    full: bool,
    revision: Option<Uuid>,
  ) -> Result<Value> {
    let state = self.snapshot(revision)?;
    let input = source(&state, id)?;
    let full = full || matches!(input.media, review_core::MediaKind::Lut3d { .. });
    let folder = if path.is_none() {
      folder.as_ref().or(input.folder.as_ref())
    } else {
      folder.as_ref()
    };
    let path = path.as_deref().unwrap_or(&input.path);
    self
      .root_for(revision.is_some())?
      .select(folder)
      .verify(input, path, full)?;
    Ok(json!({"id":id,"folder":folder,"path":path,"match":if full{"full"}else{"sample"}}))
  }

  pub fn relink_media(
    &self,
    options: MediaWrite,
    id: &Id,
    folder: Option<Id>,
    path: String,
  ) -> Result<Status> {
    let state = self.checked(options.token)?;
    let (root, generation) = self.selected_root(options, &state, folder.is_some())?;
    let mut input = source(&state.project, id)?.clone();
    root.select(folder.as_ref()).verify(
      &input,
      &path,
      options.full || input.identity.as_ref().is_some_and(|i| i.sha256.is_some()),
    )?;
    input.folder = folder;
    input.path = path;
    let batch = [Edit::Replace {
      id: id.clone(),
      object: Object::Media(input),
    }];
    self.apply_media(options, &state, generation, &batch)
  }

  pub(crate) fn measure_color(
    &self,
    sequence: &Id,
    at: Time,
    from: Origin,
    without: Option<review_core::GradeTarget>,
    preview_edge: Option<u32>,
  ) -> Result<Value> {
    let version = self.read_version(&from)?;
    let mut project = version.project;
    if let Some(grade) = &without {
      let mut bypass = project
        .get(&grade.owner)?
        .object
        .grade(&grade.pass)
        .ok_or(Error::Invalid("unknown grade to bypass"))?
        .clone();
      bypass.amount = 0.;
      // An authored mix curve otherwise overrides zero during evaluation.
      bypass
        .curves
        .retain(|c| c.property != review_core::GradeProperty::Amount);
      project = project.edit(&[Edit::SetGrade {
        id: grade.owner.clone(),
        pass: grade.pass.clone(),
        grade: Box::new(bypass),
      }])?;
    }
    let sample = project.frame(sequence, at)?;
    let size = inspection_size(sample.size, preview_edge)?;
    let root = self
      .folder_store(version.project_id)
      .load()?
      .bind(self.primary_root()?);
    let mut engine = Engine::new(root)?;
    let image = engine.render(&project, &sample, size)?;
    let report = engine.renderer.measure_color(&image)?;
    Ok(
      json!({"from":from,"base":version.base,"at":at,"sequence":sequence,"without":without,"grades":sample.grade_uses(),"report":report}),
    )
  }

  pub(crate) fn measure_audio(
    &self,
    sequence: &Id,
    from: Origin,
    span: Option<review_core::Span>,
  ) -> Result<Value> {
    use review_media::{Mixer, SAMPLE_RATE};
    let version = self.read_version(&from)?;
    let project = &version.project;
    let root = self
      .folder_store(version.project_id)
      .load()?
      .bind(self.primary_root()?);
    let duration = project
      .duration(sequence)?
      .ok_or(Error::Invalid("expected a sequence"))?;
    let span = span.unwrap_or(review_core::Span {
      start: Time::ZERO,
      duration,
    });
    let end = span
      .end()
      .map_err(|_| Error::Invalid("invalid mix interval"))?;
    if span.duration == Time::ZERO || end > duration {
      return Err(Error::Invalid("mix interval must lie inside the sequence"));
    }
    let frame = |t: Time| {
      t.units_ceil(SAMPLE_RATE)
        .map_err(|_| Error::Invalid("mix timestamp is out of range"))
    };
    let range = frame(span.start)?..frame(end)?;
    if range.is_empty() {
      return Err(Error::Invalid("mix interval contains no samples"));
    }
    let report = Mixer::new(&root, project, sequence)?.measure(range)?;
    Ok(json!({"from":from,"base":version.base,"sequence":sequence,"report":report}))
  }
}
