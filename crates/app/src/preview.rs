//! Latest-frame scheduling. Thumbnail work yields at every picture. The
//! render worker owns one Metal device and sends retained surfaces to GPUI.
use crate::{
  model::{self, Mode, Model, Visibility},
  transport::Subject,
};
use anyhow::{Context, Result};
use review_core::{Id, Picture, Project, Size, Time};
use review_media::{Engine, FrameTimes, MediaRoot, PreviewSurface, SAMPLE_RATE};
use review_render::{Guides, Observer};
use std::{
  collections::{BTreeMap, VecDeque},
  sync::{
    Arc,
    mpsc::{self, Receiver, Sender},
  },
  thread,
  time::{Duration, Instant},
};
mod files;
pub use files::FileSample;
use files::FileTiles;

pub type Image = std::result::Result<Still, String>;

#[derive(Clone)]
pub enum Overlay {
  None,
  Gate {
    ratio: f32,
    target: Option<review_render::Point>,
  },
  Scene(Arc<Guides>),
}
#[derive(Clone)]
pub struct Still {
  pub timing: Option<FrameTimes>,
  pub surface: PreviewSurface,
  pub size: Size,
  pub overlay: Overlay,
}

struct Request {
  epoch: u64,
  start: Instant,
  subject: Subject,
  at: Time,
  project: Arc<Project>,
  reference: Option<Arc<Project>>,
  mode: Mode,
  alignment: model::Alignment,
  inspect_outgoing: Option<Id>,
  pose: Observer,
  frame_layer: Option<(Id, Id)>,
  visibility: Visibility,
}

enum ViewSample {
  Sequence(Box<review_core::Frame>),
  Picture(Box<Picture>),
}

impl Request {
  fn resolve(&self, p: &Project, reference: bool) -> Result<Option<ViewSample>> {
    match &self.subject {
      Subject::Source(id) => {
        let picture = model::source_picture(p, id, self.at)?;
        Ok(Some(ViewSample::Picture(Box::new(picture))))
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
          .filter(|_| self.mode != Mode::Camera);
        let Ok(sample) = alignment.locate(p, &self.project, id, self.at, outgoing) else {
          // An unmatched placement or an intentional gap is not a decode error.
          return Ok(None);
        };
        if self.mode != Mode::Camera {
          let picture = p.picture(&sample.cut.shot, sample.local)?;
          return Ok(Some(ViewSample::Picture(Box::new(picture))));
        }
        Ok(Some(ViewSample::Sequence(Box::new(
          p.frame(id, sample.at)?,
        ))))
      }
    }
  }

  fn render(&self, engine: &mut Engine, reference: bool) -> Option<Image> {
    let project = if reference {
      self.reference.as_ref()?
    } else {
      &self.project
    };
    self.resolve(project, reference).transpose().map(|sample| {
      sample
        .and_then(|s| self.render_sample(engine, project, s, reference))
        .map_err(format_error)
    })
  }

  fn render_sample(
    &self,
    engine: &mut Engine,
    project: &Project,
    sample: ViewSample,
    reference: bool,
  ) -> Result<Still> {
    let max = if self.reference.is_some() { 800 } else { 1280 };
    let mut picture = match sample {
      ViewSample::Sequence(mut frame) => {
        self.visibility.frame(&mut frame);
        let rendered = engine.render(project, &frame, fit(frame.size, max))?;
        return Ok(Still {
          timing: None,
          surface: engine.display.preview(engine.renderer.gpu(), &rendered)?,
          size: rendered.size,
          overlay: Overlay::None,
        });
      }
      ViewSample::Picture(picture) => picture,
    };
    let mut pose = self.pose;
    if self.mode == Mode::Scene
      && let Some((owner, selected)) = &self.frame_layer
      && let review_core::Content::Scene {
        scene,
        at,
        layers,
        lighting,
        ..
      } = &picture.content
      && scene == owner
    {
      // Resolve the inspection center before hide/solo. A controller may be
      // disabled in the document, with no corresponding plane in the picture.
      pose.focus = layers
        .iter()
        .find(|l| l.layer == *selected)
        .map(|l| {
          if lighting.is_some() {
            l.inspection_box()
          } else {
            l.transform
          }
        })
        .or_else(|| {
          project
            .scene_pose(scene, *at)
            .ok()?
            .get(selected)
            .map(|p| p.world)
        });
    }
    self.visibility.picture(&mut picture);
    let (frame, overlay) = match self.mode {
      Mode::Camera => (
        engine.picture(project, &picture, fit(picture.size, max))?,
        Overlay::None,
      ),
      Mode::Canvas => {
        // Preserve the taking camera's projection and principal point. Its
        // exact gate occupies the same fraction of the expanded picture.
        let ratio = (0.72 / picture.camera.zoom.max(1.)).max(0.05);
        picture.camera.zoom *= ratio;
        picture.post.clear();
        let target = fit(picture.size, max);
        (
          engine.picture(project, &picture, target)?,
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
        let target = if self.reference.is_some() {
          Size {
            width: 768,
            height: 540,
          }
        } else {
          Size {
            width: 1280,
            height: 720,
          }
        };
        let (frame, mut guides) = engine.observe(project, &picture, target, pose)?;
        if let Subject::Source(id) = &self.subject
          && matches!(project.get(id)?.object, review_core::Object::Geometry(_))
        {
          // The neutral studio lamp isn't part of the asset.
          guides.lights.clear();
        }
        (frame, Overlay::Scene(Arc::new(guides)))
      }
    };
    let timing = match (&self.subject, &picture.content) {
      (Subject::Source(id), review_core::Content::Media { input, .. })
        if !reference && !matches!(project.get(id)?.object, review_core::Object::Shot(_)) =>
      {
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
    Ok(Still {
      timing,
      surface: if matches!(self.subject, Subject::Source(_)) {
        engine.display.inspect(engine.renderer.gpu(), &frame)?
      } else {
        engine.display.preview(engine.renderer.gpu(), &frame)?
      },
      size: frame.size,
      overlay,
    })
  }
}

fn fit(size: Size, max: u32) -> Size {
  let factor = (max as f64 / f64::from(size.width.max(size.height))).min(1.);
  let even = |n: u32| ((n as f64 * factor * 0.5).round() as u32).max(1) * 2;
  Size {
    width: even(size.width),
    height: even(size.height),
  }
}

/// A timeline tile carries an exact shot time. Library tiles request the
/// midpoint. A short overlap at the end of a long shot must stay visible.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Tile {
  pub reference: bool,
  pub id: Id,
  pub time: Option<Time>,
}

impl Tile {
  pub fn live(id: Id, time: Option<Time>) -> Self {
    Self {
      reference: false,
      id,
      time,
    }
  }
}

struct Thumbs {
  project: Arc<Project>,
  reference: Option<Arc<Project>>,
  epoch: u64,
  todo: VecDeque<Tile>,
}

fn thumbnail(engine: &mut Engine, p: &Project, Tile { id, time, .. }: &Tile) -> Result<Still> {
  let t = p.duration(id)?.unwrap_or_default();
  let at = time.unwrap_or_else(|| t.portion(1, 2).unwrap_or_default());
  if let Ok(seq) = p.sequence(id) {
    let size = fit(seq.size, 224);
    let rendered = engine.render(p, &p.frame(id, at)?, size)?;
    return Ok(Still {
      timing: None,
      surface: engine.display.preview(engine.renderer.gpu(), &rendered)?,
      size,
      overlay: Overlay::None,
    });
  }
  let picture = if p.shot(id).is_ok() {
    p.picture(id, at)?
  } else {
    model::source_picture(p, id, at)?
  };
  let size = fit(picture.size, 224);
  let rendered = engine.picture(p, &picture, size)?;
  Ok(Still {
    timing: None,
    surface: if p.shot(id).is_ok() {
      engine.display.preview(engine.renderer.gpu(), &rendered)?
    } else {
      engine.display.inspect(engine.renderer.gpu(), &rendered)?
    },
    size,
    overlay: Overlay::None,
  })
}

enum Command {
  Locations(MediaRoot),
  Schedule {
    epoch: u64,
    from: Time,
    until: Time,
    pictures: Vec<Request>,
  },
  Thumbnails(Thumbs),
  Files(u64, VecDeque<String>, Option<Id>),
}

struct Displayed {
  epoch: u64,
  at: Time,
  latency: Duration,
  image: Option<Image>,
  reference: Option<Image>,
}

enum Ready {
  Frame(Displayed),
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

fn run(mut root: MediaRoot, rx: Receiver<Command>, tx: Sender<Ready>) -> Result<()> {
  let mut engine = Engine::new(root.clone())?;
  let mut files = (0, VecDeque::new(), root.clone());
  let mut thumbs: Option<Thumbs> = None;
  let mut pictures = VecDeque::<Request>::new();
  loop {
    let first = if thumbs.is_none() && pictures.is_empty() && files.1.is_empty() {
      let Ok(command) = rx.recv() else { break };
      Some(command)
    } else {
      None
    };
    for request in first.into_iter().chain(rx.try_iter()) {
      match request {
        Command::Locations(updated) => {
          root = updated;
          engine.update_root(root.clone());
          files = (0, VecDeque::new(), root.clone());
        }
        Command::Schedule {
          epoch,
          from,
          until,
          pictures: jobs,
        } => {
          pictures.retain(|job| job.epoch == epoch && job.at >= from && job.at <= until);
          pictures.extend(jobs);
        }
        Command::Thumbnails(jobs) => thumbs = Some(jobs),
        Command::Files(batch, jobs, folder) => files = (batch, jobs, root.select(folder.as_ref())),
      }
    }
    let ready = if let Some(job) = pictures.pop_front() {
      let image = job.render(&mut engine, false);
      let reference = job.render(&mut engine, true);
      Ready::Frame(Displayed {
        epoch: job.epoch,
        at: job.at,
        latency: job.start.elapsed(),
        image,
        reference,
      })
    } else if let Some(queue) = &mut thumbs
      && let Some(id) = queue.todo.pop_front()
    {
      let project = if id.reference {
        queue
          .reference
          .as_deref()
          .context("reference strip is unavailable")
      } else {
        Ok(queue.project.as_ref())
      };
      let image = project
        .and_then(|p| thumbnail(&mut engine, p, &id))
        .map_err(format_error);
      Ready::Thumbnail(queue.epoch, id, image)
    } else if let Some(path) = files.1.pop_front() {
      let sample = FileSample::read(&files.2, &mut engine, &path).map_err(format_error);
      Ready::File(files.0, path, sample)
    } else {
      thumbs = None;
      continue;
    };
    if tx.send(ready).is_err() {
      break;
    }
  }
  Ok(())
}

pub struct Preview {
  tx: Sender<Command>,
  rx: Receiver<Ready>,
  target: Time,
  scheduled: std::collections::BTreeSet<Time>,
  future: BTreeMap<Time, Displayed>,
  pub hits: u64,
  epoch: u64,
  batch: u64,
  latest: Option<Displayed>,
  pub thumbs: BTreeMap<Id, Image>,
  pub strip: BTreeMap<Tile, Image>,
  pub files: FileTiles,
  pub wants: Vec<Tile>,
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
    thread::Builder::new()
      .name("preview renderer".into())
      .spawn(move || {
        if let Err(error) = run(root, requests, ready.clone()) {
          let _ = ready.send(Ready::Failed(format_error(error)));
        }
      })?;
    Ok(Self {
      tx,
      rx,
      target: Time::ZERO,
      scheduled: Default::default(),
      future: Default::default(),
      hits: 0,
      epoch: 0,
      batch: 0,
      latest: None,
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

  /// Queue a short rolling window in sequence time, including inputs on
  /// the far side of a cut. A seek or a new document invalidates the whole
  /// window. Presentation stays on the audio clock even when decoding races ahead.
  pub fn request(&mut self, m: &Model, reset: bool, playing: bool) {
    let now = m.current();
    if reset || now < self.target {
      self.epoch += 1;
      self.scheduled.clear();
      self.future.clear();
      if reset {
        self.latest = None;
      }
    }
    self.target = now;
    let playing = playing && m.duration() > Time::ZERO;
    let count = if playing {
      if m.reference.is_some() { 4 } else { 8 }
    } else {
      0
    };
    let step = m.step();
    let start = m.frame_start(now);
    let mut times = vec![now];
    for n in 1..=count {
      if let Ok(t) = step.times(n).and_then(|t| start.plus(t))
        && t < m.duration()
      {
        times.push(t);
      }
    }
    let until = *times.last().unwrap();
    self.scheduled.retain(|t| *t >= now && *t <= until);
    if let Some(frame) = take_buffered(&mut self.future, now, playing)
      && self
        .latest
        .as_ref()
        .is_none_or(|old| frame.epoch != old.epoch || frame.at > old.at)
    {
      self.hits += 1;
      self.present(frame);
    }
    self.future.retain(|t, _| *t > now && *t <= until);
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
          epoch: self.epoch,
          start: Instant::now(),
          subject: subject.clone(),
          at,
          project: m.project.clone(),
          reference: m.reference.as_ref().map(|r| r.project.clone()),
          alignment: m.alignment,
          mode: if m.spatial_source() {
            Mode::Scene
          } else if m.source.is_some() {
            Mode::Camera
          } else {
            m.mode
          },
          inspect_outgoing: m.inspect_outgoing.clone(),
          pose: m.pose(),
          frame_layer: m.expanded_layer.clone().filter(|_| m.frame_layer),
          visibility: m.visibility.clone(),
        });
      }
    }
    if self
      .tx
      .send(Command::Schedule {
        epoch: self.epoch,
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

  fn present(&mut self, frame: Displayed) {
    self.presented += 1;
    self.latest = Some(frame);
  }

  pub fn buffered(&self) -> usize {
    self.future.len()
  }

  pub fn invalidate_reference(&mut self) {
    self.strip_reference = Default::default();
  }

  pub fn thumbnails(
    &mut self,
    m: &Model,
    ids: Vec<Id>,
    samples: Vec<Tile>,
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
      .collect();
    if !changed
      && invalid.is_none_or(|ids| !seen.iter().any(|tile| ids.contains(&tile.id)))
      && wanted == self.wants
    {
      return;
    }
    self.wants = wanted;
    self.batch += 1;
    let valid = |id: &Id| invalid.is_none_or(|set| !set.contains(id));
    self
      .thumbs
      .retain(|id, _| valid(id) && seen.contains(&Tile::live(id.clone(), None)));
    self.strip.retain(|tile, _| {
      seen.contains(tile)
        && if tile.reference {
          !changed
        } else {
          valid(&tile.id)
        }
    });
    let todo: VecDeque<_> = self
      .wants
      .iter()
      .filter(|tile| {
        let project = if tile.reference {
          reference.as_deref()
        } else {
          Some(m.project.as_ref())
        };
        self.tile(tile).is_none()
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

  pub fn nearest(&self, key: &Tile) -> Option<&Image> {
    let time = key.time?.as_seconds();
    let before = self.strip.range(..=key).next_back();
    let after = self.strip.range(key..).next();
    [before, after]
      .into_iter()
      .flatten()
      .filter(|(t, _)| t.reference == key.reference && t.id == key.id)
      .min_by(|a, b| {
        let distance = |t: &Tile| (t.time.unwrap_or_default().as_seconds() - time).abs();
        distance(a.0).total_cmp(&distance(b.0))
      })
      .map(|(_, image)| image)
  }

  pub fn tile(&self, tile: &Tile) -> Option<&Image> {
    if tile.time.is_none() {
      self.thumbs.get(&tile.id)
    } else {
      self.strip.get(tile)
    }
  }

  pub fn poll(&mut self, playing: bool) -> bool {
    let mut changed = false;
    while let Ok(item) = self.rx.try_recv() {
      match item {
        Ready::Frame(frame) if frame.epoch == self.epoch => {
          if frame.at > self.target {
            if self.scheduled.contains(&frame.at) {
              self.future.insert(frame.at, frame);
            }
            continue;
          }
          if frame.at == self.target
            || (playing && self.latest.as_ref().is_none_or(|p| p.at < frame.at))
          {
            self.present(frame);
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
    changed
  }
  pub fn image(&self, reference: bool) -> Option<&Image> {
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

  pub fn at(&self) -> Option<Time> {
    self.latest.as_ref().map(|s| s.at)
  }
  pub fn latency_ms(&self) -> Option<u128> {
    self.latest.as_ref().map(|s| s.latency.as_millis())
  }
  pub fn ready(&self, m: &Model) -> bool {
    self.error.is_some()
      || m.subject().is_none()
      || (m.source.is_none() && m.total() == Time::ZERO)
      || m
        .source
        .as_ref()
        .is_some_and(|id| !model::is_picture(&m.project, id))
      || self
        .latest
        .as_ref()
        .is_some_and(|s| s.epoch == self.epoch && s.at == m.current())
  }
}

#[derive(Default)]
pub struct Waveform {
  pub data: Vec<f32>,
  pub error: Option<String>,
  work: Option<Receiver<Result<Vec<f32>>>>,
  cancel: Option<Sender<()>>,
}
impl Waveform {
  pub fn request(root: MediaRoot, project: &Arc<Project>, subject: Option<Subject>) -> Self {
    let mut result = Self::default();
    if let Some(subject) = subject
      // The video monitor plays its soundtrack on demand. It never draws
      // an envelope of the whole recording when inspecting a single frame.
      && match &subject {
        Subject::Source(id) => model::is_audio(project, id),
        Subject::Sequence(_) => subject.sound(project),
      }
    {
      let project = project.clone();
      let (tx, rx) = mpsc::channel();
      let (cancel, closed) = mpsc::channel();
      result.work = Some(rx);
      result.cancel = Some(cancel);
      thread::spawn(move || {
        let _ = tx.send(envelope(root, project, subject, closed));
      });
    }
    result
  }
  pub fn pending(&self) -> bool {
    self.work.is_some()
  }
  pub fn poll(&mut self) -> bool {
    if let Some(rx) = &self.work
      && let Ok(data) = rx.try_recv()
    {
      match data {
        Ok(data) => self.data = data,
        Err(e) => self.error = Some(format_error(e)),
      }
      self.work = None;
      return true;
    }
    false
  }
}

fn envelope(
  root: MediaRoot,
  project: Arc<Project>,
  subject: Subject,
  closed: Receiver<()>,
) -> Result<Vec<f32>> {
  let mut mixer = subject.mixer(&project, &root)?;
  let duration = project
    .duration(subject.id())?
    .context("expected a timed source")?;
  let count = duration.units_ceil(SAMPLE_RATE)?;
  let bins = count.min(1100) as usize;
  let mut peaks = vec![0f32; bins];
  let mut n = 0;
  while n < count {
    if closed
      .try_recv()
      .is_err_and(|e| e == mpsc::TryRecvError::Disconnected)
    {
      return Ok(vec![]);
    }
    let end = count.min(n + u64::from(SAMPLE_RATE));
    let data = mixer.render(n..end)?;
    for (i, [l, r]) in data.into_iter().enumerate() {
      let pos = ((u128::from(n) + i as u128) * bins as u128 / u128::from(count)) as usize;
      peaks[pos] = peaks[pos].max(l.abs()).max(r.abs());
    }
    n = end;
  }
  Ok(peaks)
}

#[cfg(test)]
mod tests {
  use super::*;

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
