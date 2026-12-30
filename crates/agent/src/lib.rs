//! JSON control protocol shared by the standalone CLI and the native application.
#![deny(unsafe_code)]

use review_core::{Edit, Id, Project, Time};
use review_store::{Actor, History, WorkingCopy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use uuid::Uuid;

mod collaboration;
mod folders;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod windows;
pub use folders::{
  FolderCheck, FolderFiles, FolderStore, FolderSummary, Folders, default_locations,
};
mod delivery;
pub use delivery::{
  ExportedMovie, MatchStrength, MatchedMovie, MovieMatch, MovieOptions, identify_movie,
  recover_delivery,
};
mod imports;
pub mod operations;
pub use imports::{ImportPhase, ImportReport, ImportTask};
mod media;
mod panorama;
mod proxies;
pub use proxies::{
  InterruptedJob, LocalProxies, ProxyCoverage, ProxyPiece, ProxyPlan, ProxyProgress, ProxyRemoval,
  ProxyReport, ProxyStamp, ProxyStore, ProxySummary, ProxyTask, ProxyUsage,
};
mod response;
pub use media::{ImportItem, ImportStep, MediaWrite};
pub use review_store::Origin;
#[cfg(any(target_os = "macos", windows))]
pub mod transport;
pub use response::{Error, Response};

pub const MAX_REQUEST: usize = 16 * 1024 * 1024;
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Deserialize, strum::VariantNames)]
#[strum(serialize_all = "snake_case")]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
  Operations {
    #[serde(default)]
    prefix: String,
  },
  ReviewPoint {
    from: Origin,
    target: review_core::PointRequest,
  },
  Comment {
    from: Origin,
    target: review_core::PointRequest,
    text: String,
  },
  Threads {
    sequence: Option<Id>,
    resolved: Option<bool>,
    before: Option<i64>,
    limit: Option<usize>,
  },
  Thread {
    id: Uuid,
    before: Option<i64>,
    limit: Option<usize>,
  },
  Reply {
    id: Uuid,
    version: i64,
    text: String,
  },
  ResolveThread {
    id: Uuid,
    version: i64,
  },
  ReopenThread {
    id: Uuid,
    version: i64,
  },
  LocateThread {
    id: Uuid,
    from: Origin,
  },
  Proxies {},
  PlanProxies {
    token: Uuid,
    ids: Vec<Id>,
  },
  PrepareProxies {
    token: Uuid,
    ids: Vec<Id>,
  },
  ReclaimProxies {
    generation: Uuid,
    jobs: Vec<Uuid>,
  },
  ClearProxies {
    generation: Uuid,
    ids: Vec<Id>,
  },
  Folders {
    reference: Option<Origin>,
  },
  CheckFolder {
    reference: Option<Origin>,
    token: Uuid,
    folder: Id,
  },
  ConnectFolder {
    reference: Option<Origin>,
    token: Uuid,
    folder: Id,
    generation: Uuid,
    #[serde(default)]
    allow_missing: bool,
  },
  DisconnectFolder {
    token: Uuid,
    folder: Id,
    generation: Uuid,
  },
  AnalyzePanorama {
    id: Id,
    revision: Option<Uuid>,
    span: Option<review_core::Span>,
    #[serde(default)]
    reuse_people: bool,
  },
  ReconnectPanorama {
    id: Id,
    revision: Option<Uuid>,
    people: Vec<u32>,
    #[serde(default)]
    recover: bool,
  },
  ScanMedia {
    folder: Option<Id>,
  },
  FindSources {
    #[serde(default)]
    query: String,
    revision: Option<Uuid>,
    #[serde(default)]
    filter: review_core::SourceFilter,
    #[serde(default)]
    order: review_core::SourceOrder,
    #[serde(default)]
    include_usage: bool,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
  },
  MediaReport {
    folder: Option<Id>,
    revision: Option<Uuid>,
  },
  InspectMedia {
    folder: Option<Id>,
    path: String,
    #[serde(default)]
    full: bool,
  },
  Import {
    folder_generation: Option<Uuid>,
    token: Uuid,
    items: Vec<ImportItem>,
    #[serde(default)]
    full: bool,
  },
  VerifyMedia {
    folder: Option<Id>,
    id: Id,
    revision: Option<Uuid>,
    path: Option<String>,
    #[serde(default)]
    full: bool,
  },
  Relink {
    folder_generation: Option<Uuid>,
    folder: Option<Id>,
    token: Uuid,
    id: Id,
    path: String,
    #[serde(default)]
    full: bool,
  },
  MeasureColor {
    sequence: Id,
    at: Time,
    from: Origin,
    without: Option<review_core::GradeTarget>,
    preview_edge: Option<u32>,
  },
  MeasureAudio {
    sequence: Id,
    from: Origin,
    span: Option<review_core::Span>,
  },
  RenderSource {
    id: Id,
    layer: Option<Id>,
    at: Time,
    from: Origin,
    #[serde(default)]
    suggested: bool,
    panorama: Option<review_core::Camera>,
    #[serde(default)]
    free_look: bool,
    gate: Option<review_core::Size>,
    preview_edge: Option<u32>,
  },
  RenderFrame {
    sequence: Id,
    at: Time,
    from: Origin,
  },
  Export {
    sequence: Id,
    from: Origin,
    #[serde(default)]
    hardware: bool,
    record: Option<bool>,
    #[serde(default)]
    full: bool,
  },
  Deliveries {
    sequence: Option<Id>,
    #[serde(default)]
    pending: bool,
  },
  Delivery {
    id: Uuid,
  },
  CheckoutDelivery {
    id: Uuid,
  },
  MatchMovie {},
  RecoverMovie {
    id: Uuid,
  },
  Init {},
  History {},
  Checkout {
    revision: Uuid,
  },
  Checkpoint {
    name: Id,
    revision: Uuid,
  },
  Branch {
    name: Id,
    revision: Uuid,
  },
  Status {},
  State {
    revision: Option<Uuid>,
  },
  Events {
    #[serde(default)]
    after: i64,
  },
  Object {
    id: Id,
    revision: Option<Uuid>,
  },
  Uses {
    id: Id,
    revision: Option<Uuid>,
  },
  SoundRegions {
    sequence: Id,
    revision: Option<Uuid>,
  },
  Audio {
    sequence: Id,
    at: Time,
    revision: Option<Uuid>,
  },
  InputTiming {
    id: Id,
    layer: Option<Id>,
    at: Time,
    revision: Option<Uuid>,
  },
  CameraKeys {
    id: Id,
    revision: Option<Uuid>,
  },
  FramingRanges {
    id: Id,
    #[serde(default)]
    first_frame: u64,
    frames: Option<u16>,
    revision: Option<Uuid>,
  },
  PanoramaFraming {
    id: Id,
    person: u32,
    times: Vec<Time>,
    revision: Option<Uuid>,
  },
  PanoramaDefaults {
    #[serde(default)]
    preset: review_core::PanoramaPreset,
    #[serde(default)]
    correction: review_core::PanoramaCorrection,
    horizontal_fov: Option<f64>,
    target_height: Option<f64>,
    lead_room: Option<f64>,
    zoom: Option<f64>,
    gate: Option<review_core::Size>,
  },
  PlanPanorama {
    id: Id,
    keys: Vec<review_core::PanoramaKey>,
    #[serde(default)]
    preset: review_core::PanoramaPreset,
    #[serde(default)]
    correction: review_core::PanoramaCorrection,
    horizontal_fov: Option<f64>,
    target_height: Option<f64>,
    lead_room: Option<f64>,
    revision: Option<Uuid>,
  },
  ShotFramingAt {
    id: Id,
    at: Time,
    revision: Option<Uuid>,
  },
  CameraSuggestionAt {
    id: Id,
    at: Time,
    gate: Option<review_core::Size>,
    revision: Option<Uuid>,
  },
  LocateSource {
    id: Id,
    at: Time,
    revision: Option<Uuid>,
  },
  LayerControls {
    id: Id,
    layer: Id,
    at: Time,
    revision: Option<Uuid>,
  },
  SceneParts {
    scene: Id,
    revision: Option<Uuid>,
  },
  SceneTracks {
    scene: Id,
    branch: Option<Id>,
    sequence: Id,
    revision: Option<Uuid>,
  },
  FrameMember {
    id: Id,
    at: Time,
    revision: Option<Uuid>,
  },
  Occurrences {
    id: Id,
    revision: Option<Uuid>,
  },
  PictureInputs {
    id: Id,
    revision: Option<Uuid>,
  },
  Cuts {
    sequence: Id,
    revision: Option<Uuid>,
  },
  DescribeShots {
    sequence: Id,
    revision: Option<Uuid>,
    feature: Option<review_core::ShotFeature>,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
  },
  ColorAt {
    sequence: Option<Id>,
    source: Option<Id>,
    at: Time,
    revision: Option<Uuid>,
  },
  Frame {
    sequence: Id,
    at: Time,
    revision: Option<Uuid>,
  },
  MotionPath {
    scope: review_core::PathScope,
    target: Option<review_core::Anchor>,
    #[serde(default)]
    camera_only: bool,
    samples: Option<u16>,
    at: Option<Time>,
    revision: Option<Uuid>,
  },
  AnchorPoint {
    scene: Id,
    at: Time,
    target: review_core::Anchor,
    revision: Option<Uuid>,
  },
  Pose {
    scene: Id,
    at: Time,
    revision: Option<Uuid>,
  },
  Picture {
    shot: Id,
    at: Time,
    revision: Option<Uuid>,
  },
  DescribeChanges {
    from: Origin,
    to: Origin,
    sequence: Option<Id>,
    focus: Option<review_core::Address>,
  },
  PlanRebase {
    target: review_store::RebaseTarget,
    #[serde(default)]
    resolutions: Vec<review_core::Resolution>,
    focus: Option<review_core::Address>,
  },
  Rebase {
    target: review_store::RebaseTarget,
    #[serde(default)]
    resolutions: Vec<review_core::Resolution>,
  },
  Diff {
    revision: Option<Uuid>,
  },
  Apply {
    token: Uuid,
    edits: Vec<Edit>,
  },
  Undo {
    token: Uuid,
  },
  Redo {
    token: Uuid,
  },
  Restore {
    token: Uuid,
    revision: Uuid,
    objects: Vec<Id>,
  },
  Publish {
    token: Uuid,
    branch: Id,
    message: String,
  },
}

/// Paths are supplied by the process that opens the editor. A request sent
/// through a socket cannot redirect an edit to another document.
#[derive(Clone, Debug, Default)]
pub struct Session {
  pub project: Option<PathBuf>,
  pub working: Option<PathBuf>,
  pub media_root: Option<PathBuf>,
  pub output: Option<PathBuf>,
  pub movie: Option<PathBuf>,
  /// Both paths come from the host process. Socket payloads cannot supply either.
  pub locations: Option<PathBuf>,
  pub source_folder: Option<PathBuf>,
}

impl Session {
  fn project_path(&self) -> Result<&Path> {
    self.project.as_deref().ok_or(Error::Path("--project"))
  }

  fn working_path(&self) -> Result<&Path> {
    self.working.as_deref().ok_or(Error::Path("--working"))
  }

  fn history(&self) -> Result<History> {
    Ok(History::open(self.project_path()?)?)
  }
  fn work(&self) -> Result<WorkingCopy> {
    Ok(WorkingCopy::open(self.working_path()?)?)
  }

  pub fn snapshot(&self, revision: Option<Uuid>) -> Result<Project> {
    Ok(match revision {
      Some(at) => self.history()?.revision(at)?,
      None => self.work()?.state()?.project,
    })
  }

  pub fn respond(&self, bytes: &[u8]) -> Response {
    let data = self.parse(bytes).and_then(|request| self.execute(request));
    Response::from(data)
  }

  pub fn parse(&self, bytes: &[u8]) -> Result<Request> {
    operations::parse_request(bytes)
  }

  pub fn execute(&self, request: Request) -> Result<Value> {
    use Request::*;
    use review_store::ThreadChange;
    let actor = Actor::Agent;
    match request {
      Operations { prefix } => Ok(operations::list(&prefix, None)),
      ReviewPoint { from, target } => {
        value(self.read_version(&from)?.project.review_point(&target)?)
      }
      Comment { from, target, text } => {
        let source = self.read_version(&from)?;
        value(
          self
            .history()?
            .comment(&source, &from, &target, actor, &text)?,
        )
      }
      Threads {
        sequence,
        resolved,
        before,
        limit,
      } => value(self.history()?.threads(
        sequence.as_ref(),
        resolved,
        before,
        limit.unwrap_or(50),
      )?),
      Thread { id, before, limit } => {
        value(self.history()?.thread(id, before, limit.unwrap_or(50))?)
      }
      Reply { id, version, text } => value(self.history()?.change_thread(
        id,
        version,
        actor,
        ThreadChange::Reply(text),
      )?),
      ResolveThread { id, version } => value(self.history()?.change_thread(
        id,
        version,
        actor,
        ThreadChange::Resolve,
      )?),
      ReopenThread { id, version } => value(self.history()?.change_thread(
        id,
        version,
        actor,
        ThreadChange::Reopen,
      )?),
      LocateThread { id, from } => {
        let subject = self.history()?.thread(id, None, 1)?.head.subject;
        let current = self.read_version(&from)?;
        if current.project_id != subject.project {
          return Err(review_store::Error::Unrelated.into());
        }
        value(subject.point.locate(&current.project)?)
      }
      FindSources {
        query,
        revision,
        filter,
        order,
        include_usage,
        offset,
        limit,
      } => {
        filter.validate().map_err(Error::Invalid)?;
        if limit == Some(0) {
          return Err(Error::Invalid("source page size must be positive"));
        }
        let (from, project) = self.versioned(revision)?;
        let index = review_core::SourceIndex::new(&project);
        let terms = review_core::SearchTerms::new(&query);
        let uses = (include_usage || filter.needs_uses(order))
          .then(|| project.source_uses(filter.sequence.as_ref()))
          .transpose()?;
        let items = index
          .select(&terms, &filter, order, uses.as_ref())
          .map_err(Error::Invalid)?;
        let total = items.len();
        let start = offset.min(total);
        let end = start + limit.unwrap_or(total).min(total - start);
        let next = (end < total).then_some(end);
        Ok(
          json!({"from":from,"total":total,"offset":offset,"next":next, "items":&items[start..end]}),
        )
      }
      Proxies {} => value(
        self
          .proxy_store(self.work()?.status()?.project)
          .load()?
          .summary,
      ),
      PlanProxies { token, ids } => value(self.plan_proxies(token, &ids)?),
      PrepareProxies { token, ids } => value(self.prepare_proxies(token, &ids, |_| true)?),
      ReclaimProxies { generation, jobs } => value(
        self
          .proxy_store(self.work()?.status()?.project)
          .reclaim(generation, &jobs)?,
      ),
      ClearProxies { generation, ids } => value(
        self
          .proxy_store(self.work()?.status()?.project)
          .clear(generation, &ids)?,
      ),
      Folders { reference } => {
        let reference = self.folder_reference(reference.as_ref())?;
        let snapshot = self.work()?.state()?;
        let local = self.folder_store(snapshot.status.project).load()?;
        Ok(
          json!({"token":snapshot.status.token,"generation":local.generation,"folders":local.summary_with(&snapshot.project, reference.as_ref())}),
        )
      }
      CheckFolder {
        token,
        folder,
        reference,
      } => {
        let directory = self.folder_argument()?;
        let reference = self.folder_reference(reference.as_ref())?;
        value(self.check_folder_with(token, &folder, directory, reference.as_ref())?)
      }
      ConnectFolder {
        reference,
        token,
        folder,
        generation,
        allow_missing,
      } => {
        let directory = self.folder_argument()?;
        let reference = self.folder_reference(reference.as_ref())?;
        let local = self.connect_folder_with(
          token,
          &folder,
          generation,
          directory,
          allow_missing,
          reference.as_ref(),
        )?;
        Ok(json!({"folder":folder,"generation":local.generation}))
      }
      DisconnectFolder {
        token,
        folder,
        generation,
      } => {
        let local = self.disconnect_folder(token, &folder, generation)?;
        Ok(json!({"folder":folder,"generation":local.generation}))
      }
      AnalyzePanorama {
        id,
        revision,
        span,
        reuse_people,
      } => {
        let project = self.snapshot(revision)?;
        let root = self.root_for(revision.is_some())?;
        let tracking = review_media::analyze_panorama(&root, &project, &id, span, reuse_people)?;
        value(Edit::SetPanoramaTracking {
          id,
          tracking: Some(tracking),
        })
      }
      ReconnectPanorama {
        id,
        revision,
        people,
        recover,
      } => {
        let project = self.snapshot(revision)?;
        let root = recover
          .then(|| self.root_for(revision.is_some()))
          .transpose()?;
        let pass = review_media::reconnect_panorama(root.as_ref(), &project, &id, &people)?;
        value(Edit::SetPanoramaTracking {
          id,
          tracking: Some(pass),
        })
      }
      ScanMedia { folder } => value(self.root()?.select(folder.as_ref()).scan()?),
      MediaReport { revision, folder } => self.media_report(revision, folder.as_ref()),
      InspectMedia { path, full, folder } => {
        value(self.root()?.select(folder.as_ref()).import(&path, full)?)
      }
      Import {
        folder_generation,
        token,
        items,
        full,
      } => value(self.import_media(
        MediaWrite {
          actor,
          token,
          folder_generation,
          full,
        },
        &items,
      )?),
      VerifyMedia {
        folder,
        id,
        path,
        full,
        revision,
      } => self.verify(&id, path, folder, full, revision),
      Relink {
        folder_generation,
        folder,
        token,
        id,
        path,
        full,
      } => value(self.relink_media(
        MediaWrite {
          actor,
          token,
          folder_generation,
          full,
        },
        &id,
        folder,
        path,
      )?),
      MeasureColor {
        sequence,
        at,
        from,
        without,
        preview_edge,
      } => self.measure_color(&sequence, at, from, without, preview_edge),
      MeasureAudio {
        sequence,
        from,
        span,
      } => self.measure_audio(&sequence, from, span),
      RenderSource {
        id,
        layer,
        at,
        from,
        suggested,
        panorama,
        free_look,
        gate,
        preview_edge,
      } => self.render_source(
        &id,
        from,
        at,
        delivery::SourceOptions {
          layer,
          suggested,
          panorama,
          free_look,
          gate,
          preview_edge,
        },
      ),
      RenderFrame { sequence, at, from } => self.still(&sequence, from, at),
      Export {
        sequence,
        from,
        hardware,
        record,
        full,
      } => Ok(json!(self.export_movie(
        &sequence,
        from,
        MovieOptions {
          hardware,
          record,
          full
        }
      )?)),
      Deliveries { sequence, pending } => {
        let mut deliveries = self.history()?.deliveries(!pending)?;
        if let Some(sequence) = sequence {
          deliveries.retain(|d| d.sequence == sequence);
        }
        value(deliveries)
      }
      Delivery { id } => value(self.history()?.delivery(id)?),
      CheckoutDelivery { id } => value(
        self
          .history()?
          .checkout_delivery(id, self.working_path()?, actor)?
          .status()?,
      ),
      MatchMovie {} => self.match_movie(),
      RecoverMovie { id } => self.recover_movie(id),
      Init {} => value(review_store::History::create_as(self.project_path()?, actor)?.info()?),
      History {} => value(self.history()?.info()?),
      Checkout { revision } => value(
        self
          .history()?
          .checkout(revision, self.working_path()?)?
          .status()?,
      ),
      Checkpoint { name, revision } => {
        self.history()?.checkpoint(&name, revision)?;
        Ok(json!({"name":name,"revision":revision}))
      }
      Branch { name, revision } => {
        self.history()?.branch(&name, revision)?;
        Ok(json!({"name":name,"revision":revision}))
      }
      Status {} => value(self.work()?.status()?),
      State { revision: None } => value(self.work()?.state()?),
      State { revision: Some(at) } => {
        Ok(json!({"revision":at,"project":self.history()?.revision(at)?}))
      }
      Events { after } => value(self.work()?.events(after)?),
      Object { id, revision } => value(self.snapshot(revision)?.get(&id)?),
      Uses { id, revision } => {
        let state = self.snapshot(revision)?;
        state.get(&id)?;
        value(state.users(&id))
      }
      SoundRegions { sequence, revision } => {
        value(self.snapshot(revision)?.sound_regions(&sequence)?)
      }
      Audio {
        sequence,
        at,
        revision,
      } => value(self.snapshot(revision)?.audio(&sequence, at)?),
      InputTiming {
        id,
        layer,
        at,
        revision,
      } => value(
        self
          .snapshot(revision)?
          .input_timing(&id, layer.as_ref(), at)?,
      ),
      CameraKeys { id, revision } => value(self.snapshot(revision)?.camera_keys(&id)?),
      FramingRanges {
        id,
        first_frame,
        frames,
        revision,
      } => value(self.snapshot(revision)?.framing_ranges(
        &id,
        first_frame,
        frames.unwrap_or(4096),
      )?),
      PanoramaFraming {
        id,
        person,
        times,
        revision,
      } => value(
        self
          .snapshot(revision)?
          .panorama_framing(&id, person, &times)?,
      ),
      PanoramaDefaults {
        preset,
        correction,
        horizontal_fov,
        target_height,
        lead_room,
        zoom,
        gate,
      } => {
        let profile =
          panorama::profile(preset, correction, horizontal_fov, target_height, lead_room)?;
        panorama::defaults(profile, zoom, gate)
      }
      PlanPanorama {
        id,
        keys,
        revision,
        preset,
        correction,
        horizontal_fov,
        target_height,
        lead_room,
      } => {
        let profile =
          panorama::profile(preset, correction, horizontal_fov, target_height, lead_room)?;
        value(
          self
            .snapshot(revision)?
            .plan_panorama_with(&id, &keys, profile)?,
        )
      }
      ShotFramingAt { id, at, revision } => {
        value(self.snapshot(revision)?.shot_framing_at(&id, at)?)
      }
      CameraSuggestionAt {
        id,
        at,
        gate,
        revision,
      } => value(
        self
          .snapshot(revision)?
          .camera_suggestion_at(&id, at, gate)?,
      ),
      LocateSource { id, at, revision } => {
        let project = self.snapshot(revision)?;
        let mut hits = vec![];
        for u in project.occurrences(&id)? {
          if let Some(sequence_at) = u.sequence_time(at)? {
            hits.push(json!({"sequence":u.sequence,"placement":u.placement,
              "shot":u.shot,"layers":u.layers,"layer_owners":u.layer_owners,
              "post":u.post,"binding":u.binding,"enabled":u.enabled,
              "at":sequence_at,"input":u.input_time(sequence_at)?}));
          }
        }
        value(hits)
      }
      LayerControls {
        id,
        layer,
        at,
        revision,
      } => {
        let (from, project) = self.versioned(revision)?;
        let instance = project.layer_controls(&id, &layer, at)?;
        Ok(json!({"from":from, "instance":instance}))
      }
      SceneParts { scene, revision } => {
        let (from, project) = self.versioned(revision)?;
        let parts = project.scene_parts(&scene)?;
        let bindings = parts
          .bindings()
          .iter()
          .map(|b| {
            let animation = match &b.motion {
              review_core::Motion::Asset { id } => Some(id),
              _ => None,
            };
            json!({"id":b.id, "animation":animation, "targets":b.targets,
            "span":b.span, "offset":b.offset, "mode":b.mode})
          })
          .collect::<Vec<_>>();
        Ok(
          json!({"from":from,"scene":scene,"parts":parts.rows().collect::<Vec<_>>(),"bindings":bindings}),
        )
      }
      SceneTracks {
        scene,
        sequence,
        branch,
        revision,
      } => value(
        self
          .snapshot(revision)?
          .tracks_for(&sequence, &scene, branch.as_ref())?,
      ),
      FrameMember { id, at, revision } => value(self.snapshot(revision)?.render_member(&id, at)?),
      Occurrences { id, revision } => value(self.snapshot(revision)?.input_occurrences(&id)?),
      PictureInputs { id, revision } => {
        let (from, project) = self.versioned(revision)?;
        let inputs = project.picture_inputs(&id)?;
        let counts = review_core::PictureCounts::from_inputs(&inputs);
        let mut items = Vec::with_capacity(inputs.len());
        for (input, kind) in inputs {
          let entry = project.get(&input)?;
          items.push(json!({"id":input,"name":entry.name,"kind":kind}));
        }
        Ok(json!({"from":from,"id":id,"counts":counts,"items":items}))
      }
      Cuts { sequence, revision } => value(self.snapshot(revision)?.cuts(&sequence)?),
      DescribeShots {
        sequence,
        revision,
        feature,
        offset,
        limit,
      } => {
        if limit == Some(0) {
          return Err(Error::Invalid("shot page size must be positive"));
        }
        let (from, project) = self.versioned(revision)?;
        let cuts = project.cut_list(&sequence)?;
        let overview = project.shot_overview(&sequence)?;
        let selected = overview.rows(feature);
        let total = selected.len();
        let start = offset.min(total);
        let end = start + limit.unwrap_or(total).min(total - start);
        let next = (end < total).then_some(end);
        let mut items = Vec::with_capacity(end - start);
        for index in (start..end).filter_map(|row| selected.index(row)) {
          let cut = &cuts[index];
          let entry = project.get(&cut.shot)?;
          let shot = project.shot(&cut.shot)?;
          items.push(json!({
            "number":index+1,"name":entry.name,"placement":cut.placement,"shot":cut.shot,
            "source":shot.source,"span":cut.span,"setup":overview.setup(index),
          }));
        }
        Ok(json!({
          "from":from,"sequence":sequence,"feature":feature,"count":cuts.len(),
          "counts":overview.counts(),"total":total,"offset":offset,"next":next,"items":items,
        }))
      }
      ColorAt {
        sequence,
        source,
        at,
        revision,
      } => {
        let (from, project) = self.versioned(revision)?;
        match (sequence, source) {
          (Some(sequence), None) => {
            let frame = project.frame(&sequence, at)?;
            Ok(json!({"from":from,"sequence":sequence,"at":at,"grades":frame.grade_uses()}))
          }
          (None, Some(source)) => {
            let picture = project.source_picture(&source, at)?;
            Ok(json!({"from":from,"source":source,"at":at,"grades":picture.grade_uses()}))
          }
          _ => Err(Error::Invalid(
            "color_at needs exactly one sequence or source",
          )),
        }
      }
      Frame {
        sequence,
        at,
        revision,
      } => value(self.snapshot(revision)?.frame(&sequence, at)?),
      MotionPath {
        scope,
        target,
        camera_only,
        samples,
        at,
        revision,
      } => {
        let (from, project) = self.versioned(revision)?;
        let path = project.motion_path(&review_core::PathRequest {
          scope,
          target,
          camera_only,
          samples,
          at,
        })?;
        Ok(json!({"from":from,"path":path}))
      }
      AnchorPoint {
        scene,
        at,
        target,
        revision,
      } => {
        let (from, project) = self.versioned(revision)?;
        let world = project.anchor_point(&scene, at, &target)?;
        Ok(json!({"from":from,"scene":scene,"at":at,"target":target,"world":world}))
      }
      Pose {
        scene,
        at,
        revision,
      } => value(self.snapshot(revision)?.scene_pose(&scene, at)?),
      Picture { shot, at, revision } => value(self.snapshot(revision)?.picture(&shot, at)?),
      DescribeChanges {
        from,
        to,
        focus,
        sequence,
      } => self.describe_changes(&from, &to, focus.as_ref(), sequence.as_ref()),
      PlanRebase {
        target,
        resolutions,
        focus,
      } => self.inspect_rebase(&target, &resolutions, focus.as_ref()),
      Rebase {
        target,
        resolutions,
      } => value(
        self
          .work()?
          .rebase(&self.history()?, actor, &target, &resolutions)?
          .status,
      ),
      Diff { revision: None } => value(self.work()?.changes()?),
      Diff { revision: Some(at) } => value(self.work()?.history_diff(&self.history()?, at)?),
      Apply { token, edits } => value(self.work()?.apply(token, actor, &edits)?.status),
      Undo { token } => value(self.work()?.undo(token, actor)?.status),
      Redo { token } => value(self.work()?.redo(token, actor)?.status),
      Restore {
        token,
        revision,
        objects,
      } => value(
        self
          .work()?
          .restore(token, actor, &self.history()?, revision, &objects)?
          .status,
      ),
      Publish {
        token,
        branch,
        message,
      } => value(
        self
          .work()?
          .publish(token, &self.history()?, &branch, actor, &message)?
          .status,
      ),
    }
  }
}

fn value(data: impl Serialize) -> Result<Value> {
  Ok(serde_json::to_value(data)?)
}
