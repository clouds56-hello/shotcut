use crate::{
  Display, MediaRoot, Mixer, SAMPLE_RATE, Sources,
  writer::{Stream, Writer},
};
use anyhow::{Context, Result, ensure};
use review_core::{Frame, Id, Picture, Project, Size, Time};
use review_render::{Pixels, Rendered, Renderer};
use std::{
  fs,
  path::{Path, PathBuf},
};

/// Camera preview surfaces have even dimensions for 4:2:0 chroma.
/// Use the same function for a pinned measurement of a monitor image.
pub fn preview_size(size: Size, max: u32) -> Size {
  let factor = (max as f64 / f64::from(size.width.max(size.height))).min(1.);
  let even = |n: u32| ((n as f64 * factor * 0.5).round() as u32).max(1) * 2;
  Size {
    width: even(size.width),
    height: even(size.height),
  }
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Measurement {
  pub inputs: crate::SourceCost,
  pub presentation: crate::PresentationCost,
}

/// A worker owns one device, the native surface bridge and reusable sources.
pub struct Engine {
  pub renderer: Renderer,
  pub display: Display,
  sources: Sources,
}

impl Engine {
  pub fn new(root: MediaRoot) -> Result<Self> {
    let renderer = Renderer::new()?;
    let display = Display::new(renderer.gpu())?;
    Ok(Self {
      renderer,
      display,
      sources: Sources::new(root),
    })
  }

  /// Keep the monitor cursor in place when the same worker later
  /// samples other times for an inspector, filmstrip or file tile.
  pub fn monitor_frame<R>(&mut self, draw: impl FnOnce(&mut Self) -> R) -> R {
    let marker = self.sources.begin_monitor();
    let result = draw(self);
    self.sources.end_monitor(marker);
    result
  }

  /// Scheduling hint only. A draw still checks the path, file stamp,
  /// description and sample before borrowing a cursor.
  pub fn can_continue_video(&self, media: &review_core::Media, at: Time) -> bool {
    self.sources.can_continue_video(media, at)
  }

  /// Allow only consecutive, already scheduled playback pictures to
  /// overlap service checks. All other rendering uses a fresh lookup.
  pub fn with_queued_lookup<R>(
    &mut self,
    current: Option<crate::QueuedLookup>,
    next: Option<&mut Option<crate::QueuedLookup>>,
    draw: impl FnOnce(&mut Self) -> R,
  ) -> R {
    self.sources.checks.current = current;
    self.sources.checks.requested = next.is_some();
    let result = draw(self);
    let checks = std::mem::take(&mut self.sources.checks);
    if let Some(slot) = next {
      *slot = checks.next;
    }
    result
  }

  /// Offer a concurrently decoded input for the second pane of the
  /// current monitor frame. Unused offers expire at the end of the pair.
  pub fn offer_monitor_video(&mut self, reader: crate::PreparedVideo) {
    self.sources.prepare_frame([reader]);
  }

  /// Keep the readers used in this advancing frame, including both
  /// monitors and every layer of a transition. A superseded 4K cursor
  /// can otherwise hold two large surfaces and its own decoder queue
  /// through an entire unrelated shot. Scrubbing uses a separate policy.
  pub fn playback_frame<R>(
    &mut self,
    prepared: impl IntoIterator<Item = crate::PreparedVideo>,
    draw: impl FnOnce(&mut Self) -> R,
  ) -> R {
    self.sources.prepare_frame(prepared);
    let marker = self.sources.marker();
    let result = self.monitor_frame(draw);
    self.sources.retire_unused(marker);
    result
  }

  /// A future Scene can cross the cut before the monitor does. Keep
  /// readers for retained projections until their last slot passes the
  /// playhead. The same input and cursor budgets apply to both panes.
  pub fn scene_playback_frame<R>(
    &mut self,
    playhead: Time,
    at: Time,
    prepared: impl IntoIterator<Item = crate::PreparedVideo>,
    draw: impl FnOnce(&mut Self) -> R,
  ) -> R {
    self.sources.project_slot(playhead, at);
    self.playback_frame(prepared, draw)
  }

  /// Collect timing for an explicitly requested measurement. Regular
  /// rendering has no source or presentation timers or memory queries.
  pub fn start_measurement(&mut self) {
    self.sources.cost = Some(Default::default());
    self.display.measure();
  }

  pub fn finish_measurement(&mut self) -> Option<Measurement> {
    let presentation = self.display.finish_measurement();
    let inputs = self.sources.finish_cost(self.renderer.gpu())?;
    Some(Measurement {
      inputs,
      presentation: presentation?,
    })
  }

  /// Replace host locations while keeping the device and unaffected inputs alive.
  pub fn update_root(&mut self, root: MediaRoot) {
    self.sources.update_root(root);
  }

  /// Install the local preview set explicitly on a viewer engine.
  pub fn use_proxies(&mut self, files: crate::ProxyFiles) {
    self.sources.use_proxies(files);
  }

  /// Input choices for the last composed picture, independent of tracing.
  pub fn preview_inputs(&self) -> crate::PreviewInputs {
    self.sources.proxies.counts
  }

  /// File inspection, original comparisons and archived delivery
  /// previews may bypass a pool without flushing other readers.
  pub fn with_originals<T>(&mut self, render: impl FnOnce(&mut Self) -> T) -> T {
    let files = std::mem::take(&mut self.sources.proxies.files);
    let result = render(self);
    self.sources.proxies.files = files;
    result
  }

  pub fn render(&mut self, project: &Project, frame: &Frame, size: Size) -> Result<Rendered> {
    self.render_while(project, frame, size, &|| true)
  }

  /// Abandon the frame at a source boundary if the view has moved on.
  pub fn render_while(
    &mut self,
    project: &Project,
    frame: &Frame,
    size: Size,
    current: &dyn Fn() -> bool,
  ) -> Result<Rendered> {
    self.sources.proxies.counts = Default::default();
    let mut inputs = self.sources.inputs(project, &frame.sources(), current);
    self.renderer.render_frame(frame, size, &mut inputs)
  }

  pub fn observe(
    &mut self,
    project: &Project,
    picture: &Picture,
    size: Size,
    observer: review_render::Observer,
  ) -> Result<(Rendered, review_render::Guides)> {
    self.observe_while(project, picture, size, observer, &|| true)
  }

  /// Apply the same cancellation rule to spatial observation.
  pub fn observe_while(
    &mut self,
    project: &Project,
    picture: &Picture,
    size: Size,
    observer: review_render::Observer,
    current: &dyn Fn() -> bool,
  ) -> Result<(Rendered, review_render::Guides)> {
    self.sources.proxies.counts = Default::default();
    self.sources.observing(|sources| {
      let mut inputs = sources.inputs(project, &picture.sources(), current);
      self
        .renderer
        .observe_scene(Some(project), picture, size, observer, &mut inputs)
    })
  }

  pub fn picture(&mut self, project: &Project, picture: &Picture, size: Size) -> Result<Rendered> {
    self.picture_while(project, picture, size, &|| true)
  }

  /// Apply the same cancellation rule to a source or isolated shot.
  pub fn picture_while(
    &mut self,
    project: &Project,
    picture: &Picture,
    size: Size,
    current: &dyn Fn() -> bool,
  ) -> Result<Rendered> {
    self.sources.proxies.counts = Default::default();
    let mut inputs = self.sources.inputs(project, &picture.sources(), current);
    self.renderer.render(picture, size, &mut inputs)
  }

  /// Inspect the last sample used for a direct recording on this worker.
  pub fn frame_times(&self, id: &Id) -> Option<crate::FrameTimes> {
    self.sources.frame_times(id)
  }

  pub fn pixels(&mut self, project: &Project, sequence: &Id, at: Time) -> Result<Pixels> {
    let frame = project.frame(sequence, at)?;
    let rendered = self.render(project, &frame, frame.size)?;
    self.renderer.capture(&rendered)
  }
}

fn parent(path: &Path) -> Result<&Path> {
  ensure!(path.file_name().is_some(), "expected an output file name");
  ensure!(!path.try_exists()?, "output already exists");
  Ok(
    path
      .parent()
      .filter(|d| !d.as_os_str().is_empty())
      .unwrap_or(Path::new(".")),
  )
}

pub fn save_png(pixels: &Pixels, path: &Path) -> Result<()> {
  let mut temp = tempfile::NamedTempFile::new_in(parent(path)?)?;
  use image::ImageEncoder;
  image::codecs::png::PngEncoder::new(&mut temp).write_image(
    &pixels.rgba,
    pixels.size.width,
    pixels.size.height,
    image::ExtendedColorType::Rgba8,
  )?;
  temp.as_file().sync_all()?;
  temp.persist_noclobber(path)?;
  Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Movie {
  pub frames: u64,
  pub samples: u64,
  pub size: Size,
  pub duration: Time,
}

/// Keep the whole render on one immutable project state. No incomplete
/// movie is ever exposed at the requested path.
pub fn export(
  root: MediaRoot,
  project: &Project,
  sequence: &Id,
  path: &Path,
  hardware: bool,
) -> Result<Movie> {
  encode(root, project, sequence, path, hardware)?.publish()
}

/// A complete movie on the destination volume. Publication cannot replace
/// another writer's output. Dropping the handle discards the staged bytes.
pub struct PreparedMovie {
  directory: tempfile::TempDir,
  destination: PathBuf,
  result: Movie,
}

impl PreparedMovie {
  fn file(&self) -> PathBuf {
    self.directory.path().join("render.mp4")
  }
  pub fn details(&self) -> Movie {
    self.result
  }
  pub fn identity(&self, full: bool) -> Result<review_core::SourceIdentity> {
    crate::file_identity(&self.file(), full)
  }
  pub fn publish(self) -> Result<Movie> {
    fs::hard_link(self.file(), &self.destination)?;
    Ok(self.result)
  }
}

/// Encode without holding a history lock. Callers can save the exact input
/// and the completed output identity before making the movie available.
pub fn encode(
  root: MediaRoot,
  project: &Project,
  sequence: &Id,
  path: &Path,
  hardware: bool,
) -> Result<PreparedMovie> {
  let directory = parent(path)?.canonicalize()?;
  let destination = directory.join(path.file_name().context("expected a movie name")?);
  let temp = tempfile::tempdir_in(directory)?;
  let target = temp.path().join("render.mp4");
  let mut sound = Mixer::new(&root, project, sequence)?;
  let seq = project.sequence(sequence)?;
  let duration = project
    .duration(sequence)?
    .context("sequence duration missing")?;
  ensure!(duration > Time::ZERO, "nothing to export");
  let mut engine = Engine::new(root)?;
  let mut writer = Writer::new(
    &target,
    seq.size,
    seq.frame_duration,
    duration,
    sound.active(),
    hardware,
  )?;
  let mut frames = 0u64;
  let mut samples = 0;
  let total = if sound.active() {
    duration.units_ceil(SAMPLE_RATE)?
  } else {
    0
  };
  loop {
    let at = seq.frame_duration.times(frames)?;
    if at >= duration && samples >= total {
      break;
    }
    let prefer_audio = Time::new(samples, SAMPLE_RATE)? < at;
    match writer
      .next(at < duration, samples < total, prefer_audio)
      .with_context(|| format!("encoding frame {frames}, audio sample {samples}"))?
    {
      Stream::Video => {
        let frame = project.frame(sequence, at)?;
        let rendered = engine.render(project, &frame, seq.size)?;
        let buffer = engine.display.movie(engine.renderer.gpu(), &rendered)?;
        writer.frame(&buffer, at)?;
        frames += 1;
      }
      Stream::Audio => {
        let end = total.min(samples.saturating_add(4096));
        writer.audio(samples, &sound.render(samples..end)?)?;
        samples = end;
      }
    }
  }
  writer.finish()?;
  fs::File::options().write(true).open(&target)?.sync_all()?;
  Ok(PreparedMovie {
    directory: temp,
    destination,
    result: Movie {
      frames,
      samples,
      size: seq.size,
      duration,
    },
  })
}
