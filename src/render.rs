//! Local media workers. The viewer and the exporter sample the same timeline and
//! pass the same scene to the compositor. FFmpeg only handles codecs and muxing.
mod cache;
pub(crate) mod clock;
pub(crate) mod continuity;
mod coverage;
pub(crate) use coverage::Coverage;
mod decode;
mod mix;
pub(crate) mod observer;
mod song;
pub(crate) use song::{AudioMode, check_music_copy};
pub(crate) mod output;
mod process;
pub(crate) mod proxy;
mod stack;
mod still;
pub(crate) use stack::{Bindings, LayerInput};
pub(crate) use still::encode_still;

use crate::compositor::{Compositor, Grade, Guide, Input, Layer, Scene};
use crate::effects::Recipe;
use crate::timing::{Point, Sample, Timeline, TransitionKind};
use serde::{Deserialize, Serialize};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub use cache::video;
pub(crate) use decode::{Preloads, poster};
pub(crate) use mix::{MeterPreview, MeterWindow, Peaks};
pub use mix::{audio, cached_audio};

pub(crate) const FPS: u64 = 30;
pub(crate) const DEFAULT_EXPORT_WIDTH: u32 = 1920;

#[derive(Clone, Debug)]
pub struct Plan {
  pub shots: Vec<Shot>,
  pub timeline: Timeline,
  pub recipe: Recipe,
  pub music: Option<Music>,
  pub lut_dir: PathBuf,
  pub stack: Bindings,
}

#[derive(Clone, Debug)]
pub struct Shot {
  pub id: String,
  pub path: PathBuf,
  pub source: Range<u64>,
  pub audio: bool,
  pub still: bool,
  /// Sorted in absolute source milliseconds. None interrupts interpolation.
  pub guides: Vec<(u64, Option<Guide>)>,
}

#[derive(Clone, Debug)]
pub struct Music {
  pub path: PathBuf,
  pub region: Option<crate::soundtrack::Region>,
  pub curve: crate::soundtrack::VolumeCurve,
  pub level: u8,
  pub solo: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
  #[default]
  Program,
  Source,
  Framing,
  SourceIncoming,
  FramingIncoming,
  SourceFollow,
  FramingFollow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Side {
  Outgoing,
  Incoming,
}

impl View {
  pub(crate) fn clip_entry(self, timeline: &Timeline, row: usize, reverse: bool) -> u64 {
    let range = timeline.dominant_range(row);
    let at = if reverse { range.end - 1 } else { range.start };
    if self.locked_side() == Some(Side::Outgoing) && row > 0 {
      at.max(timeline.end_ms(row - 1))
    } else {
      at
    }
  }

  pub fn is_framing(self) -> bool {
    matches!(
      self,
      Self::Framing | Self::FramingIncoming | Self::FramingFollow
    )
  }

  pub(crate) fn single(framing: bool, side: Option<Side>) -> Self {
    match (framing, side) {
      (false, None) => Self::SourceFollow,
      (true, None) => Self::FramingFollow,
      (false, Some(Side::Outgoing)) => Self::Source,
      (true, Some(Side::Outgoing)) => Self::Framing,
      (false, Some(Side::Incoming)) => Self::SourceIncoming,
      (true, Some(Side::Incoming)) => Self::FramingIncoming,
    }
  }

  pub(crate) fn locked_side(self) -> Option<Side> {
    match self {
      Self::Source | Self::Framing => Some(Side::Outgoing),
      Self::SourceIncoming | Self::FramingIncoming => Some(Side::Incoming),
      Self::Program | Self::SourceFollow | Self::FramingFollow => None,
    }
  }

  // Program composites both inputs. Its Inspector, temporary original and
  // framing guide follow the same shot as the timeline at every sample.
  pub(crate) fn side(self, sample: Sample) -> Option<Side> {
    sample.second?;
    Some(self.locked_side().unwrap_or(if sample.progress >= 0.5 {
      Side::Incoming
    } else {
      Side::Outgoing
    }))
  }

  pub(crate) fn point(self, sample: Sample) -> Point {
    match (self.side(sample), sample.second) {
      (Some(Side::Incoming), Some(second)) => second,
      _ => sample.first,
    }
  }

  // Preserve Follow when it already shows the requested shot. A match can
  // also land on the lighter input of a dissolve, which needs an explicit lock.
  pub(crate) fn for_row(self, sample: Sample, row: usize) -> Self {
    let Some(second) = sample.second else {
      return self;
    };
    if self.point(sample).row == row {
      return self;
    }
    let side = if second.row == row {
      Side::Incoming
    } else {
      Side::Outgoing
    };
    Self::single(self.is_framing(), Some(side))
  }
}

#[derive(Debug)]
pub struct Frame {
  pub width: u32,
  pub height: u32,
  pub bgra: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Video {
  pub audio: AudioMode,
  pub range: Range<u64>,
  pub width: u32,
  pub view: View,
  pub output: PathBuf,
  pub cache_dir: PathBuf,
  pub hardware: bool,
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
  if cancel.load(Ordering::Relaxed) {
    return Err("Render cancelled.".into());
  }
  Ok(())
}

fn validate(plan: &Plan, range: &Range<u64>) -> Result<(), String> {
  if plan.shots.is_empty() || range.is_empty() || range.end > plan.timeline.duration_ms() {
    return Err("Select a nonempty interval inside the sequence.".into());
  }
  Ok(())
}

pub(crate) fn dimensions(width: u32) -> Result<(u32, u32), String> {
  if !(32..=4096).contains(&width) || !width.is_multiple_of(32) {
    return Err("Use a width divisible by 32, from 32 through 4096.".into());
  }
  Ok((width, width * 9 / 16))
}

fn times(range: &Range<u64>) -> impl Iterator<Item = u64> {
  clock::Output::new(range).times()
}

impl Shot {
  pub(crate) fn guide(&self, ms: f64) -> Option<Guide> {
    let next = self.guides.partition_point(|(t, _)| (*t as f64) <= ms);
    let &(start, current) = self.guides.get(next.checked_sub(1)?)?;
    let a = current?;
    let Some(&(end, Some(b))) = self.guides.get(next) else {
      return Some(a);
    };
    let fraction = (ms - start as f64) / (end - start) as f64;
    let lerp = |a: f64, b: f64| a + (b - a) * fraction;
    Some(Guide {
      x: lerp(a.x, b.x),
      top_y: lerp(a.top_y, b.top_y),
      bottom_y: lerp(a.bottom_y, b.bottom_y),
    })
  }
}

// Keep the sampled values as plain data so the cache key covers exactly what
// reaches the GPU, including guide selection and both sides of a transition.
#[derive(Serialize)]
struct Picture {
  #[serde(skip)]
  program: bool,
  time_ms: u64,
  first: Image,
  second: Option<Image>,
  transition: TransitionKind,
  progress: f64,
  global: Grade,
  framing: bool,
  guide: Option<Guide>,
}

#[derive(Serialize)]
struct Image {
  row: usize,
  source_ms: f64,
  layer: Layer,
}

impl Image {
  fn input<'a>(&'a self, frame: &'a Frame) -> Input<'a> {
    Input {
      width: frame.width,
      height: frame.height,
      bgra: &frame.bgra,
      layer: &self.layer,
    }
  }
}

impl Plan {
  /// Coalesce late preview samples within one span of inputs. Preserve cuts,
  /// both endpoints of a dissolve, the switch of dominant shot and the first
  /// visible frame of an incoming layer. This is never used for delivery.
  pub(crate) fn same_preview_inputs(&self, before: u64, at: u64) -> bool {
    let shot = |t| {
      let sample = self.timeline.sample(t as f64);
      (
        sample.first.row,
        sample.second.map(|p| p.row),
        View::Program.point(sample).row,
      )
    };
    if shot(before) != shot(at) {
      return false;
    }
    self.recipe.scene.as_deref().is_none_or(|scene| {
      scene.tracks.iter().all(|track| {
        let layer = |t| track.active_at(t).map(|(p, ..)| p.id.as_str());
        layer(before) == layer(at)
      })
    })
  }

  pub(crate) fn preview_key(&self, time: u64, width: u32, view: View) -> Result<String, String> {
    let picture = self.picture(time, view)?;
    let mut key = cache::Key::new("preview-1");
    key.add(&(width, view, &picture))?;
    cache::inputs(&mut key, self, std::slice::from_ref(&picture))?;
    if picture.program
      && let Some(stage) = self.recipe.scene.as_deref()
    {
      self.stack.preview_key(&mut key, stage, time, width)?;
    }
    Ok(key.finish())
  }

  /// Find the first output sample that will use a new decoder. A dissolve
  /// starts using its incoming shot before the single-source viewer switches.
  fn next_input(&self, current: &Picture, view: View, end: u64) -> Option<Point> {
    const LEAD_MS: u64 = 2_500;
    let row = current.first.row;
    if current.second.is_some() || row + 1 >= self.shots.len() {
      return None;
    }
    let boundary = match view {
      View::Program | View::SourceIncoming | View::FramingIncoming => {
        self.timeline.start_ms(row + 1)
      }
      View::Source | View::Framing => self.timeline.end_ms(row),
      View::SourceFollow | View::FramingFollow => self.timeline.join_ms(row + 1),
    };
    if boundary <= current.time_ms || boundary - current.time_ms > LEAD_MS || boundary >= end {
      return None;
    }
    // A cut can fall between grid ticks. Sample the real retime curve at
    // the next displayed instant, even after an off-grid seek or a freeze.
    let at = clock::frame_start(clock::frame_at(boundary - 1) + 1);
    if at >= end {
      return None;
    }
    let sample = self.timeline.sample(at as f64);
    let point = if view != View::Program {
      view.point(sample)
    } else if sample.first.row == row {
      sample.second?
    } else {
      sample.first
    };
    (point.row > row).then_some(point)
  }

  fn shot(&self, row: usize) -> Result<&Shot, String> {
    self
      .shots
      .get(row)
      .ok_or_else(|| "Shot list and timing disagree.".into())
  }

  fn picture(&self, time_ms: u64, view: View) -> Result<Picture, String> {
    self.picture_on(&self.timeline, time_ms, view)
  }

  fn picture_on(&self, timeline: &Timeline, time_ms: u64, view: View) -> Result<Picture, String> {
    let sample = timeline.sample(time_ms as f64);
    let program = view == View::Program;
    let framing = view.is_framing();
    let image = |point: Point| -> Result<Image, String> {
      let shot = self.shot(point.row)?;
      let layer = if program {
        self
          .recipe
          .program_layer(&shot.id, timeline, point, time_ms)
      } else if framing {
        let local = timeline.shot_ms(point.row, time_ms);
        self.recipe.layer(&shot.id, point.source_ms, local as f64)
      } else {
        Layer::default()
      };
      Ok(Image {
        row: point.row,
        source_ms: point.source_ms,
        layer,
      })
    };
    let first = image(if program {
      sample.first
    } else {
      view.point(sample)
    })?;
    let guide = if framing {
      self.shot(first.row)?.guide(first.source_ms)
    } else {
      None
    };
    Ok(Picture {
      program,
      time_ms,
      first,
      second: if program {
        sample.second.map(image).transpose()?
      } else {
        None
      },
      transition: if program {
        sample.kind
      } else {
        TransitionKind::Cut
      },
      progress: if program {
        sample.video_progress()
      } else {
        0.0
      },
      global: if program {
        self.recipe.grade(time_ms as f64)
      } else {
        Grade::default()
      },
      framing,
      guide,
    })
  }
}

pub(crate) struct Renderer<'a> {
  plan: &'a Plan,
  compositor: Compositor,
  sources: decode::Sources,
  stack: Option<stack::Mixer<'a>>,
  preserve_alpha: bool,
  hardware: bool,
  width: u32,
  height: u32,
}

impl<'a> Renderer<'a> {
  /// Reuse the decoders when a comparison samples a second edit at mapped
  /// timestamps. Reorders can jump between shots and holds can repeat a frame.
  pub(crate) fn preview(plan: &'a Plan, width: u32) -> Result<Self, String> {
    validate(plan, &(0..plan.timeline.duration_ms()))?;
    Self::new(plan, width, cfg!(target_os = "macos"))
  }

  /// Keep the transparent clear color for a child composition or an
  /// isolated input. Program and full exports retain their opaque canvas.
  pub(crate) fn with_alpha(mut self) -> Self {
    self.preserve_alpha = true;
    self
  }

  /// Consume this renderer so a one-picture decoder is never reused for
  /// the following playback frames, background renders or exports.
  pub(crate) fn paused(
    mut self,
    time_ms: u64,
    view: View,
    cancel: &AtomicBool,
  ) -> Result<(Frame, Option<Arc<Coverage>>), String> {
    let picture = self.plan.picture(time_ms, view)?;
    check(cancel)?;
    self.prepare_layers(&picture, None)?;
    if !self.skip_primary(&picture) {
      self.sources.prepare_paused(self.plan, &picture, cancel)?;
    }
    let image = self.draw(&picture, cancel)?;
    Ok((image, self.coverage()))
  }

  pub(crate) fn sample(
    &mut self,
    time_ms: u64,
    view: View,
    cancel: &AtomicBool,
  ) -> Result<Frame, String> {
    self.draw(&self.plan.picture(time_ms, view)?, cancel)
  }

  pub(crate) fn playback_frame(
    &mut self,
    time_ms: u64,
    view: View,
    end: u64,
    cancel: &AtomicBool,
    stats: &Arc<Preloads>,
  ) -> Result<Frame, String> {
    let picture = self.plan.picture(time_ms, view)?;
    check(cancel)?;
    self.prepare_layers(&picture, Some((end, stats)))?;
    if !self.skip_primary(&picture)
      && let Some(point) = self.plan.next_input(&picture, view, end)
    {
      self.sources.prepare(self.plan, point, stats);
    }
    self.draw(&picture, cancel)
  }

  fn prepare_layers(
    &mut self,
    p: &Picture,
    playback: Option<(u64, &Arc<Preloads>)>,
  ) -> Result<(), String> {
    if let Some(stage) = self.plan.recipe.scene.as_deref().filter(|_| p.program) {
      self.mixer()?.prepare(stage, p.time_ms, playback);
    }
    Ok(())
  }

  /// Small edits to a single paused picture reuse both decoded inputs
  /// and the same Metal pipeline, including the entire transition.
  pub(crate) fn preview_opacity(
    &mut self,
    time_ms: u64,
    row: usize,
    opacity: f64,
    cancel: &AtomicBool,
  ) -> Result<Frame, String> {
    let mut picture = self.plan.picture(time_ms, View::Program)?;
    let image = std::iter::once(&mut picture.first)
      .chain(picture.second.iter_mut())
      .find(|image| image.row == row)
      .ok_or("Preview input is no longer visible.")?;
    image.layer.opacity = opacity;
    self.draw(&picture, cancel)
  }

  /// The candidate overlap changes both source times and the global grade
  /// clock. Sample its own timeline without replacing the committed plan.
  pub(crate) fn preview_transition(
    &mut self,
    edit: crate::timing::EditPoint,
    time: u64,
    trim: bool,
    cancel: &AtomicBool,
  ) -> Result<Frame, String> {
    let timeline = &self.plan.timeline;
    let timing = if trim {
      timeline.preview_trim(timeline.trim_plan(edit.row, edit.transition)?)?
    } else {
      timeline.preview_edit(edit.row, edit.transition)?
    };
    let image = self.plan.picture_on(&timing, time, View::Program)?;
    self.draw(&image, cancel)
  }

  /// A live pose edit changes only transforms. Reuse all media bindings,
  /// texture feeds and the final grade from the immutable preview plan.
  pub(crate) fn preview_scene(
    &mut self,
    time_ms: u64,
    stage: &crate::scene::Stage,
    cancel: &AtomicBool,
  ) -> Result<Frame, String> {
    let picture = self.plan.picture(time_ms, View::Program)?;
    check(cancel)?;
    if stage == &crate::scene::Stage::default() {
      return self.primary(&picture, cancel, &picture.global);
    }
    self.draw_scene(&picture, stage, cancel)
  }

  fn new(plan: &'a Plan, width: u32, hardware: bool) -> Result<Self, String> {
    let (width, height) = dimensions(width)?;
    Ok(Self {
      plan,
      compositor: Compositor::new(&plan.lut_dir)?,
      sources: decode::Sources::new(width, hardware),
      stack: None,
      preserve_alpha: false,
      hardware,
      width,
      height,
    })
  }

  fn skip_primary(&self, p: &Picture) -> bool {
    p.program
      && self
        .plan
        .recipe
        .scene
        .as_ref()
        .is_some_and(|s| s.primary.hidden)
  }

  fn draw(&mut self, p: &Picture, cancel: &AtomicBool) -> Result<Frame, String> {
    check(cancel)?;
    let Some(stage) = self.plan.recipe.scene.as_deref().filter(|_| p.program) else {
      return self.primary(p, cancel, &p.global);
    };
    self.draw_scene(p, stage, cancel)
  }

  fn mixer(&mut self) -> Result<&mut stack::Mixer<'a>, String> {
    if self.stack.is_none() {
      self.stack = Some(stack::Mixer::new(
        &self.plan.stack,
        self.width,
        self.height,
        self.hardware,
      )?);
    }
    Ok(self.stack.as_mut().unwrap())
  }

  fn draw_scene(
    &mut self,
    p: &Picture,
    stage: &crate::scene::Stage,
    cancel: &AtomicBool,
  ) -> Result<Frame, String> {
    self.compose(p, stage, cancel).map(|(frame, _)| frame)
  }

  // Inspection can borrow this exact composition's V1 surface along with the
  // active feeds. Do not re-open a decoder or seek independently for a view.
  fn compose(
    &mut self,
    p: &Picture,
    stage: &crate::scene::Stage,
    cancel: &AtomicBool,
  ) -> Result<(Frame, Option<Frame>), String> {
    let primary = if stage.primary.hidden {
      None
    } else {
      Some(self.primary(p, cancel, &Grade::default())?)
    };
    let preserve_alpha = self.preserve_alpha;
    let mut frame =
      self
        .mixer()?
        .draw(stage, p.time_ms, primary.as_ref(), preserve_alpha, cancel)?;
    if p.global != Grade::default() {
      // Apply the sequence look once, after all visible tracks.
      let mut bgra = self.compositor.render(Scene {
        width: self.width,
        height: self.height,
        time_ms: p.time_ms,
        first: Input {
          width: self.width,
          height: self.height,
          bgra: &frame.bgra,
          layer: &Layer::default(),
        },
        second: None,
        transition: TransitionKind::Cut,
        progress: 0.,
        global: &p.global,
        framing: false,
        guide: None,
      })?;
      if self.preserve_alpha {
        for (out, src) in bgra
          .as_chunks_mut::<4>()
          .0
          .iter_mut()
          .zip(frame.bgra.as_chunks::<4>().0)
        {
          out[3] = src[3];
          for c in &mut out[..3] {
            *c = (*c).min(src[3])
          }
        }
      }
      frame.bgra = bgra;
    }
    Ok((frame, primary))
  }

  fn primary(&mut self, p: &Picture, cancel: &AtomicBool, global: &Grade) -> Result<Frame, String> {
    let (a, b) = self.sources.read(self.plan, p, cancel)?;
    let bgra = self.compositor.render(Scene {
      width: self.width,
      height: self.height,
      time_ms: p.time_ms,
      first: p.first.input(a),
      second: p
        .second
        .as_ref()
        .zip(b)
        .map(|(image, frame)| image.input(frame)),
      transition: p.transition,
      progress: p.progress,
      global,
      framing: p.framing,
      guide: p.guide,
    })?;
    Ok(Frame {
      width: self.width,
      height: self.height,
      bgra,
    })
  }
}

pub fn frame(plan: &Plan, time_ms: u64, width: u32, view: View) -> Result<Frame, String> {
  validate(plan, &(time_ms..time_ms.saturating_add(1)))?;
  Renderer::preview(plan, width)?.sample(time_ms, view, &AtomicBool::new(false))
}

pub fn png(
  plan: &Plan,
  time_ms: u64,
  width: u32,
  view: View,
  output: &Path,
  cancel: &AtomicBool,
) -> Result<(), String> {
  check(cancel)?;
  let pending = process::Pending::new(output)?;
  let mut frame = frame(plan, time_ms, width, view)?;
  check(cancel)?;
  for pixel in frame.bgra.as_chunks_mut::<4>().0 {
    pixel.swap(0, 2);
  }
  image::save_buffer_with_format(
    &pending.path,
    &frame.bgra,
    frame.width,
    frame.height,
    image::ColorType::Rgba8,
    image::ImageFormat::Png,
  )
  .map_err(|_| "Cannot encode the render as a PNG.")?;
  pending.publish(output, cancel)
}

/// Push frames with absolute timeline timestamps. The caller owns playback
/// pacing. Backpressure stops the decoders without queueing an entire shot.
pub(crate) fn stream(
  plan: &Plan,
  clock: clock::Preview,
  width: u32,
  view: View,
  cancel: &AtomicBool,
  stats: &Arc<Preloads>,
  mut consume: impl FnMut(u64, Frame) -> Result<(), String>,
) -> Result<(), String> {
  validate(plan, &clock.range)?;
  check(cancel)?;
  let mut worker = Renderer::preview(plan, width)?;
  for time_ms in clock.times() {
    let frame =
      worker.playback_frame(clock.sample(time_ms), view, clock.range.end, cancel, stats)?;
    consume(time_ms, frame)?;
  }
  Ok(())
}

#[cfg(test)]
mod tests;
