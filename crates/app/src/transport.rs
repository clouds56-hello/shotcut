//! Playback is tied to audio sample positions when a mix is present.
//! The window only consumes clock updates. A sink, reader or device call
//! never runs on the window thread.
mod buffer;
mod device;
pub(crate) use device::Timing;
mod meter;
#[cfg(test)]
mod tests;
use anyhow::{Result, ensure};
use review_core::{Id, Project, Time};
use review_media::{MediaRoot, Mixer, Playback, SAMPLE_RATE};
use std::{
  sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
  },
  thread,
  time::{Duration, Instant},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Subject {
  Sequence(Id),
  Source(Id),
}

impl Subject {
  pub fn id(&self) -> &Id {
    match self {
      Self::Sequence(id) | Self::Source(id) => id,
    }
  }
  pub fn sound(&self, project: &Project) -> bool {
    match self {
      Self::Sequence(id) => project.sequence(id).is_ok_and(|s| !s.audio.is_empty()),
      Self::Source(id) => project.source_sound(id).ok().flatten().is_some(),
    }
  }
  pub fn mixer(&self, project: &Project, root: &MediaRoot) -> Result<Mixer> {
    match self {
      Self::Sequence(id) => Mixer::new(root, project, id),
      Self::Source(id) => Mixer::source(root, project, id),
    }
  }
}

/// One permit per play request. The decoder and the sound sink can
/// prepare in parallel with video. Pausing or seeking drops the old
/// permit and a later play cannot start that old sink.
type StartPermit = Arc<AtomicBool>;
const START_HINT: Duration = Duration::from_millis(100);
const START_LIMIT: Duration = Duration::from_millis(500);

struct Plan {
  permit: StartPermit,
  root: MediaRoot,
  key: u64,
  project: Arc<Project>,
  subject: Subject,
  at: Time,
  end: Time,
  solo: Option<Id>,
}

enum Command {
  Stop,
  Play(Plan),
}

struct Stream {
  key: u64,
  pending: buffer::Buffer,
  sink: Playback,
  origin: u64,
  next: u64,
  end: u64,
  start: Option<Instant>,
  permit: Option<StartPermit>,
  manual: bool,
  peak: f32,
  rebuffers: u64,
  meter: meter::Meter,
  next_notice: Option<Instant>,
}

// Start promptly. Once playing, keep enough sound scheduled for a slow
// disk read or a delayed device tick without changing start latency.
const START_AHEAD: u64 = 3 * buffer::BLOCK;
const DEVICE_AHEAD: u64 = 6 * buffer::BLOCK;

impl Stream {
  fn start(plan: Plan, manual: bool, decoder: &buffer::Decoder) -> Result<Self> {
    let origin = plan.at.units_ceil(SAMPLE_RATE)?;
    let end = plan.end.units_ceil(SAMPLE_RATE)?;
    let key = plan.key;
    let permit = plan.permit.clone();
    let pending = decoder.prepare(plan, origin, end)?;
    let mut stream = Self::connect(key, pending, origin, end, manual)?;
    stream.permit = Some(permit);
    Ok(stream)
  }

  fn connect(
    key: u64,
    pending: buffer::Buffer,
    origin: u64,
    end: u64,
    manual: bool,
  ) -> Result<Self> {
    Ok(Self {
      key,
      pending,
      sink: Playback::open(manual)?,
      origin,
      next: origin,
      end,
      start: None,
      permit: None,
      manual,
      peak: 0.,
      rebuffers: 0,
      meter: meter::Meter::new(origin),
      next_notice: None,
    })
  }

  /// No media reads, waiting for channel messages or mixing on this thread.
  fn fill(&mut self, at: u64) -> Result<()> {
    ensure!(at <= self.next, "device advanced past the audio schedule");
    let ahead = if self.start.is_some() {
      DEVICE_AHEAD
    } else {
      START_AHEAD
    };
    while self.next < self.end && self.next - at < ahead {
      let Some(block) = self.pending.poll()? else {
        break;
      };
      ensure!(block.at == self.next, "audio block out of order");
      ensure!(
        !block.mix.is_empty()
          && block.mix.len() == block.meter.len()
          && block.mix.len() as u64 <= buffer::BLOCK.min(self.end - self.next),
        "invalid playback block length"
      );
      self.sink.queue(&block.mix)?;
      self.meter.push(block.at, &block.meter);
      self.next += block.mix.len() as u64;
    }
    Ok(())
  }

  // The player drained its last scheduled block before another block
  // arrived. Keep the producer and session. Restart the device clock at
  // the first sample the listener has not heard, ignoring elapsed silence.
  fn rebuffer(&mut self) -> Result<Option<Reading>> {
    self.sink.reset()?;
    self.origin = self.next;
    self.meter = meter::Meter::new(self.origin);
    self.start = None;
    self.rebuffers += 1;
    Ok(Some(Reading {
      measured: Instant::now(),
      at: self.origin,
      queued: 0,
      peak: self.peak,
      levels: [0.; 2],
      buffering: true,
      rebuffers: self.rebuffers,
    }))
  }

  /// Missing source data is distinct from a failed device clock. While
  /// the mixer refills its reserve the sink is stopped at the next real
  /// sample. Keep the UI informed without moving it or starting a clock.
  fn waiting(&mut self, now: Instant) -> Option<Reading> {
    if self
      .permit
      .as_ref()
      .is_some_and(|p| !p.load(Ordering::Acquire))
    {
      return None;
    }
    if now < *self.next_notice.get_or_insert(now + START_HINT) {
      return None;
    }
    self.next_notice = Some(now + Duration::from_millis(200));
    Some(Reading {
      measured: now,
      at: self.origin,
      queued: self.next - self.origin,
      peak: self.peak,
      levels: [0.; 2],
      buffering: true,
      rebuffers: self.rebuffers,
    })
  }
  fn pulse(&mut self) -> Result<Option<Reading>> {
    if self.origin >= self.end {
      return Ok(Some(Reading {
        measured: Instant::now(),
        at: self.end,
        buffering: false,
        rebuffers: self.rebuffers,
        peak: 0.,
        levels: [0.; 2],
        queued: 0,
      }));
    }
    let start = if let Some(t) = self.start {
      t
    } else {
      self.fill(self.origin)?;
      if self.next < self.end && self.next - self.origin < START_AHEAD {
        return Ok(None);
      }
      if self
        .permit
        .as_ref()
        .is_some_and(|permit| !permit.load(Ordering::Acquire))
      {
        return Ok(None);
      }
      self.permit = None;
      self.next_notice = None;
      self.sink.start()?;
      *self.start.insert(Instant::now())
    };
    let mut at = (self.origin + self.sink.position()?).min(self.end);
    let mut measured = Instant::now();
    if !self.manual && at >= self.next && self.next < self.end {
      return self.rebuffer();
    }
    self.fill(at)?;
    if self.manual {
      measured = Instant::now();
      let target = (self.origin
        + (measured.duration_since(start).as_secs_f64() * f64::from(SAMPLE_RATE)) as u64)
        .min(self.end);
      let mut samples = [[0.; 2]; buffer::BLOCK as usize];
      while at < target {
        self.fill(at)?;
        if self.next == at {
          return self.rebuffer();
        }
        let count = (target.min(self.next) - at).min(buffer::BLOCK);
        let chunk = &mut samples[..count as usize];
        self.sink.read(chunk)?;
        self.peak = chunk
          .iter()
          .flatten()
          .fold(self.peak, |a, b| a.max(b.abs()));
        at += count;
      }
    }
    let levels = self.meter.at(at);
    if !self.manual {
      self.peak = self.peak.max(levels[0].max(levels[1]).min(1.));
    }
    Ok(Some(Reading {
      measured,
      at,
      peak: self.peak,
      levels,
      queued: self.next - at,
      buffering: false,
      rebuffers: self.rebuffers,
    }))
  }
}

struct Reading {
  measured: Instant,
  buffering: bool,
  rebuffers: u64,
  queued: u64,
  at: u64,
  peak: f32,
  levels: [f32; 2],
}

struct Pulse {
  key: u64,
  value: Result<Reading>,
}

fn audio(manual: bool, decoder: buffer::Decoder, rx: Receiver<Command>, tx: Sender<Pulse>) {
  let mut active: Option<Stream> = None;
  loop {
    let command = if active.is_none() {
      let Ok(item) = rx.recv() else { break };
      Some(item)
    } else {
      match rx.recv_timeout(Duration::from_millis(6)) {
        Ok(item) => Some(item),
        Err(mpsc::RecvTimeoutError::Timeout) => None,
        Err(_) => break,
      }
    };
    if let Some(item) = command {
      active = None;
      let item = rx.try_iter().last().unwrap_or(item);
      if let Command::Play(plan) = item {
        let key = plan.key;
        match Stream::start(plan, manual, &decoder) {
          Ok(stream) => active = Some(stream),
          Err(e) => {
            let _ = tx.send(Pulse { key, value: Err(e) });
          }
        }
      }
    }
    if let Some(stream) = &mut active {
      let value = match stream.pulse() {
        Ok(None) => {
          let Some(wait) = stream.waiting(Instant::now()) else {
            continue;
          };
          Ok(wait)
        }
        Ok(Some(reading)) => Ok(reading),
        Err(e) => Err(e),
      };
      let done = !value.as_ref().is_ok_and(|reading| reading.at < stream.end);
      if tx
        .send(Pulse {
          key: stream.key,
          value,
        })
        .is_err()
      {
        break;
      }
      if done {
        active = None
      }
    }
  }
}

pub struct Transport {
  #[cfg(feature = "visual-tests")]
  withheld: buffer::Gate,
  pub root: MediaRoot,
  tx: Sender<Command>,
  rx: Receiver<Pulse>,
  key: u64,
  anchor: Option<(Time, Instant)>,
  preroll: Option<StartPermit>,
  pub end: Time,
  sample: Option<Time>,
  last_pulse: Instant,
  device: device::Device,
  pub timing: Timing,
  #[cfg(feature = "visual-tests")]
  pub delay_positions: bool,
  pub solo: Option<Id>,
  pub muted: bool,
  pub looping: bool,
  pub queued: u64,
  pub buffering: bool,
  pub rebuffers: u64,
  pub video_buffering: bool,
  pub video_rebuffers: u64,
  pub peak: f32,
  pub levels: [f32; 2],
  pub warning: Option<String>,
}

impl Transport {
  pub fn new(root: MediaRoot, manual: bool) -> Result<Self> {
    let (tx, control) = mpsc::channel();
    let (events, rx) = mpsc::channel();
    let decoder = buffer::Decoder::new()?;
    #[cfg(feature = "visual-tests")]
    let withheld = decoder.1.clone();
    thread::Builder::new()
      .name("preview audio".into())
      .spawn(move || audio(manual, decoder, control, events))?;
    Ok(Self {
      #[cfg(feature = "visual-tests")]
      withheld,
      root,
      tx,
      rx,
      key: 0,
      anchor: None,
      preroll: None,
      end: Time::ZERO,
      sample: None,
      last_pulse: Instant::now(),
      device: Default::default(),
      timing: Default::default(),
      #[cfg(feature = "visual-tests")]
      delay_positions: false,
      solo: None,
      muted: false,
      looping: false,
      queued: 0,
      buffering: false,
      rebuffers: 0,
      video_buffering: false,
      video_rebuffers: 0,
      peak: 0.,
      levels: [0.; 2],
      warning: None,
    })
  }

  pub fn generation(&self) -> u64 {
    self.key
  }

  pub fn playing(&self) -> bool {
    self.anchor.is_some()
  }
  pub fn uses_audio(&self) -> bool {
    self.sample.is_some()
  }
  #[cfg(feature = "visual-tests")]
  pub fn withhold_audio(&self, blocked: bool) {
    self
      .withheld
      .store(blocked, std::sync::atomic::Ordering::Relaxed);
  }

  pub fn stop(&mut self) {
    #[cfg(feature = "visual-tests")]
    self.withhold_audio(false);
    if self.uses_audio() {
      let _ = self.tx.send(Command::Stop);
    }
    self.key += 1;
    self.solo = None;
    self.anchor = None;
    self.preroll = None;
    self.sample = None;
    self.device = Default::default();
    self.timing = Default::default();
    #[cfg(feature = "visual-tests")]
    {
      self.delay_positions = false;
    }
    self.queued = 0;
    self.buffering = false;
    self.video_buffering = false;
    self.levels = [0.; 2];
  }
  pub fn play(
    &mut self,
    project: Arc<Project>,
    subject: Subject,
    at: Time,
    end: Time,
    solo: Option<Id>,
  ) {
    self.stop();
    self.rebuffers = 0;
    self.video_rebuffers = 0;
    self.peak = 0.;
    self.solo = solo.clone();
    self.warning = None;
    self.end = end;
    self.anchor = Some((at, Instant::now()));
    let permit = Arc::new(AtomicBool::new(false));
    self.preroll = Some(permit.clone());
    if !self.muted && subject.sound(&project) {
      self.last_pulse = Instant::now();
      self.sample = Some(at);
      if self
        .tx
        .send(Command::Play(Plan {
          permit,
          root: self.root.clone(),
          key: self.key,
          project,
          subject,
          solo,
          at,
          end,
        }))
        .is_err()
      {
        self.fallback("Audio worker disconnected".into());
      }
    }
  }

  fn fallback(&mut self, message: String) {
    self.warning = Some(message);
    self.queued = 0;
    self.buffering = false;
    self.levels = [0.; 2];
    if let Some(pos) = self.sample.take() {
      let _ = self.tx.send(Command::Stop);
      self.key += 1;
      self.anchor = Some((pos, Instant::now()));
    }
  }

  /// Target the next slot using the same clock as position(). Waking
  /// between distant frames keeps the viewer responsive to user input.
  pub fn wake_for(&self, next: Time, now: Instant) -> Instant {
    if self.uses_audio() {
      let poll = now + Duration::from_millis(6);
      let boundary = next
        .units_ceil(SAMPLE_RATE)
        .ok()
        .and_then(|sample| self.device.deadline(sample));
      return boundary.map_or(poll, |t| t.max(now).min(poll));
    }
    let Some((start, tick)) = self.anchor else {
      return now;
    };
    let until = next.sample_since(start).map_or(Duration::ZERO, |d| {
      // Bound the conversion even for a very long single frame.
      let seconds = d.as_seconds() - now.saturating_duration_since(tick).as_secs_f64();
      Duration::from_secs_f64(seconds.clamp(0., 1.))
    });
    let responsive = Duration::from_millis(11);
    now
      + if until > responsive {
        (until / 2).min(responsive)
      } else {
        until
      }
  }

  pub fn preparing(&self) -> bool {
    self.preroll.is_some()
  }

  /// The audio clock remains authoritative while the device is running.
  /// Without sound a stalled decoder must not let the wall clock skip
  /// whole shots. Freeze at the last requested slot until it is ready.
  pub fn position(
    &mut self,
    target: Time,
    ready: bool,
    shown: Option<Time>,
    next_ready: bool,
  ) -> Option<Time> {
    self.timing = Timing::default();
    let (start, tick) = self.anchor?;
    if let Some(permit) = &self.preroll {
      let elapsed = tick.elapsed();
      if !(ready && next_ready) && elapsed < START_LIMIT {
        self.video_buffering = elapsed >= START_HINT;
        return Some(start);
      }
      // Start the silent clock here as well. Charging the first hardware
      // submission to playback can skip several pictures before frame one.
      permit.store(true, Ordering::Release);
      self.preroll = None;
      self.video_buffering = false;
      self.anchor = Some((start, Instant::now()));
      self.last_pulse = Instant::now();
      return Some(start);
    }
    if self.sample.is_none() {
      let now = Instant::now();
      let elapsed = Time::new(now.duration_since(tick).as_micros() as u64, 1_000_000).ok()?;
      let at = start.sample_plus(elapsed).ok()?;
      let shown = shown
        .filter(|s| (start..=target).contains(s))
        .unwrap_or(start);
      let behind = !ready && at.sample_since(shown).is_ok_and(|d| d >= Time::millis(150));
      if self.video_buffering || behind {
        if !self.video_buffering {
          self.video_rebuffers += 1;
        }
        self.video_buffering = !ready;
        self.anchor = Some((target, now));
        return Some(target);
      }
      return Some(at);
    }
    while let Ok(pulse) = self.rx.try_recv() {
      if pulse.key != self.key {
        continue;
      }
      match pulse.value {
        Ok(reading) => {
          // A test may lose position updates while the audio sink continues.
          // Always deliver real buffering, end and failure notifications.
          #[cfg(feature = "visual-tests")]
          if self.delay_positions && !reading.buffering && reading.queued > 0 {
            continue;
          }
          let now = Instant::now();
          if self.device.observe(&reading, &mut self.timing, now) {
            self.last_pulse = now
          }
          self.buffering = reading.buffering;
          self.rebuffers = reading.rebuffers;
          self.queued = reading.queued;
          self.sample = Time::new(reading.at, SAMPLE_RATE).ok();
          self.peak = reading.peak;
          self.levels = reading.levels;
        }
        Err(e) => {
          self.fallback(format!("Audio unavailable · {e:#}"));
          break;
        }
      }
    }
    if self.sample.is_some()
      && let Some(at) = self.device.position(&mut self.timing, Instant::now())
    {
      self.sample = Time::new(at, SAMPLE_RATE).ok();
    }
    if self.sample.is_some() && self.last_pulse.elapsed() > Duration::from_secs(3) {
      self.fallback("Audio clock timed out".into());
    }
    self.sample
  }
}
