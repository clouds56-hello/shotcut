//! Observe pictures actually submitted to the GPUI monitor. A worker may
//! finish several frames while the window paints one, and an audio tick may
//! cause the same image to be repainted. Include both times in every record.
use super::{Model, Preview};
use crate::transport::Transport;
use anyhow::{Context as _, Result, ensure};
use review_core::{Size, Time};
use review_media::{Memory, SourceCost};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
  cell::RefCell,
  collections::VecDeque,
  rc::Rc,
  time::{Duration, Instant},
};

const MAX_PAINTS: usize = 16_384;
const DEFAULT_PAINTS: usize = 8_192;

#[derive(Clone, Copy)]
pub(super) struct Work {
  pub queued: Instant,
  pub started: Instant,
  pub finished: Instant,
  pub inputs: SourceCost,
}

#[derive(Serialize)]
struct Timings {
  wait_us: u64,
  render_us: u64,
  submitted_us: u64,
  inputs: SourceCost,
}

#[derive(Serialize, Default, Clone, Copy)]
struct Refresh {
  /// Interval from the previous tick, including UI and dispatch time.
  interval_us: u64,
  /// Time past the requested wakeup when Review begins updating.
  late_us: u64,
  tick_us: u64,
  /// From the end of this tick up to submission of this monitor.
  paint_us: u64,
}

#[derive(Serialize)]
struct Frame {
  size: Size,
  refresh: Refresh,
  #[serde(skip_serializing_if = "Option::is_none")]
  memory: Option<Memory>,
  at_us: u64,
  reference: bool,
  playing: bool,
  audio: bool,
  audio_queued: u64,
  clock: u64,
  epoch: u64,
  accepted: u64,
  prefetched: bool,
  buffered: usize,
  scheduled: usize,
  visible: Time,
  target: Time,
  step: Time,
  slot: u64,
  target_slot: u64,
  #[serde(skip_serializing_if = "Option::is_none")]
  timing: Option<Timings>,
}

struct Capture {
  start: Instant,
  last_tick: Option<(Instant, Instant)>,
  refresh: Refresh,
  last_memory: Option<Instant>,
  capacity: usize,
  frames: VecDeque<Frame>,
  discarded: u64,
}
type Recorder = Rc<RefCell<Option<Capture>>>;

#[derive(Default)]
pub(super) struct Trace(Recorder);

pub(crate) struct Paint {
  recorder: Recorder,
  frame: Frame,
  work: Option<Work>,
}

impl Paint {
  /// This is the submission to the window, before any platform compositor
  /// or physical display latency. Thumbnails never own a paint ticket.
  pub fn submit(mut self) {
    let now = Instant::now();
    let mut entry = self.recorder.borrow_mut();
    let Some(log) = entry.as_mut() else { return };
    self.frame.at_us = micros(now.duration_since(log.start));
    self.frame.refresh = log.refresh;
    if let Some((_, end)) = log.last_tick {
      self.frame.refresh.paint_us = micros(now.duration_since(end));
    }
    if log
      .last_memory
      .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(250))
    {
      log.last_memory = Some(now);
      self.frame.memory = review_media::process_memory();
    }
    self.frame.timing = self.work.map(|w| Timings {
      wait_us: w.started.duration_since(w.queued).as_micros() as u64,
      render_us: w.finished.duration_since(w.started).as_micros() as u64,
      submitted_us: now.duration_since(w.finished).as_micros() as u64,
      inputs: w.inputs,
    });
    if log.frames.len() == log.capacity {
      log.frames.pop_front();
      log.discarded += 1;
    }
    log.frames.push_back(self.frame);
  }
}

fn micros(span: Duration) -> u64 {
  span.as_micros() as u64
}

impl Preview {
  pub fn trace_tick(&mut self, deadline: Instant, started: Instant) {
    let mut recorder = self.trace.0.borrow_mut();
    let Some(log) = recorder.as_mut() else { return };
    let end = Instant::now();
    let (previous, _) = log
      .last_tick
      .replace((started, end))
      .unwrap_or((started, started));
    log.refresh = Refresh {
      interval_us: micros(started.duration_since(previous)),
      late_us: micros(started.saturating_duration_since(deadline)),
      tick_us: micros(end.duration_since(started)),
      paint_us: 0,
    };
  }
  pub fn start_trace(&mut self, capacity: Option<usize>) -> Result<Value> {
    ensure!(!self.tracing(), "finish the active trace first");
    let capacity = capacity.unwrap_or(DEFAULT_PAINTS);
    ensure!(
      (1..=MAX_PAINTS).contains(&capacity),
      "trace capacity must be between 1 and {MAX_PAINTS}"
    );
    self.trace = Trace(Rc::new(RefCell::new(Some(Capture {
      start: Instant::now(),
      last_tick: None,
      refresh: Refresh::default(),
      last_memory: None,
      capacity,
      frames: VecDeque::new(),
      discarded: 0,
    }))));
    Ok(json!({"capacity":capacity}))
  }

  pub fn finish_trace(&mut self) -> Result<Value> {
    let log = self
      .trace
      .0
      .borrow_mut()
      .take()
      .context("no active trace")?;
    Ok(
      json!({"duration_us":log.start.elapsed().as_micros() as u64,"capacity":log.capacity,
      "discarded":log.discarded,"paints":log.frames}),
    )
  }

  pub(super) fn tracing(&self) -> bool {
    self.trace.0.borrow().is_some()
  }

  pub fn trace_status(&self) -> Option<Value> {
    let slot = self.trace.0.borrow();
    let log = slot.as_ref()?;
    Some(json!({"capacity":log.capacity,"paints":log.frames.len(),"discarded":log.discarded}))
  }

  pub fn monitor_paint(&self, m: &Model, t: &Transport, reference: bool) -> Option<Box<Paint>> {
    if !self.tracing() {
      return None;
    }
    let image = self.latest.as_ref()?;
    let step = m.step();
    let target = m.current();
    let visible = image.at;
    let frame = Frame {
      size: self.image(reference)?.as_ref().ok()?.size,
      refresh: Refresh::default(),
      memory: None,
      at_us: 0,
      reference,
      playing: t.playing(),
      audio: t.uses_audio(),
      audio_queued: t.queued,
      clock: t.generation(),
      epoch: image.epoch,
      accepted: self.presented,
      prefetched: image.prefetched,
      buffered: self.buffered(),
      scheduled: self.scheduled.len(),
      visible,
      target,
      step,
      slot: visible.index_of(step).ok()?,
      target_slot: target.index_of(step).ok()?,
      timing: None,
    };
    Some(Box::new(Paint {
      recorder: self.trace.0.clone(),
      frame,
      work: image.cost.as_deref().copied(),
    }))
  }
}
