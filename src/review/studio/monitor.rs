//! A small bounded queue separates decoding from presentation. Dropping a
//! monitor interrupts its decoders, including a producer waiting for the UI.
use super::*;
use difference::Difference;
mod observer;
mod pairs;
mod preload;
mod repeat;
use crate::media::MusicPlayer;
use preload::Preload;
use repeat::Repeat;
use resolution::FrameBudget;
use std::{
  ops::Range,
  sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
  },
  time::Instant,
};

enum Event {
  Audio(PathBuf, u64),
  Picture(Picture),
  Complete,
  Failed(String),
}

// The queue drops or presents the entire pair. Two independent queues
// could show frames from different instants when a decoder falls behind.
#[derive(Clone)]
struct Picture {
  at: u64,
  drawing: Option<Arc<render::observer::Drawing>>,
  active: Arc<gpui::RenderImage>,
  coverage: Option<Arc<render::Coverage>>,
  difference: Option<Difference>,
  other: Option<Arc<gpui::RenderImage>>,
}

fn reference_renderer(
  reference: &drafts::Reference,
  width: u32,
) -> Result<render::Renderer<'_>, String> {
  let renderer = render::Renderer::preview(&reference.plan, width)?;
  Ok(if reference.isolated_layer() {
    renderer.with_alpha()
  } else {
    renderer
  })
}

fn reference_image(
  reference: &drafts::Reference,
  frame: render::Frame,
) -> Result<Arc<gpui::RenderImage>, String> {
  let frame = if reference.isolated_layer() {
    frame.into_straight_alpha()?
  } else {
    frame
  };
  display_image(frame)
}

pub(super) struct Playback {
  pub sequence: bool,
  pub paired_mark: Option<u64>,
  pub predicted_ms: Option<u64>,
  pub time: u64,
  pub rate: f32,
  pub bounds: Range<u64>,
  pub looping: bool,
  pub resolution: PlaybackResolution,
}

// A sharper still may replace a proxy when the reviewer pauses. Preserve
// measurements of the pass that produced the proxy until the next seek.
#[derive(Default)]
pub(super) struct Report {
  pub cadence: Option<cadence::Cadence>,
  pub width: u32,
  streams: Arc<render::Preloads>,
}

pub(in crate::review) fn display_image(
  frame: render::Frame,
) -> Result<Arc<gpui::RenderImage>, String> {
  let pixels = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra)
    .ok_or("Invalid preview pixels.")?;
  Ok(Arc::new(gpui::RenderImage::new([image::Frame::new(
    pixels,
  )])))
}

pub(super) struct Monitor {
  observer: Option<observer::Control>,
  pub drawing: Option<Arc<render::observer::Drawing>>,
  pub time: u64,
  pub rate: f32,
  pub coverage: Option<Arc<render::Coverage>>,
  pub difference: Option<Difference>,
  pub image: Option<Arc<gpui::RenderImage>>,
  pub other_image: Option<Arc<gpui::RenderImage>>,
  // Only the frame on screen can have a matte. Keep it out of preloads,
  // repeat buffers and the paused pair cache.
  matte: std::cell::OnceCell<Arc<gpui::RenderImage>>,
  pub frames: Option<[Option<drafts::VersionFrame>; 2]>,
  pub layer_filter: crate::review::scene::LayerFilter,
  pub pending: bool,
  pub first_picture_ms: Option<u64>,
  pub indicators: preload::Indicators,
  pub show_wait: bool,
  pub end: bool,
  drained: bool,
  repeat: Repeat,
  preload: Arc<Preload>,
  pairs: Option<pairs::Cache>,
  pub report: Report,
  pub failed: Option<String>,
  pub settings: Option<music::MusicSettings>,
  bounds: Range<u64>,
  rx: Receiver<Event>,
  next: Option<Picture>,
  stop: Arc<AtomicBool>,
  clock: Option<(Instant, u64)>,
  audio: Option<(MusicPlayer, u64)>,
  queued_audio: Option<(MusicPlayer, u64)>,
}

impl Drop for Monitor {
  fn drop(&mut self) {
    self.preload.cancel();
    self.stop.store(true, Ordering::Release)
  }
}

impl Monitor {
  pub fn preload_state(&self) -> serde_json::Value {
    self
      .preload
      .state(&self.report.streams, self.first_picture_ms)
  }

  // A held picture needs a cue on a slow seek. Do not flash the badge
  // over a cached frame for a single refresh. Predictions can finish
  // after playback polling stops, even on a fully drained monitor.
  pub fn refresh_indicators(&mut self) -> bool {
    // Moving a paused observer reuses this monitor. Its age says nothing
    // about the cost of projecting the same inputs from a new angle.
    let show_wait = self.pending
      && self.first_picture_ms.is_none()
      && self.image.is_some()
      && self.failed.is_none()
      && self.preload.elapsed_ms() >= cadence::LATE_MS;
    let indicators = self.preload.indicators();
    if self.show_wait == show_wait && self.indicators == indicators {
      return false;
    }
    self.show_wait = show_wait;
    self.indicators = indicators;
    true
  }

  pub fn start(
    previous: Option<&Self>,
    plans: (render::Plan, Option<drafts::Reference>),
    view: View,
    playback: Playback,
    cache: PathBuf,
    settings: Option<music::MusicSettings>,
    lens: Option<render::observer::Lens>,
  ) -> Self {
    let paired = plans.1.is_some();
    // Let a normal Program stream enter and leave an observer without
    // restarting audio or discarding the current decoder and prefetched cut.
    let inspecting = lens.is_some();
    let switchable = playback.sequence && playback.rate != 0. && !playback.looping;
    let (observer, mut external) = lens
      .or_else(|| switchable.then(Default::default))
      .filter(|_| !paired && view == View::Program)
      .map(|lens| observer::connect(lens, playback.rate == 0.))
      .unzip();
    let width = playback
      .resolution
      .width(playback.rate, paired || inspecting);
    let budget = FrameBudget::new(width, paired || external.is_some());
    let repeat = match Repeat::new(&playback, budget) {
      // The observer worker handles its own short replays so a drag can
      // switch projections in the middle of a pass.
      Repeat::Buffered { .. } if inspecting => Repeat::Stream,
      // A short buffered loop could replay a removed render indefinitely.
      Repeat::Buffered { .. } if plans.1.as_ref().is_some_and(|r| r.output_clock().is_some()) => {
        Repeat::Stream
      }
      other => other,
    };
    let streaming = matches!(repeat, Repeat::Stream);
    if streaming
      && let Some(spare) = Repeat::spare(&playback.bounds, budget)
      && let Some(camera) = external.as_mut()
    {
      camera.buffer_loop(playback.bounds.start, spare);
    }
    let Playback {
      time, rate, bounds, ..
    } = playback;
    // Give a long loop up to a second to seek and warm its next pass.
    let (tx, rx) = mpsc::sync_channel(if external.is_some() {
      budget.queue_len(streaming).min(2)
    } else {
      budget.queue_len(streaming)
    });
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = stop.clone();
    let reverse = rate < 0.;
    let span = bounds.clone();
    let t = time.clamp(span.start, span.end - 1);
    let report = Report {
      width,
      cadence: (rate == 1.).then(cadence::Cadence::default),
      ..Report::default()
    };
    let streams = report.streams.clone();
    let preload = Arc::new(Preload::new(
      playback.resolution.still_width(),
      playback.sequence,
      playback.paired_mark,
    ));
    let ahead = preload.clone();
    let pairs = (paired && rate == 0.)
      .then(|| pairs::Cache::for_stills(previous.and_then(|m| m.pairs.as_ref()), width, budget));
    let paused = pairs.clone();
    let single = !inspecting && plans.1.is_none() && span == (0..plans.0.timeline.duration_ms());
    let idle = rate == 0. && single;
    let previous = previous.filter(|_| idle);
    let prepared = previous.and_then(|m| m.preload.claim(t, view, width));
    let origin = previous.and_then(|m| m.preload.parked(view));
    std::thread::spawn(move || {
      let (plan, reference) = plans;
      let send = |event| {
        if matches!(&event, Event::Picture(_)) {
          ahead.picture_ready();
        }
        tx.send(event).map_err(|_| "Viewer closed.".to_owned())
      };
      let run = || -> Result<(), String> {
        let stats = &streams;
        if let Some(p) = origin {
          ahead.carry(&plan, time, view, p);
        }
        let priority = if idle {
          ahead.priority(&plan, time, view, playback.predicted_ms)
        } else {
          None
        };
        if rate == 0.
          && let Some(camera) = external.as_ref()
        {
          return camera.still(&plan, width, t, &cancel, send);
        }
        if rate == 0. {
          // Coalesce scrubs before opening a decoder.
          if priority.is_none() && prepared.is_none() {
            std::thread::sleep(Duration::from_millis(24));
          }
          if cancel.load(Ordering::Acquire) {
            return Ok(());
          }
          if let (Some(cache), Some(reference)) = (paused, &reference) {
            let pair = cache.picture(&plan, reference, t, view, &cancel, &ahead)?;
            return send(Event::Picture(pair));
          }
        }
        let grid = reference
          .as_ref()
          .and_then(|r| r.output_clock())
          .map(render::clock::Output::grid)
          .unwrap_or_default();
        let clock = |range| grid.preview(range);
        let mut other = reference
          .as_ref()
          .map(|r| reference_renderer(r, width).map(|renderer| (r, renderer)))
          .transpose()?;
        let mut picture = |at, active| -> Result<Picture, String> {
          let other = match &mut other {
            Some((r, renderer)) => r
              .picture(at, view)
              .map(|(time, input)| {
                if rate > 0. && r.follows_time() {
                  let end = span.end.min(r.plan.timeline.duration_ms());
                  renderer.playback_frame(time, input, end, &cancel, stats)
                } else {
                  renderer.sample(time, input, &cancel)
                }
                .and_then(|frame| reference_image(r, frame))
              })
              .transpose()?
              .filter(|_| r.still_available()),
            None => None,
          };
          Ok(Picture {
            at,
            drawing: None,
            difference: None,
            active: display_image(active)?,
            coverage: None,
            other,
          })
        };
        if rate == 0. {
          // Allow two inputs at a time. A transition uses both for the
          // current picture, so defer the prediction until after delivery.
          let overlap =
            |at: u64| view == View::Program && plan.timeline.sample(at as f64).second.is_some();
          let parallel = priority.is_some_and(|(at, _)| !overlap(t) && !overlap(at));
          std::thread::scope(|scope| {
            if let Some((at, slot)) = priority.filter(|_| parallel) {
              // A claimed prediction already has a head start. We can
              // begin the next step while waiting for this one to finish.
              let cold = prepared.is_none();
              let plan = &plan;
              let ahead = &ahead;
              let _ = std::thread::Builder::new().spawn_scoped(scope, move || {
                if cold {
                  ahead.head_start();
                }
                ahead.prepare_one(plan, at, view, slot);
              });
            }
            // Send before the scope joins the speculative worker.
            if let Some(frame) = prepared.and_then(|p| ahead.reuse(&plan, p)) {
              return send(Event::Picture(frame));
            }
            // Fingerprint before decoding. A relink while the decoder is
            // open must never label its old frame with the new file's key.
            let key = if idle && ahead.is_anchor(&plan, time, view) {
              plan.preview_key(t, width, view).ok()
            } else {
              None
            };
            let mut renderer = render::Renderer::preview(&plan, width)?;
            let (active, coverage) = if idle {
              renderer.paused(t, view, &cancel)?
            } else {
              let active = renderer.sample(t, view, &cancel)?;
              (active, if single { renderer.coverage() } else { None })
            };
            let mut frame = picture(t, active)?;
            frame.coverage = coverage;
            if let Some(key) = key {
              ahead.remember(&frame, view, key);
            }
            send(Event::Picture(frame))
          })?;
          if let Some((at, slot)) = priority.filter(|_| !parallel) {
            ahead.prepare_one(&plan, at, view, slot);
          }
          if idle {
            ahead.prepare(&plan, time, view);
          }
          return Ok(());
        }
        // Keep one renderer for this immutable plan. Rewinding a short
        // shot or a reverse block should not rebuild its Metal pipelines,
        // validate every asset or reopen static artwork.
        let mut projection = match external.take() {
          Some(worker) => Some((worker, render::observer::Viewer::new(&plan, width)?)),
          None => None,
        };
        let mut stream =
          |range: Range<u64>, sink: &mut dyn FnMut(Picture) -> Result<(), String>| {
            if let Some((camera, viewer)) = projection.as_mut() {
              camera.stream(&plan, viewer, range, &cancel, stats, sink)
            } else {
              render::stream(&plan, clock(range), width, view, &cancel, stats, |at, f| {
                sink(picture(at, f)?)
              })
            }
          };
        if rate == 1. {
          // Preparing a long source tape in full can delay the first picture
          // by minutes. Stay one audio block ahead of the bounded video queue.
          const BLOCK: u64 = 8_000;
          let mut pass = |start_at: u64| {
            std::thread::scope(|scope| {
              let (writer, reader) = mpsc::sync_channel(1);
              let plan = &plan;
              let cancel = &cancel;
              let cache = &cache;
              let span = &span;
              scope.spawn(move || {
                let mut start = span.start + (start_at - span.start) / BLOCK * BLOCK;
                while start < span.end && !cancel.load(Ordering::Acquire) {
                  let end = start.saturating_add(BLOCK).min(span.end);
                  let result = render::cached_audio(plan, start..end, cache, cancel);
                  let failed = result.is_err();
                  if writer.send(result.map(|path| (path, start, end))).is_err() || failed {
                    break;
                  }
                  start = end;
                }
              });
              let mut until = 0;
              stream(start_at..span.end, &mut |image| {
                let at = image.at;
                if at >= until {
                  let (path, start, end) = reader.recv().map_err(|_| "Audio worker stopped.")??;
                  send(Event::Audio(path, start))?;
                  until = end;
                }
                send(Event::Picture(image))
              })
            })
          };
          pass(t)?;
          while streaming && !cancel.load(Ordering::Acquire) {
            send(Event::Complete)?;
            pass(span.start)?;
          }
          return Ok(());
        }
        if reverse {
          let mut end = t + 1;
          while end > span.start && !cancel.load(Ordering::Acquire) {
            let start = clock(span.start..end).reverse_block_start(budget.reverse_frames());
            let mut block = Vec::new();
            stream(start..end, &mut |image| {
              block.push(image);
              Ok(())
            })?;
            for pair in block.into_iter().rev() {
              send(Event::Picture(pair))?
            }
            end = start;
          }
          Ok(())
        } else {
          stream(t..span.end, &mut |image| send(Event::Picture(image)))
        }
      };
      let result = run();
      let _ = send(match result {
        Ok(()) => Event::Complete,
        Err(e) => Event::Failed(e),
      });
      // A manual pause releases the stream queue and its decoders. Reuse
      // this worker and its immutable plan to prepare nearby stills.
      if rate != 0.
        && single
        && let Some(&at) = ahead.paused_at.get()
      {
        ahead.prepare(&plan, at, view);
      }
    });
    Self {
      observer,
      drawing: None,
      time,
      rate,
      image: None,
      coverage: None,
      difference: None,
      other_image: None,
      matte: Default::default(),
      frames: None,
      layer_filter: Default::default(),
      pending: true,
      first_picture_ms: None,
      indicators: Default::default(),
      show_wait: false,
      end: false,
      drained: false,
      repeat,
      preload,
      pairs,
      report,
      failed: None,
      settings,
      bounds,
      rx,
      next: None,
      stop,
      clock: None,
      audio: None,
      queued_audio: None,
    }
  }
  pub fn retain_matching_images(&mut self, old: &mut Self, cx: &mut App) {
    match (self.frames, old.frames) {
      (None, None) if self.layer_filter == old.layer_filter => {
        self.image = old.image.take();
        // Hold the whole displayed pair through a scrub or pause. The new
        // observer replaces both images and the guides atomically.
        if self.observing() && old.observing() && old.drawing.is_some() {
          self.drawing = old.drawing.take();
          self.other_image = old.other_image.take();
        }
      }
      (Some(new), Some(previous)) if old.failed.is_none() => {
        let mut images = [old.image.take(), old.other_image.take()];
        for (slot, key) in [&mut self.image, &mut self.other_image]
          .into_iter()
          .zip(new)
        {
          if key.is_some()
            && let Some(index) = previous.iter().position(|&id| id == key)
          {
            *slot = images[index].take();
          }
        }
        [old.image, old.other_image] = images;
      }
      _ => {}
    }
    old.drop_images(cx);
  }

  pub fn layer_input(&self, alpha: bool) -> Option<&Arc<gpui::RenderImage>> {
    let image = self.other_image.as_ref()?;
    if !alpha {
      return Some(image);
    }
    if self.matte.get().is_none() {
      let size = image.size(0);
      let mask = render::Frame::alpha_mask(
        size.width.0 as u32,
        size.height.0 as u32,
        image.as_bytes(0)?,
      )?;
      self.matte.set(display_image(mask).ok()?).ok()?;
    }
    self.matte.get()
  }

  pub fn drop_images(&mut self, cx: &mut App) {
    self.drawing = None;
    for image in [
      self.image.take(),
      self.other_image.take(),
      self.matte.take(),
    ]
    .into_iter()
    .flatten()
    {
      cx.drop_image(image, None);
    }
  }

  pub fn mute(&self, muted: bool) {
    if let Some((a, _)) = &self.audio {
      a.set_volume(if muted { 0. } else { 1. })
    }
  }
  pub fn pause(&mut self) {
    if self.failed.is_none() && self.wait_for_observer() {
      return;
    }
    if self.rate != 0. && self.failed.is_none() && !self.pending {
      let _ = self.preload.paused_at.set(self.time);
    }
    self.rate = 0.;
    self.repeat = Repeat::Once;
    self.audio = None;
    self.queued_audio = None;
    if !self.pending {
      self.stop.store(true, Ordering::Release);
      self.next = None;
      // Release a sender blocked on a full channel without discarding the image.
      self.rx = mpsc::channel().1;
      self.end = true;
    }
  }

  pub fn poll(&mut self, offscreen: bool, muted: bool, cx: &mut App) -> Result<bool, String> {
    if self.end {
      return Ok(false);
    }
    let now = Instant::now();
    let target = self.clock.map_or(self.time, |(start, t)| {
      let dt = now.duration_since(start).as_secs_f64() * 1000. * self.rate as f64;
      (t as f64 + dt).max(0.) as u64
    });
    // Only the ordinary forward Program and its outside views follow a
    // shared realtime deadline. A loop may already be preparing another pass.
    let pacing = self.rate == 1. && matches!(self.repeat, Repeat::Once) && self.observing();
    if pacing
      && self.clock.is_some()
      && let Some(control) = &self.observer
    {
      control.due(target);
    }
    if self.drained {
      if (self.rate > 0. && target >= self.bounds.end)
        || (self.rate < 0. && target <= self.bounds.start)
      {
        if !self.repeat.rewind() {
          self.end = true;
          self.audio = None;
          return Ok(true);
        }
        self.drained = false;
        self.clock = None;
      } else {
        return Ok(false);
      }
    }
    let mut latest = None;
    let mut skipped = 0;
    loop {
      if let Some(Picture { at, .. }) = &self.next {
        if self.clock.is_some()
          && (if self.rate < 0. {
            *at < target
          } else {
            *at > target
          })
        {
          break;
        }
        skipped += u64::from(latest.is_some());
        latest = self.next.take();
        if self.clock.is_none() {
          break;
        }
      }
      match self.repeat.receive(&self.rx) {
        Err(TryRecvError::Empty) => break,
        Err(TryRecvError::Disconnected) => return Err("The preview worker stopped.".into()),
        Ok(Event::Failed(e)) => return Err(e),
        Ok(Event::Complete) => {
          self.drained = true;
          break;
        }
        Ok(Event::Audio(path, offset)) => {
          let (_, output) = MusicPlayer::open(&path, offscreen)?;
          self.queued_audio = output.map(|audio| (audio, offset));
        }
        Ok(Event::Picture(pair)) => self.next = Some(pair),
      }
    }
    if let Some(Picture {
      at,
      drawing,
      active,
      other,
      coverage,
      difference,
    }) = latest
    {
      // Orbiting a paused frame changes only the external texture. Keep
      // the same inset in GPUI's cache across pointer events.
      if self.image.as_ref().is_some_and(|p| Arc::ptr_eq(p, &active)) {
        self.image = None;
      }
      self.drop_images(cx);
      self.coverage = coverage;
      self.difference = difference;
      self.image = Some(active);
      self.other_image = other;
      self.drawing = drawing;
      // A sharper paused frame has its own decode latency. The previous
      // playback report is read-only while this monitor is stopped.
      if self.rate == 1.
        && let Some(meter) = &mut self.report.cadence
      {
        if pacing && !self.pending {
          use render::clock::frame_at;
          let missed = frame_at(at).saturating_sub(frame_at(self.time) + 1);
          skipped = skipped.max(missed);
        }
        meter.present(now, at, skipped);
      }
      if self.rate != 0. {
        self.time = at;
        // A slow decoder must not let the soundtrack run away from the image.
        let changed = self
          .queued_audio
          .as_ref()
          .is_some_and(|(_, offset)| at >= *offset);
        if changed {
          self.audio = self.queued_audio.take();
          self.mute(muted);
        }
        if changed || self.clock.is_none() || target.abs_diff(at) > cadence::LATE_MS {
          self.clock = Some((now, at));
          if pacing && let Some(control) = &self.observer {
            control.due(at);
          }
          if let Some((a, offset)) = &self.audio {
            a.seek(at.saturating_sub(*offset));
            if !a.play() {
              return Err("Cannot play the rendered soundtrack.".into());
            }
          }
        }
      }
      if self.pending {
        self
          .first_picture_ms
          .get_or_insert_with(|| self.preload.elapsed_ms());
        self.show_wait = false;
        self.pending = false;
      }
      if self.rate == 0. {
        self.pause()
      }
      return Ok(true);
    }
    Ok(self.rate == 1. && self.report.cadence.as_mut().is_some_and(|m| m.refresh(now)))
  }
  pub fn boundary(&self) -> u64 {
    if self.rate < 0. {
      self.bounds.start
    } else {
      self.bounds.end
    }
  }
}
