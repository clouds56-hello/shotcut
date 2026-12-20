//! Playback is tied to audio sample positions when a mix is present.
//! The window only consumes clock updates. A sink, reader or device call
//! never runs on the window thread.
mod meter;
use anyhow::{Result, ensure};
use review_core::{Id, Project, Time};
use review_media::{MediaRoot, Mixer, Playback, SAMPLE_RATE};
use std::{
  sync::{
    Arc,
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

struct Plan {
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
  mixer: Mixer,
  sink: Playback,
  origin: u64,
  next: u64,
  end: u64,
  start: Instant,
  manual: bool,
  peak: f32,
  meter: meter::Meter,
}

impl Stream {
  fn start(plan: Plan, manual: bool) -> Result<Self> {
    let mut mixer = plan.subject.mixer(&plan.project, &plan.root)?;
    mixer.solo(plan.solo.as_ref())?;
    let origin = plan.at.units_ceil(SAMPLE_RATE)?;
    let mut stream = Self {
      key: plan.key,
      mixer,
      sink: Playback::open(manual)?,
      origin,
      next: origin,
      end: plan.end.units_ceil(SAMPLE_RATE)?,
      start: Instant::now(),
      manual,
      peak: 0.,
      meter: meter::Meter::new(origin),
    };
    stream.fill(origin)?;
    stream.sink.start()?;
    stream.start = Instant::now();
    Ok(stream)
  }

  fn fill(&mut self, at: u64) -> Result<()> {
    ensure!(at <= self.next, "preview audio underrun");
    while self.next < self.end && self.next - at < 12288 {
      let n = (self.next + 4096).min(self.end);
      let data = self.mixer.render_tapped(self.next..n, |tap, at, data| {
        if matches!(tap, review_media::Tap::BeforeClamp) {
          self.meter.push(at, data);
        }
      })?;
      self.sink.queue(&data)?;
      self.next = n;
    }
    Ok(())
  }

  fn pulse(&mut self) -> Result<Reading> {
    let mut at = self.origin + self.sink.position()?;
    if self.manual {
      let target = (self.origin
        + (self.start.elapsed().as_secs_f64() * f64::from(SAMPLE_RATE)) as u64)
        .min(self.end);
      let mut samples = [[0.; 2]; 4096];
      while at < target {
        self.fill(at)?;
        let chunk = &mut samples[..(target - at).min(4096) as usize];
        self.sink.read(chunk)?;
        self.peak = chunk
          .iter()
          .flatten()
          .fold(self.peak, |a, b| a.max(b.abs()));
        at += chunk.len() as u64;
      }
    }
    at = at.min(self.end);
    self.fill(at)?;
    let levels = self.meter.at(at);
    if !self.manual {
      self.peak = self.peak.max(levels[0].max(levels[1]).min(1.));
    }
    Ok(Reading {
      at,
      peak: self.peak,
      levels,
    })
  }
}

struct Reading {
  at: u64,
  peak: f32,
  levels: [f32; 2],
}

struct Pulse {
  key: u64,
  value: Result<Reading>,
}

fn audio(manual: bool, rx: Receiver<Command>, tx: Sender<Pulse>) {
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
        match Stream::start(plan, manual) {
          Ok(stream) => active = Some(stream),
          Err(e) => {
            let _ = tx.send(Pulse { key, value: Err(e) });
          }
        }
      }
    }
    if let Some(stream) = &mut active {
      let value = stream.pulse();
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
  pub root: MediaRoot,
  tx: Sender<Command>,
  rx: Receiver<Pulse>,
  key: u64,
  anchor: Option<(Time, Instant)>,
  pub end: Time,
  sample: Option<Time>,
  last_pulse: Instant,
  pub solo: Option<Id>,
  pub muted: bool,
  pub looping: bool,
  pub peak: f32,
  pub levels: [f32; 2],
  pub warning: Option<String>,
}

impl Transport {
  pub fn new(root: MediaRoot, manual: bool) -> Result<Self> {
    let (tx, control) = mpsc::channel();
    let (events, rx) = mpsc::channel();
    thread::Builder::new()
      .name("preview audio".into())
      .spawn(move || audio(manual, control, events))?;
    Ok(Self {
      root,
      tx,
      rx,
      key: 0,
      anchor: None,
      end: Time::ZERO,
      sample: None,
      last_pulse: Instant::now(),
      solo: None,
      muted: false,
      looping: false,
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
  pub fn stop(&mut self) {
    if self.uses_audio() {
      let _ = self.tx.send(Command::Stop);
    }
    self.key += 1;
    self.solo = None;
    self.anchor = None;
    self.sample = None;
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
    self.peak = 0.;
    self.solo = solo.clone();
    self.warning = None;
    self.end = end;
    self.anchor = Some((at, Instant::now()));
    if !self.muted && subject.sound(&project) {
      self.last_pulse = Instant::now();
      self.sample = Some(at);
      if self
        .tx
        .send(Command::Play(Plan {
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
    self.levels = [0.; 2];
    if let Some(pos) = self.sample.take() {
      let _ = self.tx.send(Command::Stop);
      self.key += 1;
      self.anchor = Some((pos, Instant::now()));
    }
  }

  pub fn position(&mut self) -> Option<Time> {
    let (start, tick) = self.anchor?;
    if self.sample.is_none() {
      return start
        .sample_plus(Time::new(tick.elapsed().as_micros() as u64, 1_000_000).ok()?)
        .ok();
    }
    while let Ok(pulse) = self.rx.try_recv() {
      if pulse.key != self.key {
        continue;
      }
      match pulse.value {
        Ok(Reading { at, peak, levels }) => {
          self.sample = Time::new(at, SAMPLE_RATE).ok();
          self.peak = peak;
          self.levels = levels;
          self.last_pulse = Instant::now();
        }
        Err(e) => {
          self.fallback(format!("Audio unavailable · {e:#}"));
          break;
        }
      }
    }
    if self.last_pulse.elapsed() > Duration::from_secs(3) {
      self.fallback("Audio clock timed out".into());
    }
    self.sample
  }
}
