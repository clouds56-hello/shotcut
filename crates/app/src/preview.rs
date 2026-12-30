//! Latest-frame scheduling. Thumbnail work yields at every picture. The
//! render worker owns one GPU device and sends retained surfaces to GPUI.
use crate::{
  model::{self, CameraPair, Mode, Model, Visibility},
  transport::Subject,
};
use anyhow::{Context, Result};
use review_core::{Id, Picture, Project, Size, Time};
use review_media::{
  Engine, FrameTimes, MediaRoot, MonitorStyle, MonitorTarget, PreviewInputs, PreviewSurface,
  ProxyFiles,
};
use review_render::{AlphaBounds, Guides, Observer};
use std::{
  borrow::Cow,
  collections::{BTreeMap, VecDeque},
  sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver, Sender},
  },
  thread,
  time::{Duration, Instant},
};
mod budget;
pub use budget::Quality;
use budget::Screen;
mod files;
mod incoming;
mod inspection;
mod live;
mod measurement;
mod trace;
mod trails;
pub(crate) use trace::{Paint, Report};
pub(crate) use trails::{FocusKind, MarkedFocus};
pub use trails::{Trail, Trails};
mod waveform;
pub use files::FileSample;
use files::FileTiles;
pub use waveform::{TrackWave, Waveform};

pub type ColorReading = std::result::Result<Arc<review_render::ColorReport>, String>;
pub type Image = std::result::Result<Thumbnail, String>;

/// Coverage belongs to this cached sample and expires with it.
/// Full monitor pictures carry no thumbnail metadata.
pub struct Thumbnail {
  pub image: Still,
  pub artwork: Option<AlphaBounds>,
}

pub struct MonitorError {
  pub message: String,
  pub missing: Option<review_media::MissingOriginal>,
}

impl From<anyhow::Error> for MonitorError {
  fn from(error: anyhow::Error) -> Self {
    Self {
      missing: error
        .downcast_ref::<review_media::MissingOriginal>()
        .cloned(),
      message: format_error(error),
    }
  }
}

pub type MonitorImage = std::result::Result<Still, MonitorError>;

#[derive(Clone)]
pub enum Overlay {
  None,
  Gate {
    ratio: f32,
    target: Option<review_render::Point>,
  },
  Scene(Arc<Guides>, Option<Arc<trails::Reading>>),
  Framing(Arc<review_core::SuggestedFrame>),
  Subject(Box<ProjectedGuide>),
  Original(Box<review_core::SourceGate>),
}
#[derive(Clone)]
pub struct Still {
  pub inputs: PreviewInputs,
  details: Option<Arc<inputs::FrameDetails>>,
  pub solo: Option<model::SoloFrame>,
  pub color: Option<ColorReading>,
  pub timing: Option<FrameTimes>,
  surface: Surface,
  pub size: Size,
  pub overlay: Overlay,
}

#[derive(Clone)]
struct Surface(
  #[cfg(target_os = "macos")] PreviewSurface,
  #[cfg(windows)] Arc<gpui::RenderImage>,
);

impl From<PreviewSurface> for Surface {
  fn from(surface: PreviewSurface) -> Self {
    #[cfg(target_os = "macos")]
    return Self(surface);
    #[cfg(windows)]
    Self(Arc::new(gpui::RenderImage::new([image::Frame::new(
      surface.0,
    )])))
  }
}

impl Still {
  pub fn paint(&self, window: &mut gpui::Window, bounds: gpui::Bounds<gpui::Pixels>) {
    #[cfg(target_os = "macos")]
    window.paint_surface(bounds, self.surface.0.buffer());
    #[cfg(windows)]
    if let Err(error) = window.paint_image(
      bounds,
      bounds,
      Default::default(),
      self.surface.0.clone(),
      0,
      false,
    ) {
      eprintln!("Cannot display preview: {error}");
    }
  }
}

mod cameras;
mod follow;
pub(crate) use follow::PanoramaTargets;
mod inputs;
mod transitions;
pub(crate) use cameras::DisplayedCamera;
pub use cameras::ProjectedGuide;
pub(crate) use inputs::{FrameInput, InputRole};
pub(crate) use transitions::ShownTransition;
mod observer;
use observer::Orbit;
pub use observer::ViewAngle;
pub(crate) use observer::{displayed_part, matching_layer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wake {
  Turn,
  Scrub,
  Seek,
}

/// Whether an existing pair or its queued successors are still valid.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameChange {
  Continue,
  Seek,
  QueueOnly,
  Refresh,
  Replace,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Demand {
  Parked,
  Playback,
  Scrub,
}

struct Request {
  advancing: bool,
  eligible_for_lookup: bool,
  wake: Option<(async_channel::Sender<Wake>, Wake)>,
  screen: Screen,
  measurement: Option<u64>,
  epoch: u64,
  start: Instant,
  subject: Subject,
  at: Time,
  project: Arc<Project>,
  performance: Option<review_core::PerformanceLink>,
  reference: Option<Arc<Project>>,
  mode: Mode,
  clip_view: model::ClipView,
  camera_pair: Option<CameraPair>,
  alignment: model::Alignment,
  inspect_outgoing: Option<Id>,
  pose: Observer,
  look: Option<model::Look>,
  frame_layer: Option<(Id, Id)>,
  path: [Option<Box<trails::overview::Inspection>>; 2],
  framing_generation: u64,
  visibility: Visibility,
  archived: bool,
  scopes: bool,
  warnings: bool,
  table_space: review_core::TableSpace,
  before_grade: Option<(Id, Id)>,
}

enum ViewSample {
  Sequence(Box<review_core::Frame>, Option<model::SoloFrame>),
  Picture(Box<Picture>, Option<transitions::Inspected>),
}

/// A planned pane always carries the project that resolved its clock.
/// A missing pane is a gap. A failed pane keeps its own error.
struct Pane<'a> {
  project: &'a Project,
  reference: bool,
  sample: Result<ViewSample>,
}

impl Request {
  fn visibility(&self, reference: bool) -> Cow<'_, Visibility> {
    if reference && self.archived {
      // An archived picture ignores temporary working-side changes.
      Cow::Owned(Visibility::default())
    } else if reference && let Some(pass) = &self.before_grade {
      let mut before = self.visibility.clone();
      before.bypassed.insert(pass.clone());
      Cow::Owned(before)
    } else {
      Cow::Borrowed(&self.visibility)
    }
  }

  fn viewpoints(&self, p: &Project) -> model::Viewpoints {
    match &self.subject {
      Subject::Sequence(_) => model::Viewpoints::Film,
      Subject::Source(id) => model::Viewpoints::of(p, id),
    }
  }

  fn source_view(&self, project: &Project, id: &Id, reference: bool) -> model::ClipView {
    use model::ClipView;
    if self.mode != Mode::Camera
      || self.clip_view == ClipView::Original
      || !project.clip(id).is_ok_and(|c| c.suggested_camera.is_some())
    {
      ClipView::Original
    } else if reference && self.camera_pair == Some(CameraPair::Clip) {
      if self.clip_view == ClipView::Framed {
        ClipView::Gate
      } else {
        ClipView::Original
      }
    } else {
      self.clip_view
    }
  }
  fn resolve(&self, p: &Project, reference: bool) -> Result<Option<ViewSample>> {
    match &self.subject {
      Subject::Source(id) => {
        if reference && model::Gap::source(p, id, self.at).is_some() {
          return Ok(None);
        }
        let inspect = self.viewpoints(p).effective(self.mode) != Mode::Camera;
        let mut picture = if let Some(sample) = self
          .performance
          .as_ref()
          .and_then(|link| link.sample(p, self.at))
        {
          sample.picture(inspect)?
        } else if inspect {
          p.inspection_picture(id, self.at)?
        } else if self.source_view(p, id, reference) == model::ClipView::Framed {
          p.suggested_picture(id, self.at, None)?
        } else {
          p.source_picture(id, self.at)?
        };
        if let review_core::Content::Chart { space, .. } = &mut picture.content {
          *space = self.table_space;
        }
        Ok(Some(ViewSample::Picture(Box::new(picture), None)))
      }
      Subject::Sequence(id) => {
        let alignment = if reference {
          self.alignment
        } else {
          model::Alignment::Timeline
        };
        let outgoing = self
          .inspect_outgoing
          .as_ref()
          .filter(|_| self.mode != Mode::Camera || alignment == model::Alignment::Placement);
        let Ok(sample) = alignment.locate(p, &self.project, id, self.at, outgoing) else {
          // An unmatched placement or an intentional gap is not a decode error.
          return Ok(None);
        };
        if self.mode != Mode::Camera {
          let picture = p.picture(&sample.cut.shot, sample.local)?;
          return Ok(Some(ViewSample::Picture(
            Box::new(picture),
            Some(transitions::Inspected {
              id: sample.cut.placement.clone(),
              at: sample.at,
            }),
          )));
        }
        let mut frame = p.frame(id, sample.at)?;
        let solo = self.visibility(reference).frame(p, &mut frame);
        Ok(Some(ViewSample::Sequence(Box::new(frame), solo)))
      }
    }
  }

  fn pane(&self, reference: bool, current: &dyn Fn() -> bool) -> Option<Pane<'_>> {
    if !current() {
      return None;
    }
    let project = if reference {
      self.reference.as_deref()?
    } else {
      &self.project
    };
    Some(Pane {
      project,
      reference,
      sample: self.resolve(project, reference).transpose()?,
    })
  }

  fn render(
    &self,
    engine: &mut Engine,
    target: &mut MonitorTarget,
    pane: Option<Pane<'_>>,
    current: &dyn Fn() -> bool,
  ) -> Option<MonitorImage> {
    let Pane {
      project,
      reference,
      sample,
    } = pane?;
    if !current() {
      return None;
    }
    let result = sample.and_then(|sample| {
      let render = |engine: &mut Engine| {
        self.render_sample(engine, target, project, sample, reference, current)
      };
      let raw_source = matches!(&self.subject, Subject::Source(id)
        if project.clip(id).is_err() && project.shot(id).is_err());
      if reference && (self.archived || self.camera_pair == Some(CameraPair::Original))
        || raw_source
      {
        engine.with_originals(render)
      } else {
        render(engine)
      }
    });
    Some(result.map_err(MonitorError::from))
  }

  /// The same monitor tools apply to an isolated recording and a complete
  /// sequence. Scopes read the unmarked pixels before warnings or guides.
  fn present(
    &self,
    engine: &mut Engine,
    target: &mut MonitorTarget,
    frame: &review_render::Rendered,
    alpha: bool,
  ) -> Result<(PreviewSurface, Option<ColorReading>)> {
    let style = if self.warnings {
      MonitorStyle::Warnings
    } else if alpha {
      MonitorStyle::Transparency
    } else {
      MonitorStyle::Picture
    };
    let mut present =
      |gpu: &review_render::Gpu| engine.display.present(gpu, frame, style, Some(target));
    if self.scopes {
      let (image, report) = engine.renderer.measure_during(frame, present);
      Ok((
        image?,
        Some(report.map(Arc::new).map_err(|e| e.to_string())),
      ))
    } else {
      Ok((present(engine.renderer.gpu())?, None))
    }
  }

  fn render_sample(
    &self,
    engine: &mut Engine,
    target: &mut MonitorTarget,
    project: &Project,
    sample: ViewSample,
    reference: bool,
    current: &dyn Fn() -> bool,
  ) -> Result<Still> {
    let max = self.screen.edge;
    let mut sample = sample;
    if !reference
      && self.mode == Mode::Camera
      && let Some(look) = &self.look
    {
      match &mut sample {
        ViewSample::Sequence(frame, _) => {
          look.apply(project, Some(&frame.placement), &mut frame.picture)?;
          if let Some(t) = &mut frame.transition {
            look.apply(project, Some(&t.placement), &mut t.picture)?;
          }
        }
        ViewSample::Picture(picture, placement) => {
          look.apply(project, placement.as_ref().map(|p| &p.id), picture)?
        }
      }
    }
    let (mut picture, placement) = match sample {
      ViewSample::Sequence(frame, solo) => {
        let rendered = engine.render_while(project, &frame, fit(frame.size, max), current)?;
        anyhow::ensure!(current(), "render superseded");
        let (surface, color) = self.present(
          engine,
          target,
          &rendered,
          solo.is_some_and(model::SoloFrame::inspect_alpha),
        )?;
        return Ok(Still {
          solo,
          inputs: engine.preview_inputs(),
          details: Some(Arc::new(inputs::FrameDetails::frame(
            project,
            &frame,
            &rendered,
            reference,
            self.frame_point(project, &frame, reference, rendered.size),
          ))),
          color,
          timing: None,
          surface: surface.into(),
          size: rendered.size,
          overlay: Overlay::None,
        });
      }
      ViewSample::Picture(picture, placement) => (picture, placement),
    };
    // A can predate the conversion of the selected clip from a
    // recording into a filmed input. Never invent a camera for that pane.
    let views = self.viewpoints(project);
    let mode = views.effective(self.mode);
    let mut pose = self.pose;
    pose.include_camera = views == model::Viewpoints::Film;
    if mode == Mode::Scene
      && let Some(part @ (owner, selected)) = &self.frame_layer
      && let review_core::Content::Scene {
        scene, at, layers, ..
      } = &picture.content
      && (scene == owner
        || (reference
          && matching_layer(&self.project, project, &picture.shot, part)
            .is_some_and(|(id, _)| *scene == id)))
    {
      // Resolve the inspection center before hide/solo. A controller may be
      // disabled in the document, with no corresponding plane in the picture.
      pose.focus = layers
        .iter()
        .find(|l| l.layer == *selected)
        .map(Observer::artwork_bounds)
        .or_else(|| {
          self
            .performance
            .as_ref()
            .and_then(|link| link.sample(project, self.at))
            .filter(|sample| sample.matches(scene, *at))
            .map_or_else(|| project.scene_pose(scene, *at), |s| s.pose())
            .ok()?
            .get(selected)
            .map(|p| p.world)
        })
        .map(|focus| pose.focus_layer(project, scene, selected, focus));
    }
    // Read the posed part before temporary solo and hide remove artwork.
    let reading = self.path[usize::from(reference)]
      .as_deref()
      .filter(|_| mode == Mode::Scene)
      .and_then(|inspection| inspection.observe(project, &picture, &mut pose, current));
    anyhow::ensure!(current(), "render superseded");
    let original = reference && self.camera_pair == Some(CameraPair::Original);
    let solo = if original {
      None
    } else {
      self
        .visibility(reference)
        .picture(project, &mut picture, mode)
    };
    let framing = if let Subject::Source(id) = &self.subject
      && self.source_view(project, id, reference) == model::ClipView::Gate
    {
      let proposal = project.camera_suggestion_at(id, self.at, None)?;
      Overlay::Framing(Arc::new(proposal))
    } else {
      Overlay::None
    };
    // The taking lens is independent of the Canvas fit and Scene orbit.
    let taking_camera = picture.camera;
    // Preserve the unexpanded taking camera when measuring focus.
    let ratio = if mode == Mode::Canvas && pose.include_camera {
      (0.72 / picture.camera.zoom.max(1.)).max(0.05)
    } else {
      1.
    };
    let size = fit(picture.size, max);
    let mark = self.picture_point(project, &picture, reference, size, ratio);
    let (frame, overlay) = match mode {
      Mode::Canvas if !pose.include_camera => (
        engine.picture_while(project, &picture, size, current)?,
        Overlay::None,
      ),
      Mode::Camera => (
        engine.picture_while(project, &picture, size, current)?,
        framing,
      ),
      Mode::Canvas => {
        // Preserve the taking camera's projection and principal point. Its
        // exact gate occupies the same fraction of the expanded picture.
        picture.camera.zoom *= ratio;
        (
          engine.picture_while(project, &picture, size, current)?,
          Overlay::Gate {
            ratio: ratio as f32,
            target: picture
              .target
              .and_then(|point| {
                picture
                  .camera
                  .project(point, picture.content.size(), picture.size)
              })
              .map(|p| p.map(|v| v as f32)),
          },
        )
      }
      Mode::Scene => {
        let target = self.screen.observer;
        let (frame, mut guides) = engine.observe_while(project, &picture, target, pose, current)?;
        if let Subject::Source(id) = &self.subject
          && matches!(project.get(id)?.object, review_core::Object::Geometry(_))
        {
          // The neutral studio lamp isn't part of the asset.
          guides.lights.clear();
        }
        (frame, Overlay::Scene(Arc::new(guides), reading))
      }
    };
    anyhow::ensure!(current(), "render superseded");
    picture.camera = taking_camera;
    let lenses = cameras::Lenses::picture(
      project,
      self,
      &picture,
      placement.as_ref().map(|p| &p.id),
      reference,
      &frame,
    );
    let timing = match (&self.subject, &picture.content) {
      (
        Subject::Source(id),
        review_core::Content::Media { input, .. } | review_core::Content::Panorama { input, .. },
      ) if !reference && views == model::Viewpoints::Original => {
        let start = match &project.get(id)?.object {
          review_core::Object::Clip(clip) => clip.span.start,
          _ => Time::ZERO,
        };
        engine.frame_times(&input.media).map(|times| {
          let local = |time: Time| time.boundary_since(start).unwrap_or_default();
          FrameTimes {
            current: local(times.current),
            previous: times.previous.map(local),
            next: times.next.map(local),
            cadence: times.cadence,
          }
        })
      }
      _ => None,
    };
    let alpha = original
      || matches!(self.subject, Subject::Source(_))
      || solo.is_some_and(model::SoloFrame::inspect_alpha);
    let (surface, color) = self.present(engine, target, &frame, alpha)?;
    Ok(Still {
      solo,
      inputs: engine.preview_inputs(),
      details: Some(Arc::new(inputs::FrameDetails::picture(
        project, self, &picture, placement, reference, lenses, mark,
      ))),
      color,
      timing,
      surface: surface.into(),
      size: frame.size,
      overlay,
    })
  }
}

use review_media::preview_size as fit;

/// A single placed model and a picture of its complete branch can share
/// the same scene, layer and time. Never substitute one for the other.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct TileLayer {
  pub id: Id,
  pub branch: bool,
  // Requests for a posed part must not share a cache entry with the
  // default pose, even when a hold keeps the input at the same instant.
  driving: Option<Box<(review_core::PerformanceLink, Time)>>,
}

impl TileLayer {
  fn new(id: &Id, branch: bool) -> Self {
    Self {
      id: id.clone(),
      branch,
      driving: None,
    }
  }

  pub fn tracks_pose(&self) -> bool {
    self.branch || self.driving.is_some()
  }

  fn picture(&self, project: &Project, scene: &Id, at: Time) -> Result<Picture> {
    let sample = self
      .driving
      .as_deref()
      .and_then(|(link, input)| link.sample(project, *input))
      .filter(|s| s.matches(scene, at));
    match (self.branch, sample) {
      (true, Some(s)) => Ok(s.branch_picture(&self.id)?),
      (false, Some(s)) => Ok(s.instance_picture(&self.id)?),
      (true, None) => Ok(project.branch_picture(scene, &self.id, at)?),
      (false, None) => Ok(project.instance_picture(scene, &self.id, at)?),
    }
  }
}

/// Select one rendering of the sample. A subject number identifies a
/// person on this recording only, even if a different shot uses it.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum TileView {
  Picture,
  Layer(TileLayer),
  Person {
    number: u32,
    stitch: review_core::Stitch,
  },
}

/// A timeline tile carries an exact shot time. Library tiles request the
/// midpoint. A short overlap at the end of a long shot must stay visible.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Tile {
  pub reference: bool,
  pub id: Id,
  pub view: TileView,
  pub time: Option<Time>,
}

impl Tile {
  pub fn branch(scene: &Id, layer: &Id, at: Time) -> Self {
    Self {
      reference: false,
      id: scene.clone(),
      view: TileView::Layer(TileLayer::new(layer, true)),
      time: Some(at),
    }
  }

  pub fn follow_pose(&mut self, m: &Model, p: &Project, input: Time) {
    if let TileView::Layer(layer) = &mut self.view
      && let Some(link) = m.driving_layer()
      && let Some(at) = self.time
      && !self.reference
      && link
        .sample(p, input)
        .is_some_and(|s| s.matches(&self.id, at))
    {
      layer.driving = Some(Box::new((link.clone(), input)));
    }
  }

  fn affected_by(&self, changed: &std::collections::BTreeSet<Id>) -> bool {
    changed.contains(&self.id)
      || self
        .layer()
        .and_then(|l| l.driving.as_deref())
        .is_some_and(|(link, _)| changed.contains(&link.owner))
  }

  pub fn layer(&self) -> Option<&TileLayer> {
    match &self.view {
      TileView::Layer(layer) => Some(layer),
      _ => None,
    }
  }

  pub fn person(source: &Id, at: Time, number: u32, stitch: review_core::Stitch) -> Self {
    Self {
      reference: false,
      id: source.clone(),
      view: TileView::Person { number, stitch },
      time: Some(at),
    }
  }

  // The exact cache key includes both clocks. For a moving preview
  // keep an earlier sample only if it came from this same placed pose.
  // A person card always requires the observed instant.
  fn same_subject(&self, other: &Self) -> bool {
    fn pose(layer: &TileLayer) -> Option<&review_core::PerformanceLink> {
      layer.driving.as_deref().map(|(link, _)| link)
    }
    self.reference == other.reference
      && self.id == other.id
      && match (&self.view, &other.view) {
        (TileView::Layer(a), TileView::Layer(b)) => {
          a.id == b.id && a.branch == b.branch && pose(a) == pose(b)
        }
        (TileView::Person { .. }, _) => self == other,
        _ => self.view == other.view,
      }
  }

  pub fn live(id: Id, time: Option<Time>) -> Self {
    Self {
      reference: false,
      id,
      view: TileView::Picture,
      time,
    }
  }
}

/// An isolated model has a scene clock, including when its texture holds.
/// A constant appearance shares one picture between lanes and inspector.
pub struct ModelTile<'a> {
  scene: &'a Id,
  layer: &'a review_core::Layer,
  pub animated: bool,
}

impl<'a> ModelTile<'a> {
  pub fn for_layer(p: &Project, scene: &'a Id, layer: &'a review_core::Layer) -> Option<Self> {
    use review_core::Object;
    let Object::Scene3D(stage) = &p.get(scene).ok()?.object else {
      return None;
    };
    if !matches!(p.get(&layer.source).ok()?.object, Object::Geometry(_)) {
      return None;
    }
    let animated = layer.motion.is_some()
      || p.rig_drives(scene, &layer.id)
      || stage.lighting.animates(layer.material.as_ref())
      || layer
        .material
        .as_ref()
        .and_then(|m| m.texture.as_ref())
        .is_some_and(|id| {
          let input = p.clip(id).map_or(id, |c| &c.source);
          p.duration(input).ok().flatten().is_some()
        });
    Some(Self {
      scene,
      layer,
      animated,
    })
  }

  pub fn tile(&self, reference: bool, scene_at: Time) -> Tile {
    Tile {
      reference,
      id: self.scene.clone(),
      view: TileView::Layer(TileLayer::new(&self.layer.id, false)),
      time: Some(if self.animated {
        scene_at
      } else {
        self.layer.span.start
      }),
    }
  }
}

/// The same tile can be visible on the timeline and in the input list.
/// Keep one cached surface. A paused list may request its alpha bounds.
#[derive(Clone, Eq, PartialEq)]
struct ThumbnailRequest {
  tile: Tile,
  artwork: bool,
}

struct Thumbs {
  project: Arc<Project>,
  reference: Option<Arc<Project>>,
  epoch: u64,
  todo: VecDeque<ThumbnailRequest>,
}

fn thumbnail(
  engine: &mut Engine,
  p: &Project,
  Tile { id, view, time, .. }: &Tile,
  artwork: bool,
) -> Result<Thumbnail> {
  let t = p.duration(id)?.unwrap_or_default();
  let at = time.unwrap_or_else(|| t.portion(1, 2).unwrap_or_default());
  if let Ok(seq) = p.sequence(id) {
    let size = fit(seq.size, 224);
    let rendered = engine.render(p, &p.frame(id, at)?, size)?;
    return Ok(Thumbnail {
      artwork: None,
      image: Still {
        solo: None,
        details: None,
        inputs: engine.preview_inputs(),
        color: None,
        timing: None,
        surface: engine
          .display
          .preview(engine.renderer.gpu(), &rendered)?
          .into(),
        size,
        overlay: Overlay::None,
      },
    });
  }
  let picture = match view {
    TileView::Layer(layer) => layer.picture(p, id, at)?,
    TileView::Picture => p.source_picture(id, at)?,
    TileView::Person { number, stitch } => follow::person_picture(p, id, at, *number, *stitch)?,
  };
  let size = fit(picture.size, 224);
  let rendered = engine.picture(p, &picture, size)?;
  let display = |gpu: &review_render::Gpu| {
    if p.shot(id).is_ok() {
      engine.display.preview(gpu, &rendered)
    } else {
      engine.display.inspect(gpu, &rendered)
    }
  };
  let (surface, artwork) = if artwork {
    let (image, bounds) = engine.renderer.alpha_bounds_during(&rendered, display);
    (image?, bounds.ok())
  } else {
    (display(engine.renderer.gpu())?, None)
  };
  Ok(Thumbnail {
    artwork,
    image: Still {
      solo: None,
      details: None,
      inputs: engine.preview_inputs(),
      color: None,
      timing: None,
      surface: surface.into(),
      size,
      overlay: Overlay::None,
    },
  })
}

enum Command {
  Proxies(ProxyFiles),
  Locations(MediaRoot),
  Schedule {
    epoch: u64,
    replace_view: bool,
    advancing: bool,
    from: Time,
    until: Time,
    pictures: Vec<Request>,
  },
  Thumbnails(Thumbs),
  Files(u64, VecDeque<String>, Option<Id>),
}

struct Displayed {
  observer: Option<ViewAngle>,
  look: Option<model::Look>,
  framing_generation: u64,
  prefetched: bool,
  cost: Option<Box<trace::Work>>,
  epoch: u64,
  at: Time,
  latency: Duration,
  image: Option<MonitorImage>,
  reference: Option<MonitorImage>,
  cameras: Box<[cameras::CameraSample]>,
  original: Option<Box<cameras::OriginalSample>>,
  outgoing: Option<Id>,
}

enum Ready {
  Frame(Box<Displayed>),
  Thumbnail(u64, Tile, Image),
  File(u64, String, Result<FileSample, String>),
  Failed(String),
}

fn format_error(error: anyhow::Error) -> String {
  if error
    .downcast_ref::<std::io::Error>()
    .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound)
  {
    return error.to_string();
  }
  format!("{error:#}")
}

// A second jump often arrives just after the monitor is painted. Let
// that request interrupt the wait instead of starting an unrelated GOP.
// Advancing playback has its own bounded queue and never waits here.
const SEEK_SETTLE: Duration = Duration::from_millis(125);

fn run(
  mut root: MediaRoot,
  rx: Receiver<Command>,
  tx: Sender<Ready>,
  epoch: &AtomicU64,
) -> Result<()> {
  let mut engine = Engine::new(root.clone())?;
  let mut primary = MonitorTarget::default();
  let mut comparison = MonitorTarget::default();
  let mut incoming = incoming::Incoming::default();
  let mut proxies = ProxyFiles::default();
  let mut last = trace::LastTask::default();
  let mut files = (0, VecDeque::new(), root.clone());
  let mut thumbs: Option<Thumbs> = None;
  let mut pictures = VecDeque::<Request>::new();
  let mut queued_lookup = None;
  #[cfg(feature = "visual-tests")]
  let serial = std::env::var_os("CLIP_REVIEW_TEST_SERIAL_LOOKUPS").is_some();
  let mut settle = Instant::now();
  let mut playhead = Time::ZERO;
  loop {
    let first = if !pictures.is_empty() {
      None
    } else if thumbs.is_none() && files.1.is_empty() {
      let Ok(command) = rx.recv() else { break };
      Some(command)
    } else if let Some(wait) = settle.checked_duration_since(Instant::now()) {
      match rx.recv_timeout(wait) {
        Ok(msg) => Some(msg),
        Err(mpsc::RecvTimeoutError::Timeout) => None,
        Err(mpsc::RecvTimeoutError::Disconnected) => break,
      }
    } else {
      None
    };
    for request in first.into_iter().chain(rx.try_iter()) {
      match request {
        Command::Proxies(files) => {
          incoming.cancel();
          thumbs = None;
          pictures.clear();
          queued_lookup = None;
          proxies = files;
          engine.use_proxies(proxies.clone());
        }
        Command::Locations(updated) => {
          incoming.cancel();
          queued_lookup = None;
          root = updated;
          engine.update_root(root.clone());
          files = (0, VecDeque::new(), root.clone());
        }
        Command::Schedule {
          epoch,
          replace_view,
          advancing,
          from,
          until,
          pictures: jobs,
        } => {
          playhead = from;
          incoming.revise(epoch, advancing);
          // An orbit changes all projected pictures, including the one
          // at the same time. Preserve decoded inputs and the sound clock.
          if replace_view {
            pictures.clear();
          }
          // A queued picture can survive a pause or a resume at the
          // same instant. The newest schedule owns its playback policy.
          pictures.retain_mut(|job| {
            job.advancing = advancing;
            job.epoch == epoch && job.at >= from && job.at <= until
          });
          if !advancing || pictures.is_empty() {
            queued_lookup = None;
          }
          pictures.extend(jobs);
        }
        Command::Thumbnails(jobs) => thumbs = Some(jobs),
        Command::Files(batch, jobs, folder) => files = (batch, jobs, root.select(folder.as_ref())),
      }
    }
    let began = Instant::now();
    if pictures.is_empty() && began < settle {
      continue;
    }
    let mut notify = None;
    let task;
    let ready = if let Some(job) = pictures.pop_front() {
      task = trace::Task::Picture;
      let lookup = queued_lookup.take().filter(|_| job.eligible_for_lookup);
      let started = job.measurement.map(|request| {
        engine.start_measurement();
        (request, Instant::now())
      });
      // The main thread can invalidate a request while this worker
      // is synchronously reading. No partial pair can enter presentation.
      let cancelled = std::cell::Cell::new(false);
      let current = || {
        let valid = job.epoch == epoch.load(Ordering::Relaxed);
        if !valid {
          cancelled.set(true);
        }
        valid
      };
      let live = job.pane(false, &current);
      let (mut other, original) = if job.camera_pair == Some(CameraPair::Original) {
        live
          .as_ref()
          .and_then(|pane| pane.original(job.inspect_outgoing.as_ref()))
          .unzip()
      } else {
        (job.pane(true, &current), None)
      };
      let cameras = other
        .as_mut()
        .filter(|_| job.camera_pair == Some(CameraPair::Suggestion))
        .map(Pane::preview_cameras)
        .unwrap_or_default();
      let read = incoming.comparison(
        &engine,
        &job,
        live.as_ref(),
        other.as_ref(),
        &root,
        &proxies,
      );
      let render = |engine: &mut Engine| {
        let image = job.render(engine, &mut primary, live, &current);
        if let Some(reader) = read.and_then(|read| read.finish(&current)) {
          engine.offer_monitor_video(reader);
        }
        let reference = job.render(engine, &mut comparison, other, &current);
        (image, reference)
      };
      let follows = |next: &Request| next.advancing && next.epoch == job.epoch && next.at > job.at;
      let (image, reference) = if job.advancing {
        let prepared = incoming.take(job.epoch, job.at);
        let next = pictures
          .front()
          .is_some_and(follows)
          .then_some(&mut queued_lookup);
        #[cfg(feature = "visual-tests")]
        let next = next.filter(|_| !serial);
        let render = |engine: &mut Engine| engine.with_queued_lookup(lookup, next, render);
        if job.mode == Mode::Scene {
          engine.scene_playback_frame(playhead, job.at, prepared, render)
        } else {
          engine.playback_frame(prepared, render)
        }
      } else {
        engine.monitor_frame(render)
      };
      if job.reference.is_none() {
        comparison = MonitorTarget::default();
      }
      let stopped = cancelled.get();
      if stopped
        || image.as_ref().is_some_and(Result::is_err)
        || reference.as_ref().is_some_and(Result::is_err)
      {
        queued_lookup = None;
      } else if queued_lookup.is_some() {
        // The clock can skip an entry while we draw. Mark the original
        // queue before accepting new work, even at the same media time.
        for next in &mut pictures {
          next.eligible_for_lookup = follows(next);
        }
      }
      let (image, reference) = if stopped {
        (None, None)
      } else {
        (image, reference)
      };
      let cost = started.and_then(|(request, start)| {
        Some(Box::new(trace::Work {
          behind: last.since(job.start),
          cancelled: stopped,
          request,
          advancing: job.advancing,
          queued: job.start,
          started: start,
          finished: Instant::now(),
          measurement: engine.finish_measurement()?,
        }))
      });
      if !stopped {
        incoming.schedule(&job, &root, &proxies);
        notify = job.wake;
      }
      settle = if job.advancing {
        began
      } else {
        Instant::now() + SEEK_SETTLE
      };
      Ready::Frame(Box::new(Displayed {
        cameras,
        original,
        outgoing: job.inspect_outgoing.clone(),
        observer: (job.mode == Mode::Scene).then(|| job.pose.into()),
        look: job.look,
        cost,
        prefetched: false,
        epoch: job.epoch,
        framing_generation: job.framing_generation,
        at: job.at,
        latency: job.start.elapsed(),
        image,
        reference,
      }))
    } else if let Some(queue) = &mut thumbs
      && let Some(ThumbnailRequest { tile: id, artwork }) = queue.todo.pop_front()
    {
      task = if id.time.is_some() {
        trace::Task::Strip
      } else {
        trace::Task::Thumbnail
      };
      let project = if id.reference {
        queue
          .reference
          .as_deref()
          .context("reference strip is unavailable")
      } else {
        Ok(queue.project.as_ref())
      };
      let image = project
        .and_then(|p| {
          if id.time.is_none() && p.clip(&id.id).is_err() && p.shot(&id.id).is_err() {
            engine.with_originals(|engine| thumbnail(engine, p, &id, artwork))
          } else {
            thumbnail(&mut engine, p, &id, artwork)
          }
        })
        .map_err(format_error);
      Ready::Thumbnail(queue.epoch, id, image)
    } else if let Some(path) = files.1.pop_front() {
      task = trace::Task::File;
      let sample = engine
        .with_originals(|engine| FileSample::read(&files.2, engine, &path))
        .map_err(format_error);
      Ready::File(files.0, path, sample)
    } else {
      thumbs = None;
      continue;
    };
    last.finish(task, began);
    if tx.send(ready).is_err() {
      break;
    }
    // Publish the complete pair before waking the UI. One pending
    // notification covers all results until the next poll.
    if let Some((signal, reason)) = notify {
      let _ = signal.try_send(reason);
    }
  }
  Ok(())
}

pub struct Preview {
  pub quality: Quality,
  pub color_draft: bool,
  trace: trace::Trace,
  pub scopes: bool,
  pub warnings: bool,
  tx: Sender<Command>,
  rx: Receiver<Ready>,
  target: Time,
  orbit: Orbit,
  pub(crate) interactive_ready: Option<async_channel::Sender<Wake>>,
  scrub_in_flight: bool,
  scheduled: std::collections::BTreeSet<Time>,
  future: BTreeMap<Time, Displayed>,
  pub hits: u64,
  epoch: u64,
  active_epoch: Arc<AtomicU64>,
  #[cfg(feature = "visual-tests")]
  withheld: Option<u64>,
  #[cfg(feature = "visual-tests")]
  delay_start: bool,
  batch: u64,
  latest: Option<Displayed>,
  held: Option<live::Held>,
  framing: trails::overview::Framing,
  screen_time: trace::ScreenTime,
  pub thumbs: BTreeMap<Id, Image>,
  pub strip: BTreeMap<Tile, Image>,
  pub files: FileTiles,
  wants: Vec<ThumbnailRequest>,
  strip_reference: std::sync::Weak<Project>,
  pub pending: usize,
  pub error: Option<String>,
  pub presented: u64,
}

/// A late clock can skip past the end of the lookahead queue. Rescue the
/// closest completed frame before discarding old entries. Paused requests
/// and explicit repositioning only accept an exact time.
fn take_buffered<T>(future: &mut BTreeMap<Time, T>, target: Time, playing: bool) -> Option<T> {
  let at = if playing {
    *future.range(..=target).next_back()?.0
  } else {
    target
  };
  future.remove(&at)
}

impl Preview {
  pub fn new(root: MediaRoot) -> Result<Self> {
    let (tx, requests) = mpsc::channel();
    let (ready, rx) = mpsc::channel();
    let active_epoch = Arc::new(AtomicU64::new(0));
    let worker_epoch = active_epoch.clone();
    thread::Builder::new()
      .name("preview renderer".into())
      .spawn(move || {
        if let Err(error) = run(root, requests, ready.clone(), &worker_epoch) {
          let _ = ready.send(Ready::Failed(format_error(error)));
        }
      })?;
    Ok(Self {
      tx,
      rx,
      target: Time::ZERO,
      orbit: Orbit::default(),
      interactive_ready: None,
      scrub_in_flight: false,
      trace: Default::default(),
      quality: Quality::default(),
      color_draft: false,
      scopes: false,
      warnings: false,
      scheduled: Default::default(),
      future: Default::default(),
      hits: 0,
      epoch: 0,
      active_epoch,
      #[cfg(feature = "visual-tests")]
      withheld: None,
      #[cfg(feature = "visual-tests")]
      delay_start: false,
      batch: 0,
      latest: None,
      held: None,
      framing: Default::default(),
      screen_time: Default::default(),
      thumbs: BTreeMap::new(),
      strip: BTreeMap::new(),
      files: Default::default(),
      wants: vec![],
      strip_reference: Default::default(),
      pending: 0,
      error: None,
      presented: 0,
    })
  }

  pub fn update_root(&mut self, root: MediaRoot) {
    let _ = self.tx.send(Command::Locations(root));
    self.file_tiles(None, std::iter::empty(), true);
  }

  pub fn use_proxies(&mut self, m: &Model, playing: bool, files: ProxyFiles) {
    self.advance_epoch();
    self.batch += 1;
    self.wants.clear();
    self.thumbs.clear();
    self.strip.clear();
    self.pending = 0;
    let _ = self.tx.send(Command::Proxies(files));
    self.request(m, FrameChange::Continue, playing);
  }

  pub fn solo_frame(&self, reference: bool) -> Option<model::SoloFrame> {
    self.latest.as_ref().filter(|s| s.epoch == self.epoch)?;
    self.image(reference)?.as_ref().ok()?.solo
  }

  pub fn inputs(&self, reference: bool) -> Option<PreviewInputs> {
    Some(self.image(reference)?.as_ref().ok()?.inputs)
  }

  pub fn monitor_size(&self, reference: bool) -> Option<Size> {
    self.image(reference)?.as_ref().ok().map(|still| still.size)
  }

  /// The same view and graph are still on screen. Retain that picture
  /// until a replacement arrives. The old queue cannot repopulate it.
  pub fn set_quality(&mut self, m: &Model, quality: Quality, playing: bool) {
    if self.quality != quality {
      self.quality = quality;
      self.request(m, FrameChange::Refresh, playing);
    }
  }

  fn advance_epoch(&mut self) {
    self.epoch += 1;
    self.color_draft = false;
    self.active_epoch.store(self.epoch, Ordering::Relaxed);
    self.orbit = Orbit::default();
    self.scrub_in_flight = false;
    self.scheduled.clear();
    self.future.clear();
  }

  /// Queue a short rolling window in sequence time, including inputs on
  /// the far side of a cut. A seek or a new document invalidates the whole
  /// window. Presentation stays on the audio clock even when decoding races ahead.
  pub fn request(&mut self, m: &Model, change: FrameChange, playing: bool) {
    self.schedule(
      m,
      change,
      if playing {
        Demand::Playback
      } else {
        Demand::Parked
      },
      None,
    );
  }

  /// Only the parked monitor pair uses the proposed graph. Thumbnail,
  /// audio and export jobs continue to read the actual working project.
  pub fn preview_color(&mut self, m: &Model, edit: &review_core::Edit) -> Result<()> {
    let graph = m.project.edit(std::slice::from_ref(edit))?;
    self.schedule(
      m,
      FrameChange::Refresh,
      Demand::Parked,
      Some(Arc::new(graph)),
    );
    Ok(())
  }

  /// Leave one complete pair in flight. The model already contains
  /// the latest pointer position, including a reversal in direction.
  pub fn scrub(&mut self, m: &Model) {
    if !self.scrub_in_flight {
      self.schedule(m, FrameChange::Continue, Demand::Scrub, None);
    }
  }

  pub fn end_scrub(&mut self, m: &Model, resume: bool) {
    if resume || self.scrub_in_flight {
      self.request(m, FrameChange::Continue, resume);
    }
  }

  fn schedule(
    &mut self,
    m: &Model,
    change: FrameChange,
    demand: Demand,
    draft: Option<Arc<Project>>,
  ) {
    let now = m.current();
    let playing = demand == Demand::Playback;
    let leaving_scrub = std::mem::take(&mut self.scrub_in_flight);
    // A release can replace an unfinished scrub. Schedule the exact
    // release slot before resuming the transport in either direction.
    if change != FrameChange::Continue
      || now < self.target
      || ((!playing || leaving_scrub) && now != self.target)
    {
      #[cfg(feature = "visual-tests")]
      let holding_move = (demand == Demand::Scrub
        || matches!(
          change,
          FrameChange::Seek | FrameChange::Refresh | FrameChange::QueueOnly
        ))
        && self.delay_start
        && self.withheld == Some(self.epoch);
      self.advance_epoch();
      #[cfg(feature = "visual-tests")]
      if holding_move {
        self.withheld = Some(self.epoch);
      }
      // A seek or refresh retires queued work but the last complete picture can
      // remain on screen. Never relabel an error as a different shot.
      if change == FrameChange::Replace
        || self.latest.as_ref().is_some_and(|frame| {
          frame.image.as_ref().is_some_and(Result::is_err)
            || frame.reference.as_ref().is_some_and(Result::is_err)
        })
      {
        self.latest = None;
        self.held = None;
      } else if change == FrameChange::QueueOnly
        && let Some(front) = &mut self.latest
      {
        // The active shot survived the edit. Its lookahead did not.
        front.epoch = self.epoch;
        self.scheduled.insert(front.at);
      }
    }
    self.target = now;
    if draft.is_some() {
      self.color_draft = true;
    }
    if self.orbit.rendering {
      // Poll will sample the newest pose and time after the in-flight
      // pair arrives. Cancelling here can starve every frame of a drag.
      return;
    }
    let replace_view = self
      .orbit
      .schedule(ViewAngle::requested(m), m.look.as_ref());
    if replace_view {
      self.scheduled.clear();
      self.future.clear();
    }
    let duration = m.playback_end();
    let playing = playing && duration > Time::ZERO;
    let step = m.step();
    let screen = Screen::new(self.quality, m.reference.is_some());
    let count = if playing {
      self.orbit.lookahead(screen.count(m, step))
    } else {
      0
    };
    let start = m.frame_start(now);
    let mut times = Vec::with_capacity(count as usize + 1);
    times.push(now);
    for n in 1..=count {
      if let Ok(t) = step.times(n).and_then(|t| start.plus(t))
        && t < duration
      {
        times.push(t);
      }
    }
    let until = *times.last().unwrap();
    self.scheduled.retain(|t| *t >= now && *t <= until);
    if let Some(mut frame) = take_buffered(&mut self.future, now, playing)
      && self.current_slot().is_none_or(|at| frame.at > at)
    {
      self.hits += 1;
      frame.prefetched = true;
      self.present(frame, m);
    }
    self.future.retain(|t, _| *t > now && *t <= until);
    let wake = if self.orbit.rendering {
      Some(Wake::Turn)
    } else if demand == Demand::Scrub {
      Some(Wake::Scrub)
    } else if !playing
      && (matches!(change, FrameChange::Seek | FrameChange::Refresh) || leaving_scrub)
    {
      Some(Wake::Seek)
    } else {
      None
    };
    let mut pictures = vec![];
    if let Some(subject) = m.subject()
      && match &subject {
        Subject::Sequence(_) => m.total() > Time::ZERO,
        Subject::Source(id) => model::is_picture(&m.project, id),
      }
    {
      for at in times {
        if !self.scheduled.insert(at) {
          continue;
        }
        pictures.push(Request {
          advancing: playing,
          eligible_for_lookup: false,
          wake: wake.and_then(|why| self.interactive_ready.clone().map(|signal| (signal, why))),
          screen,
          measurement: self.trace.next_request(),
          epoch: self.epoch,
          start: Instant::now(),
          subject: subject.clone(),
          at,
          project: draft.as_ref().unwrap_or(&m.project).clone(),
          performance: m.driving_layer().cloned(),
          reference: m.reference.as_ref().map(|r| {
            if m.grade_comparison().is_some() {
              draft.as_ref().unwrap_or(&r.project).clone()
            } else {
              r.project.clone()
            }
          }),
          alignment: m.alignment,
          clip_view: m.clip_view,
          camera_pair: m.camera_pair(),
          mode: m.view_mode(),
          inspect_outgoing: m.outgoing_choice().cloned(),
          pose: m.pose(),
          look: m.look.clone(),
          frame_layer: m.expanded_layer.clone().filter(|_| m.frame_layer),
          path: self.framing.requests(
            m,
            at,
            demand == Demand::Parked && change == FrameChange::Refresh && self.held.is_some(),
          ),
          framing_generation: self.framing.generation,
          visibility: m.visibility.clone(),
          archived: m.archived_sequence().is_some(),
          scopes: self.scopes,
          warnings: self.warnings,
          table_space: m.table_space,
          before_grade: m
            .grade_comparison()
            .map(|(owner, pass)| (owner.clone(), pass.clone())),
        });
      }
    }
    // Empty sequences have no worker result to wait for.
    self.orbit.rendering &= !pictures.is_empty();
    self.scrub_in_flight = demand == Demand::Scrub && !pictures.is_empty();
    if self
      .tx
      .send(Command::Schedule {
        epoch: self.epoch,
        replace_view,
        advancing: playing,
        from: now,
        until,
        pictures,
      })
      .is_err()
      && self.error.is_none()
    {
      self.error = Some("Renderer unavailable".into());
    }
  }

  /// Swap both panes and their overlays in one operation. The front
  /// surfaces stay immutable for as long as GPUI retains them.
  fn present(&mut self, mut frame: Displayed, m: &Model) {
    frame.select_placement(m);
    self.presented += 1;
    self.held = None;
    self.latest = Some(frame);
  }

  /// Wait only for the next actual slot of this epoch. Audio inputs,
  /// one-frame shots at the end and empty comparisons may have no work
  /// scheduled beyond the picture that is already on display.
  pub fn first_motion_ready(&self) -> bool {
    self.error.is_some()
      || self
        .scheduled
        .iter()
        .find(|&&t| t > self.target)
        .is_none_or(|t| self.future.contains_key(t))
  }

  pub fn buffered(&self) -> usize {
    self.future.len()
  }

  pub fn invalidate_reference(&mut self) {
    self.strip_reference = Default::default();
  }

  /// Keep the hidden library and timeline warm in cinema. Only the
  /// visible cards of a paused person picker can request new pictures.
  pub fn park_thumbnails(
    &mut self,
    m: &Model,
    invalid: Option<&std::collections::BTreeSet<Id>>,
    samples: Vec<Tile>,
  ) {
    if let Some(ids) = invalid {
      self.thumbs.retain(|id, _| !ids.contains(id));
      self
        .strip
        .retain(|tile, _| tile.reference || !tile.affected_by(ids));
    }
    let wanted: Vec<_> = samples
      .into_iter()
      .filter(|t| matches!(t.view, TileView::Person { .. }))
      .map(|tile| ThumbnailRequest {
        tile,
        artwork: false,
      })
      .collect();
    if self.wants == wanted && invalid.is_none() {
      return;
    }
    self.strip.retain(|tile, _| {
      !matches!(tile.view, TileView::Person { .. }) || wanted.iter().any(|item| &item.tile == tile)
    });
    self.wants = wanted;
    self.send_thumbnails(m, None);
  }

  pub fn thumbnails(
    &mut self,
    m: &Model,
    ids: Vec<Id>,
    samples: Vec<Tile>,
    artwork: impl Fn(&Tile) -> bool,
    invalid: Option<&std::collections::BTreeSet<Id>>,
  ) {
    let reference = m
      .reference
      .as_ref()
      .filter(|_| samples.iter().any(|t| t.reference))
      .map(|a| a.project.clone());
    let current = reference.as_ref().map(Arc::downgrade).unwrap_or_default();
    let changed = !self.strip_reference.ptr_eq(&current);
    self.strip_reference = current;
    let mut seen = std::collections::BTreeSet::new();
    let wanted: Vec<_> = ids
      .into_iter()
      .map(|id| Tile::live(id, None))
      .chain(samples)
      .filter(|tile| seen.insert(tile.clone()))
      .map(|tile| ThumbnailRequest {
        artwork: artwork(&tile),
        tile,
      })
      .collect();
    if !changed
      && invalid.is_none_or(|ids| !seen.iter().any(|tile| tile.affected_by(ids)))
      && wanted == self.wants
    {
      return;
    }
    self.wants = wanted;
    let valid = |id: &Id| invalid.is_none_or(|set| !set.contains(id));
    self
      .thumbs
      .retain(|id, _| valid(id) && seen.contains(&Tile::live(id.clone(), None)));
    self.strip.retain(|tile, _| {
      seen.contains(tile)
        && if tile.reference {
          !changed
        } else {
          invalid.is_none_or(|ids| !tile.affected_by(ids))
        }
    });
    self.send_thumbnails(m, reference);
  }

  fn send_thumbnails(&mut self, m: &Model, reference: Option<Arc<Project>>) {
    self.batch += 1;
    let todo: VecDeque<_> = self
      .wants
      .iter()
      .filter(|request| {
        let tile = &request.tile;
        let project = if tile.reference {
          reference.as_deref()
        } else {
          Some(m.project.as_ref())
        };
        // Retain the displayed sample while upgrading its metadata.
        let needed = match self.tile(tile) {
          None => true,
          Some(Ok(still)) => request.artwork && still.artwork.is_none(),
          Some(Err(_)) => false,
        };
        needed
          && project.is_some_and(|p| {
            model::is_picture(p, &tile.id) || (tile.time.is_some() && p.sequence(&tile.id).is_ok())
          })
      })
      .cloned()
      .collect();
    self.pending = todo.len();
    let _ = self.tx.send(Command::Thumbnails(Thumbs {
      epoch: self.batch,
      project: m.project.clone(),
      reference,
      todo,
    }));
  }

  /// Reuse the first queued sample during playback even if decoding has
  /// not finished. A changing requested instant would cancel every batch.
  pub fn queued_sample(&self, key: &Tile) -> Option<&Tile> {
    self
      .wants
      .iter()
      .map(|r| &r.tile)
      .find(|t| t.same_subject(key))
  }

  pub fn nearest(&self, key: &Tile) -> Option<(&Tile, &Image)> {
    let time = key.time?.as_seconds();
    let before = self.strip.range(..=key).next_back();
    let after = self.strip.range(key..).next();
    [before, after]
      .into_iter()
      .flatten()
      .filter(|(t, _)| t.same_subject(key))
      .min_by(|a, b| {
        let distance = |t: &Tile| (t.time.unwrap_or_default().as_seconds() - time).abs();
        distance(a.0).total_cmp(&distance(b.0))
      })
  }

  pub fn tile(&self, tile: &Tile) -> Option<&Image> {
    if tile.time.is_none() {
      self.thumbs.get(&tile.id)
    } else {
      self.strip.get(tile)
    }
  }

  #[cfg(feature = "visual-tests")]
  pub fn withhold_frames(&mut self, blocked: bool, playing: bool, paused: bool) {
    self.delay_start = blocked && !playing;
    self.withheld = (blocked && (playing || paused)).then_some(self.epoch);
  }

  pub fn poll(&mut self, m: &Model, playing: bool) -> bool {
    #[cfg(feature = "visual-tests")]
    {
      if playing && std::mem::take(&mut self.delay_start) {
        self.withheld = Some(self.epoch);
      }
      if (playing || self.delay_start) && self.withheld == Some(self.epoch) {
        return false;
      }
      self.withheld = None;
    }
    let mut changed = false;
    let mut turned = false;
    let mut scrubbed = false;
    while let Ok(item) = self.rx.try_recv() {
      match item {
        Ready::Frame(frame) => {
          let frame = *frame;
          let obsolete = frame.epoch != self.epoch
            || frame.observer != self.orbit.scheduled
            || frame.look != self.orbit.look;
          self.trace.received(&frame, obsolete);
          if obsolete {
            continue;
          }
          turned |= std::mem::take(&mut self.orbit.rendering);
          if frame.at > self.target {
            if self.scheduled.contains(&frame.at) {
              self.future.insert(frame.at, frame);
            }
            continue;
          }
          if frame.at == self.target
            || (playing && self.current_slot().is_none_or(|at| at < frame.at))
          {
            scrubbed |= std::mem::take(&mut self.scrub_in_flight);
            self.present(frame, m);
          } else {
            continue;
          }
        }
        Ready::Thumbnail(batch, id, image) if batch == self.batch => {
          self.pending = self.pending.saturating_sub(1);
          if id.time.is_none() {
            self.thumbs.insert(id.id, image);
          } else {
            self.strip.insert(id, image);
          }
        }
        Ready::File(batch, path, sample) if batch == self.files.epoch => {
          self.files.pending = self.files.pending.saturating_sub(1);
          self.files.samples.insert(path, sample);
        }
        Ready::Failed(message) => {
          self.error = Some(message);
          self.pending = 0;
          self.files.pending = 0;
        }
        _ => continue,
      }
      changed = true;
    }
    if scrubbed && self.target != m.current() {
      self.scrub(m);
    } else if turned
      && (self.at() != Some(self.target)
        || self.orbit.scheduled != ViewAngle::requested(m)
        || self.orbit.look != m.look)
    {
      self.request(m, FrameChange::Continue, playing);
    }
    changed
  }

  pub fn shown_observer(&self) -> Option<ViewAngle> {
    let frame = self.latest.as_ref()?;
    if frame.image.as_ref().is_some_and(Result::is_ok)
      || frame.reference.as_ref().is_some_and(Result::is_ok)
    {
      frame.observer
    } else {
      None
    }
  }

  pub fn stack_slots(&self, reference: bool) -> usize {
    match self.image(reference) {
      Some(Ok(frame)) => match &frame.overlay {
        Overlay::Scene(guides, _) => guides.spread_layers(),
        _ => 0,
      },
      _ => 0,
    }
  }

  pub fn interacting(&self) -> bool {
    self.orbit.active() || self.scrub_in_flight
  }

  pub fn image(&self, reference: bool) -> Option<&MonitorImage> {
    self.latest.as_ref().and_then(|s| {
      if reference {
        s.reference.as_ref()
      } else {
        s.image.as_ref()
      }
    })
  }
  pub fn source_times(&self, m: &Model) -> Option<FrameTimes> {
    if !self.ready(m) || m.source.is_none() {
      return None;
    }
    self.image(false)?.as_ref().ok()?.timing
  }

  /// A painted image may lag the transport. Only use a slot that still
  /// belongs to the current project, subject and viewing settings.
  pub fn displayed_slot(&self, m: &Model) -> Option<Time> {
    let (epoch, at) = self.screen_time.get()?;
    (epoch == self.epoch && self.error.is_none()).then_some(())?;
    self.image(false)?.as_ref().ok()?;
    m.pane_at(false, m.frame_slot(at))
  }

  /// A retained front picture belongs to an older clock after a jump.
  /// It cannot determine lateness, even if the two times happen to match.
  pub fn current_slot(&self) -> Option<Time> {
    self
      .latest
      .as_ref()
      .filter(|s| s.epoch == self.epoch)
      .map(|s| s.at)
  }

  pub fn at(&self) -> Option<Time> {
    self.latest.as_ref().map(|s| s.at)
  }
  /// The two monitors share a displayed slot. Each caption uses its
  /// own mapping from that slot, independently of the requested time.
  /// Read the member from the picture each pane actually presented. An
  /// earlier revision may point at another range or use a different rate.
  pub fn shown_member(&self, m: &Model, reference: bool) -> Option<review_core::FrameMember> {
    let id = m.source.as_ref()?;
    let project = if reference {
      &m.reference.as_ref()?.project
    } else {
      &m.project
    };
    project.frame_sequence(id)?;
    project
      .render_member(id, self.shown_time(m, reference)?)
      .ok()
  }

  pub fn shown_time(&self, m: &Model, reference: bool) -> Option<Time> {
    if m.plot_source().is_some() {
      return m.monitor_time(reference);
    }
    self.image(reference)?.as_ref().ok()?;
    if reference && m.shot_original_pair() {
      return self.at();
    }
    m.pane_at(reference, self.latest.as_ref()?.slot())
  }

  /// A held recording must not turn into a gap when the requested
  /// side of a dissolve changes, or vice versa.
  pub(crate) fn shown_gap(&self, m: &Model, reference: bool) -> Option<model::Gap> {
    if reference && m.shot_original_pair() && self.image(false).is_some() {
      return self.image(true).is_none().then_some(model::Gap::NoOriginal);
    }
    m.gap_at(reference, self.front_slot(m))
  }

  /// Use the visible slot for labels and links next to the picture.
  /// Audio, animation plots and a first load have no front surface.
  pub fn monitor_slot(&self, m: &Model) -> Time {
    self.at().unwrap_or_else(|| m.current())
  }

  /// A saved selection and its filmed shot have different clocks.
  /// Read the displayed sample on this side, including its own trim.
  pub fn shown_filming<'a>(&self, m: &'a Model, reference: bool) -> Option<(&'a Id, Time)> {
    let id = m.source.as_ref()?;
    let project = if reference {
      &m.reference.as_ref()?.project
    } else {
      &m.project
    };
    let film = project.filmed_input(id)?;
    if film.id == id {
      return None;
    }
    let at = self.shown_time(m, reference)?;
    Some((film.id, film.shot_at(at).ok()?))
  }

  pub fn latency_ms(&self) -> Option<u128> {
    self.latest.as_ref().map(|s| s.latency.as_millis())
  }
  pub fn ready(&self, m: &Model) -> bool {
    self.error.is_some() || (!self.orbit.rendering && self.time_ready(m))
  }

  /// A new view of an already displayed time need not stop playback.
  pub fn time_ready(&self, m: &Model) -> bool {
    self.error.is_some()
      || m.subject().is_none()
      || (m.source.is_none() && m.total() == Time::ZERO)
      || m
        .source
        .as_ref()
        .is_some_and(|id| !model::is_picture(&m.project, id))
      || self.current_slot() == Some(m.current())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_static_model_preview_samples_light_curves_that_affect_its_material() {
    use serde_json::json;
    let scene: Id = "set".parse().unwrap();
    let span = json!({"start":Time::ZERO,"duration":Time::seconds(3)});
    let keys = json!([{"at":Time::ZERO,"value":1},{"at":Time::seconds(2),"value":0}]);
    let glossy = json!({"specular":{"color":[1,1,1],"exponent":40}});
    let item = |id, material| {
      json!({"id":id,"source":"model","span":span,
      "transform":{"width":100,"height":100},"material":material})
    };
    let set = json!({"kind":"scene_3d","duration":Time::seconds(3),"size":{"width":320,"height":180},
      "lighting":{"lights":[{"id":"key","contribution":"specular","intensity":{"keys":keys},
        "source":{"kind":"directional","toward":[0,0,1]},"color":[1,1,1]}]},
      "layers":[item("polished",glossy),item("chalk",json!({})),item("unlit",json!({"unlit":true}))]});
    let edits: Vec<review_core::Edit> = serde_json::from_value(json!([
      {"op":"create","id":"model","name":"Sheet","object":{"kind":"geometry","shape":"panel"}},
      {"op":"create","id":"set","name":"Set","object":set}
    ]))
    .unwrap();
    let p = Project::default().edit(&edits).unwrap();
    for (i, l) in p
      .get(&scene)
      .unwrap()
      .object
      .stage()
      .unwrap()
      .layers
      .iter()
      .enumerate()
    {
      let model = ModelTile::for_layer(&p, &scene, l).unwrap();
      let t = Time::seconds(1);
      assert_eq!(
        model.tile(false, t).time,
        Some(if i == 0 { t } else { Time::ZERO })
      );
    }
  }

  #[test]
  fn a_person_card_is_distinct_from_a_poster_or_another_observation() {
    use review_core::Stitch;
    let id = "source".parse().unwrap();
    let at = Time::seconds(2);
    let card = Tile::person(&id, at, 1, Stitch::Air);
    assert!(card.same_subject(&card));
    for other in [
      Tile::live(id.clone(), None),
      Tile::live(id.clone(), Some(at)),
      Tile::person(&id, at, 2, Stitch::Air),
      Tile::person(&id, at, 1, Stitch::Water),
      Tile::person(&id, Time::millis(2001), 1, Stitch::Air),
      Tile::person(&"other".parse().unwrap(), at, 1, Stitch::Air),
    ] {
      assert_ne!(card, other);
      assert!(!other.same_subject(&card));
      assert!(!card.same_subject(&other));
    }
    assert!(card.affected_by(&std::collections::BTreeSet::from([id])));
  }

  #[test]
  fn a_moving_thumbnail_may_reuse_an_earlier_sample_from_only_the_same_performance() {
    let stage: Id = "actor".parse().unwrap();
    let part: Id = "hand".parse().unwrap();
    let tile = |side: &str, opened: u64, input: u64| {
      let t = Time::millis(input);
      let mut tile = Tile::branch(&stage, &part, t);
      let link = review_core::PerformanceLink {
        owner: "split".parse().unwrap(),
        layer: side.parse().unwrap(),
        source: stage.clone(),
        scene: stage.clone(),
        opened: None,
        local: Time::millis(opened),
      };
      let TileView::Layer(layer) = &mut tile.view else {
        unreachable!()
      };
      layer.driving = Some(Box::new((link, t)));
      tile
    };
    let first = tile("left", 250, 500);
    let later = tile("left", 250, 550);
    assert_ne!(first, later);
    assert!(first.same_subject(&later));
    assert!(!first.same_subject(&tile("right", 250, 500)));
    assert!(!first.same_subject(&tile("left", 350, 500)));
    assert!(!first.same_subject(&Tile::branch(&stage, &part, Time::millis(500))));
  }

  #[test]
  fn a_delayed_clock_uses_the_latest_completed_pair_without_showing_a_future_frame() {
    let mut future = [1, 2, 4, 8].map(|n| (Time::seconds(n), n)).into();
    assert_eq!(take_buffered(&mut future, Time::ZERO, true), None);
    assert_eq!(take_buffered(&mut future, Time::seconds(3), false), None);
    assert_eq!(take_buffered(&mut future, Time::seconds(3), true), Some(2));
    assert_eq!(take_buffered(&mut future, Time::seconds(4), false), Some(4));
    assert_eq!(take_buffered(&mut future, Time::seconds(10), true), Some(8));
  }
}
