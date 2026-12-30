//! Observe pictures actually submitted to the GPUI monitor. A worker may
//! finish several frames while the window paints one, and an audio tick may
//! cause the same image to be repainted. Include both times in every record.
use super::{Displayed, Model, Preview, ViewAngle, Wake};
use crate::transport::Transport;
use anyhow::{Context as _, Result, ensure};
use review_core::{Size, Time};
use review_media::{Measurement, Memory};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  rc::Rc,
  time::{Duration, Instant},
};

const MAX_PAINTS: usize = 16_384;
const DEFAULT_PAINTS: usize = 8_192;

/// The last completed task can occupy the worker while a request waits
/// in the queue. Only count the part after enqueue. Additional earlier
/// work and scheduling delays remain part of the total queue interval.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Task {
  Picture,
  Thumbnail,
  Strip,
  File,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub(super) struct Overlap {
  kind: Task,
  us: u64,
}

#[derive(Default)]
pub(super) struct LastTask(Option<(Task, Instant, Instant)>);

impl LastTask {
  pub(super) fn finish(&mut self, kind: Task, started: Instant) {
    self.0 = Some((kind, started, Instant::now()));
  }

  pub(super) fn since(&self, queued: Instant) -> Option<Overlap> {
    let (kind, start, end) = self.0?;
    let us = micros(end.saturating_duration_since(queued.max(start)));
    (us > 0).then_some(Overlap { kind, us })
  }
}

#[test]
fn count_only_work_during_the_wait() {
  use Task::*;
  let tick = Instant::now();
  let ms = |n| tick + Duration::from_millis(n);
  let last = LastTask(Some((Thumbnail, ms(4), ms(11))));
  assert_eq!(LastTask::default().since(ms(0)), None);
  assert_eq!(
    last.since(ms(0)),
    Some(Overlap {
      kind: Thumbnail,
      us: 7000
    })
  );
  assert_eq!(
    last.since(ms(9)),
    Some(Overlap {
      kind: Thumbnail,
      us: 2000
    })
  );
  assert_eq!(last.since(ms(11)), None);
  assert_eq!(last.since(ms(15)), None);
}

#[derive(Clone, Copy)]
pub(super) struct Work {
  pub behind: Option<Overlap>,
  pub cancelled: bool,
  pub request: u64,
  pub advancing: bool,
  pub queued: Instant,
  pub started: Instant,
  pub finished: Instant,
  pub measurement: Measurement,
}

#[derive(Serialize)]
struct Timings {
  request: u64,
  wait_us: u64,
  render_us: u64,
  submitted_us: u64,
  #[serde(flatten)]
  measurement: Measurement,
}

/// Include work that finished after a cut or seek and never reached a
/// monitor. One request may produce two images and any number of paints.
#[derive(Serialize)]
struct Completed {
  #[serde(skip_serializing_if = "Option::is_none")]
  behind: Option<Overlap>,
  request: u64,
  epoch: u64,
  at: Time,
  #[serde(skip_serializing_if = "Option::is_none")]
  observer: Option<ViewAngle>,
  advancing: bool,
  obsolete: bool,
  cancelled: bool,
  failed: bool,
  queued_us: u64,
  started_us: u64,
  finished_us: u64,
  received_us: u64,
  #[serde(flatten)]
  measurement: Measurement,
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
  /// Time in the platform image call, included in paint_us after a tick.
  surface_us: u64,
}

/// Keep the worst interval since the preceding submission of *this* pane.
/// The tick that finally shows a picture is often perfectly healthy.
#[derive(Default, Debug, Clone, Copy, Serialize)]
struct Dispatch {
  ticks: u64,
  turn_wakes: u64,
  scrub_wakes: u64,
  seek_wakes: u64,
  interval_us: u64,
  late_us: u64,
  tick_us: u64,
  pulses: u64,
  pulse_gap_us: u64,
  delivery_us: u64,
  pulse_age_us: u64,
  projected_samples: u64,
}

impl Dispatch {
  fn observe(&mut self, refresh: Refresh, t: crate::transport::Timing, wake: Option<Wake>) {
    self.turn_wakes += u64::from(wake == Some(Wake::Turn));
    self.scrub_wakes += u64::from(wake == Some(Wake::Scrub));
    self.seek_wakes += u64::from(wake == Some(Wake::Seek));
    self.ticks += 1;
    self.interval_us = self.interval_us.max(refresh.interval_us);
    self.late_us = self.late_us.max(refresh.late_us);
    self.tick_us = self.tick_us.max(refresh.tick_us);
    self.pulses += u64::from(t.updates);
    self.pulse_gap_us = self.pulse_gap_us.max(micros(t.gap));
    self.delivery_us = self.delivery_us.max(micros(t.delivery));
    self.pulse_age_us = self.pulse_age_us.max(micros(t.age));
    self.projected_samples = self.projected_samples.max(t.projected);
  }
}

#[test]
fn submitting_one_pane_does_not_erase_the_other_panes_longest_wait() {
  use crate::transport::Timing;
  let mut both = [Dispatch::default(); 2];
  let late = Refresh {
    interval_us: 190000,
    late_us: 181000,
    tick_us: 940,
    ..Default::default()
  };
  let audio = Timing {
    updates: 12,
    gap: Duration::from_millis(13),
    delivery: Duration::from_millis(125),
    age: Duration::from_millis(70),
    projected: 3360,
  };
  for side in &mut both {
    side.observe(late, audio, Some(Wake::Turn))
  }
  let a = std::mem::take(&mut both[0]);
  assert_eq!(a.ticks, 1);
  assert_eq!(a.turn_wakes, 1);
  for side in &mut both {
    side.observe(
      Refresh {
        interval_us: 6000,
        late_us: 600,
        tick_us: 90,
        ..Default::default()
      },
      Timing {
        updates: 1,
        ..Default::default()
      },
      Some(Wake::Scrub),
    );
  }
  assert_eq!(both[0].pulses, 1);
  assert_eq!(both[0].turn_wakes, 0);
  assert_eq!(both[0].scrub_wakes, 1);
  assert_eq!(both[0].interval_us, 6000);
  let b = both[1];
  assert_eq!(b.ticks, 2);
  assert_eq!(b.turn_wakes, 1);
  assert_eq!(b.scrub_wakes, 1);
  assert_eq!(b.interval_us, 190000);
  assert_eq!(b.late_us, 181000);
  assert_eq!(b.tick_us, 940);
  assert_eq!(b.pulse_gap_us, 13000);
  assert_eq!(b.pulse_age_us, 70000);
  assert_eq!(b.delivery_us, 125000);
  assert_eq!(b.projected_samples, 3360);
  assert_eq!(b.pulses, 13);
}

#[derive(Serialize)]
struct Frame {
  dispatch: Dispatch,
  size: Size,
  refresh: Refresh,
  #[serde(skip_serializing_if = "Option::is_none")]
  memory: Option<Memory>,
  at_us: u64,
  reference: bool,
  playing: bool,
  audio: bool,
  audio_queued: u64,
  audio_buffering: bool,
  audio_rebuffers: u64,
  preparing_playback: bool,
  video_buffering: bool,
  video_rebuffers: u64,
  clock: u64,
  epoch: u64,
  accepted: u64,
  prefetched: bool,
  buffered: usize,
  scheduled: usize,
  visible: Time,
  #[serde(skip_serializing_if = "Option::is_none")]
  observer: Option<ViewAngle>,
  #[serde(skip_serializing_if = "Option::is_none")]
  requested_observer: Option<ViewAngle>,
  target: Time,
  step: Time,
  slot: u64,
  target_slot: u64,
  #[serde(skip_serializing_if = "Option::is_none")]
  timing: Option<Timings>,
}

/// Loading captions drawn since the start of a trace, independent of
/// the bounded histories of completed pictures and render requests.
#[derive(Default, Serialize)]
struct LoadingPaints {
  primary: u64,
  reference: u64,
}

struct Capture {
  loading_paints: LoadingPaints,
  start: Instant,
  last_tick: Option<(Instant, Instant)>,
  pending: [Dispatch; 2],
  refresh: Refresh,
  last_memory: Option<Instant>,
  capacity: usize,
  frames: VecDeque<Frame>,
  discarded: u64,
  issued: u64,
  renders: VecDeque<Completed>,
  discarded_renders: u64,
}
/// Only owned numbers and timings leave the window. Freeze elapsed time
/// before transferring the rings to the agent's response thread.
pub(crate) struct Report {
  duration_us: u64,
  log: Capture,
}

impl Report {
  pub fn value(self) -> Value {
    let log = self.log;
    json!({"duration_us":self.duration_us,"capacity":log.capacity,
      "discarded":log.discarded,"paints":log.frames,
      "loading_paints":log.loading_paints,
      "issued":log.issued,"renders":log.renders,"discarded_renders":log.discarded_renders})
  }
}

type Recorder = Rc<RefCell<Option<Capture>>>;

#[derive(Default)]
pub(super) struct Trace(Recorder);

impl Trace {
  pub(super) fn next_request(&self) -> Option<u64> {
    let mut slot = self.0.borrow_mut();
    let log = slot.as_mut()?;
    log.issued += 1;
    Some(log.issued)
  }

  pub(super) fn received(&self, frame: &Displayed, obsolete: bool) {
    let Some(work) = frame.cost.as_deref() else {
      return;
    };
    let mut slot = self.0.borrow_mut();
    let Some(log) = slot.as_mut() else { return };
    if work.queued < log.start {
      return;
    }
    if log.renders.len() == log.capacity {
      log.renders.pop_front();
      log.discarded_renders += 1;
    }
    log.renders.push_back(Completed {
      behind: work.behind,
      request: work.request,
      epoch: frame.epoch,
      at: frame.at,
      advancing: work.advancing,
      observer: frame.observer,
      obsolete,
      cancelled: work.cancelled,
      failed: frame.image.as_ref().is_some_and(Result::is_err)
        || frame.reference.as_ref().is_some_and(Result::is_err),
      queued_us: micros(work.queued.duration_since(log.start)),
      started_us: micros(work.started.duration_since(log.start)),
      finished_us: micros(work.finished.duration_since(log.start)),
      received_us: micros(log.start.elapsed()),
      measurement: work.measurement,
    });
  }
}

/// Keep a receipt only for the working monitor. Recording this one
/// time does not enable the profiler or retain a decoded surface.
pub(super) type ScreenTime = Rc<Cell<Option<(u64, Time)>>>;

pub(crate) struct Paint {
  screen: Option<ScreenTime>,
  epoch: u64,
  at: Time,
  trace: Option<Box<TracePaint>>,
}

impl Paint {
  pub fn submit(event: Option<Self>, draw: impl FnOnce()) {
    let start = event
      .as_ref()
      .and_then(|p| p.trace.as_ref())
      .map(|_| Instant::now());
    draw();
    let Some(event) = event else { return };
    if let Some(screen) = event.screen {
      screen.set(Some((event.epoch, event.at)));
    }
    if let (Some(trace), Some(start)) = (event.trace, start) {
      trace.submit(start);
    }
  }
}

struct TracePaint {
  recorder: Recorder,
  frame: Frame,
  work: Option<Work>,
}

impl TracePaint {
  /// This is the submission to the window, before any platform compositor
  /// or physical display latency. Thumbnails never own a paint ticket.
  pub fn submit(mut self, start: Instant) {
    let now = Instant::now();
    let mut entry = self.recorder.borrow_mut();
    let Some(log) = entry.as_mut() else { return };
    self.frame.at_us = micros(now.duration_since(log.start));
    self.frame.refresh = log.refresh;
    self.frame.refresh.surface_us = micros(now.duration_since(start));
    self.frame.dispatch = std::mem::take(&mut log.pending[usize::from(self.frame.reference)]);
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
    self.frame.timing = self
      .work
      .filter(|w| w.queued >= log.start)
      .map(|w| Timings {
        request: w.request,
        wait_us: w.started.duration_since(w.queued).as_micros() as u64,
        render_us: w.finished.duration_since(w.started).as_micros() as u64,
        submitted_us: now.duration_since(w.finished).as_micros() as u64,
        measurement: w.measurement,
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
  pub fn trace_tick(
    &mut self,
    deadline: Instant,
    started: Instant,
    timing: crate::transport::Timing,
    wake: Option<Wake>,
  ) {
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
      surface_us: 0,
    };
    for pane in &mut log.pending {
      pane.observe(log.refresh, timing, wake);
    }
  }
  pub fn start_trace(&mut self, capacity: Option<usize>) -> Result<Value> {
    ensure!(!self.tracing(), "finish the active trace first");
    let capacity = capacity.unwrap_or(DEFAULT_PAINTS);
    ensure!(
      (1..=MAX_PAINTS).contains(&capacity),
      "trace capacity must be between 1 and {MAX_PAINTS}"
    );
    self.trace = Trace(Rc::new(RefCell::new(Some(Capture {
      loading_paints: LoadingPaints::default(),
      start: Instant::now(),
      last_tick: None,
      pending: Default::default(),
      refresh: Refresh::default(),
      last_memory: None,
      capacity,
      frames: VecDeque::new(),
      discarded: 0,
      issued: 0,
      renders: VecDeque::new(),
      discarded_renders: 0,
    }))));
    Ok(json!({"capacity":capacity}))
  }

  pub fn finish_trace(&mut self) -> Result<Box<Report>> {
    let log = self
      .trace
      .0
      .borrow_mut()
      .take()
      .context("no active trace")?;
    Ok(Box::new(Report {
      duration_us: micros(log.start.elapsed()),
      log,
    }))
  }

  pub(super) fn tracing(&self) -> bool {
    self.trace.0.borrow().is_some()
  }

  pub fn trace_status(&self) -> Option<Value> {
    let slot = self.trace.0.borrow();
    let log = slot.as_ref()?;
    Some(json!({
      "capacity":log.capacity,"paints":log.frames.len(),"discarded":log.discarded,
      "loading_paints":log.loading_paints,
      "issued":log.issued,"renders":log.renders.len(),"discarded_renders":log.discarded_renders
    }))
  }

  /// Count a caption at paint time. Constructing an element or reading
  /// the current state does not mean it was submitted to the window.
  pub fn loading_paint(&self, reference: bool) -> Option<impl FnOnce() + use<>> {
    if !self.tracing() {
      return None;
    }
    let recorder = self.trace.0.clone();
    Some(move || {
      if let Some(log) = recorder.borrow_mut().as_mut() {
        if reference {
          log.loading_paints.reference += 1;
        } else {
          log.loading_paints.primary += 1;
        }
      }
    })
  }

  pub fn monitor_paint(&self, m: &Model, t: &Transport, reference: bool) -> Option<Paint> {
    let image = self.latest.as_ref()?;
    Some(Paint {
      screen: (!reference).then(|| self.screen_time.clone()),
      epoch: image.epoch,
      at: image.at,
      trace: self.trace_paint(m, t, reference),
    })
  }

  fn trace_paint(&self, m: &Model, t: &Transport, reference: bool) -> Option<Box<TracePaint>> {
    if !self.tracing() {
      return None;
    }
    let image = self.latest.as_ref()?;
    let step = m.step();
    let target = m.current();
    let visible = image.at;
    let frame = Frame {
      dispatch: Default::default(),
      size: self.image(reference)?.as_ref().ok()?.size,
      refresh: Refresh::default(),
      memory: None,
      at_us: 0,
      reference,
      playing: t.playing(),
      audio: t.uses_audio(),
      audio_queued: t.queued,
      audio_buffering: t.buffering,
      audio_rebuffers: t.rebuffers,
      preparing_playback: t.preparing(),
      video_buffering: t.video_buffering,
      video_rebuffers: t.video_rebuffers,
      clock: t.generation(),
      epoch: image.epoch,
      accepted: self.presented,
      prefetched: image.prefetched,
      buffered: self.buffered(),
      scheduled: self.scheduled.len(),
      visible,
      observer: image.observer,
      requested_observer: ViewAngle::requested(m),
      target,
      step,
      slot: visible.index_of(step).ok()?,
      target_slot: target.index_of(step).ok()?,
      timing: None,
    };
    Some(Box::new(TracePaint {
      recorder: self.trace.0.clone(),
      frame,
      work: image.cost.as_deref().copied(),
    }))
  }
}
