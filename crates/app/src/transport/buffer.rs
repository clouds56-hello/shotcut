//! Separate blocking source access from playback. A read at the start
//! of a new PCM window may take longer than a video frame. The sink must
//! still report its current position and honor a stop during that read.
use super::Plan;
use anyhow::{Context as _, Result, ensure};
use review_media::{Mixer, Tap};
use std::{
  sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError},
  thread,
};

pub(super) const BLOCK: u64 = 4096;
// About 2.5 s at 48 kHz. One producer and one bounded queue per player.
// Blocks contain both pre-clamp meter samples and the mix for the device.
const CAPACITY: usize = 30;

pub(super) struct Block {
  pub at: u64,
  pub mix: Vec<[f32; 2]>,
  pub meter: Vec<[f32; 2]>,
}

impl Block {
  fn render(mixer: &mut Mixer, at: u64, end: u64) -> Result<Self> {
    let mut meter = Vec::new();
    let mix = mixer.render_tapped(at..end, |tap, _, data| {
      if matches!(tap, Tap::BeforeClamp) {
        meter.extend_from_slice(data);
      }
    })?;
    ensure!(
      meter.len() == mix.len(),
      "missing input for the playback meter"
    );
    Ok(Self { at, mix, meter })
  }
}

struct Request {
  plan: Plan,
  origin: u64,
  end: u64,
  queue: SyncSender<Result<Block>>,
}

impl Request {
  fn mix(&self) -> Result<()> {
    let plan = &self.plan;
    let mut mixer = plan.subject.mixer(&plan.project, &plan.root)?;
    mixer.solo(plan.solo.as_ref())?;
    let mut at = self.origin;
    while at < self.end {
      let end = at.saturating_add(BLOCK).min(self.end);
      let block = Block::render(&mut mixer, at, end)?;
      // Dropping the old receiver cancels a full queue immediately. A read
      // already in progress may finish but cannot write into the next queue.
      if self.queue.send(Ok(block)).is_err() {
        break;
      }
      at = end;
    }
    Ok(())
  }
}

#[cfg(feature = "visual-tests")]
pub(super) type Gate = std::sync::Arc<std::sync::atomic::AtomicBool>;

pub(super) struct Decoder(
  Sender<Request>,
  #[cfg(feature = "visual-tests")] pub(super) Gate,
);
pub(super) struct Buffer(
  Receiver<Result<Block>>,
  #[cfg(feature = "visual-tests")] Gate,
);

impl Decoder {
  pub fn new() -> Result<Self> {
    let (tx, rx) = mpsc::channel::<Request>();
    thread::Builder::new()
      .name("preview mix".into())
      .spawn(move || {
        while let Ok(job) = rx.recv() {
          let job = rx.try_iter().last().unwrap_or(job);
          if let Err(error) = job.mix() {
            let _ = job.queue.send(Err(error));
          }
        }
      })?;
    Ok(Self(
      tx,
      #[cfg(feature = "visual-tests")]
      Gate::default(),
    ))
  }

  pub fn prepare(&self, plan: Plan, origin: u64, end: u64) -> Result<Buffer> {
    let (queue, rx) = mpsc::sync_channel(CAPACITY);
    self
      .0
      .send(Request {
        plan,
        origin,
        end,
        queue,
      })
      .ok()
      .context("audio decoder unavailable")?;
    Ok(Buffer(
      rx,
      #[cfg(feature = "visual-tests")]
      self.1.clone(),
    ))
  }
}

impl Buffer {
  pub fn poll(&self) -> Result<Option<Block>> {
    // A hidden integration test can withhold otherwise ready blocks.
    // Keep the decoder connected and preserve the normal playback path.
    #[cfg(feature = "visual-tests")]
    if self.1.load(std::sync::atomic::Ordering::Relaxed) {
      return Ok(None);
    }
    match self.0.try_recv() {
      Ok(result) => result.map(Some),
      Err(TryRecvError::Empty) => Ok(None),
      Err(e) => Err(e).context("audio decoder ended before the selected range"),
    }
  }
}

#[cfg(test)]
pub(super) fn manual() -> (SyncSender<Result<Block>>, Buffer) {
  let (tx, rx) = mpsc::sync_channel(CAPACITY);
  (
    tx,
    Buffer(
      rx,
      #[cfg(feature = "visual-tests")]
      Gate::default(),
    ),
  )
}
