//! Independent inputs in one composite can be checked and decoded at
//! the same time. Workers only receive the exact member chosen by the
//! evaluator. A reply belongs to one draw and holds no device resources.
use super::{Sources, Stamp};
use crate::FrameCost;
use anyhow::{Result, ensure};
use review_core::{Media, MediaKind, Object, Project, Sample};
use std::{
  path::{Path, PathBuf},
  sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
  time::Duration,
};

const SLOTS: usize = 3;
const SLOT_BYTES: u64 = 32 * 1024 * 1024;

struct Key {
  file: PathBuf,
  stamp: Stamp,
  still: Media,
}

impl Key {
  fn reusable(&self, path: &Path, stamp: Stamp, still: &Media) -> bool {
    self.file == path && self.stamp == stamp && &self.still == still
  }

  fn reservation(&self) -> Option<u64> {
    let MediaKind::Image { size } = self.still.media else {
      return None;
    };
    // Reserve encoded bytes, the largest supported PNG expansion
    // (RGBA16) and a possible conversion to RGBA8.
    let bytes = u64::from(size.width)
      .checked_mul(u64::from(size.height))?
      .checked_mul(12)?;
    bytes.checked_add(self.still.identity.as_ref()?.bytes)
  }
}

struct Work {
  still: Media,
  file: PathBuf,
  stamp: Stamp,
  measure: bool,
  reply: SyncSender<Answer>,
}

struct Answer {
  image: Result<image::RgbaImage>,
  cost: FrameCost,
}

fn launch() -> Option<SyncSender<Work>> {
  // At most one new request can wait behind an abandoned read. The
  // abandoned draw drops its receiver and can never consume a later read.
  let (send, receive) = mpsc::sync_channel::<Work>(1);
  std::thread::Builder::new()
    .name("render input".into())
    .spawn(move || {
      while let Ok(job) = receive.recv() {
        let mut cost = FrameCost::default();
        let image = crate::frames::read_member(
          &job.file,
          job.stamp,
          &job.still,
          job.measure.then_some(&mut cost),
        );
        let _ = job.reply.send(Answer { image, cost });
      }
    })
    .ok()?;
  Some(send)
}

#[derive(Default)]
pub(super) struct Workers(Vec<SyncSender<Work>>);

impl Workers {
  fn send(&mut self, slot: usize, key: &Key, measure: bool) -> Option<Receiver<Answer>> {
    if self.0.len() == slot {
      self.0.push(launch()?);
    }
    let (reply, rx) = mpsc::sync_channel(1);
    self.0[slot]
      .try_send(Work {
        file: key.file.clone(),
        stamp: key.stamp,
        still: key.still.clone(),
        measure,
        reply,
      })
      .ok()?;
    Some(rx)
  }
}

pub(super) struct Reads<'a> {
  ready: Vec<(Key, Receiver<Answer>)>,
  current: &'a dyn Fn() -> bool,
}

impl<'a> Reads<'a> {
  pub(super) fn new(current: &'a dyn Fn() -> bool) -> Self {
    Self {
      ready: vec![],
      current,
    }
  }

  pub(super) fn pixels(
    &mut self,
    path: &Path,
    stamp: Stamp,
    media: &Media,
    mut cost: Option<&mut FrameCost>,
  ) -> Result<image::RgbaImage> {
    if let Some(index) = self
      .ready
      .iter()
      .position(|(key, _)| key.reusable(path, stamp, media))
    {
      let (_, rx) = self.ready.swap_remove(index);
      let answer = FrameCost::measured(
        &mut cost,
        || loop {
          ensure!((self.current)(), "render superseded");
          match rx.recv_timeout(Duration::from_millis(3)) {
            Ok(answer) => break Ok::<_, anyhow::Error>(Some(answer)),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break Ok(None),
          }
        },
        |c, us| c.wait_us += us,
      )?;
      if let Some(answer) = answer {
        if let Some(c) = cost {
          c.parallel += 1;
          c.bytes_read += answer.cost.bytes_read;
          c.read_us += answer.cost.read_us;
          c.verify_us += answer.cost.verify_us;
          c.decode_us += answer.cost.decode_us;
        }
        ensure!(
          Stamp::from(path.metadata()?) == stamp,
          "PNG frame changed before upload"
        );
        return answer.image;
      }
    }
    crate::frames::read_member(path, stamp, media, cost)
  }
}

impl Sources {
  pub(super) fn start_reads<'a>(
    &mut self,
    project: &Project,
    samples: &[&Sample],
    current: &'a dyn Fn() -> bool,
  ) -> Reads<'a> {
    let mut batch = Reads::new(current);
    if samples.len() < 2 {
      return batch;
    }
    let mut inputs = samples
      .iter()
      .filter_map(|s| {
        let Object::Media(m) = &project.get(&s.media).ok()?.object else {
          return None;
        };
        matches!(m.media, MediaKind::Frames(_)).then_some((m, s.at))
      })
      .peekable();
    let Some(first) = inputs.next() else {
      return batch;
    };
    if inputs.peek().is_none() {
      return batch;
    }
    let mut main: Option<Key> = None;
    for (media, at) in std::iter::once(first).chain(inputs) {
      if !(current)() || batch.ready.len() == SLOTS {
        break;
      }
      let Some((_, still)) = media.frame_member(at) else {
        continue;
      };
      let Ok(file) = self.root.select(still.folder.as_ref()).resolve(&still.path) else {
        continue;
      };
      let Ok(meta) = file.metadata() else { continue };
      let key = Key {
        file,
        stamp: Stamp::from(meta),
        still,
      };
      if self
        .images
        .get(&key.file)
        .is_some_and(|item| item.matches(&key.still, key.stamp))
        || main
          .as_ref()
          .is_some_and(|k| k.reusable(&key.file, key.stamp, &key.still))
        || batch
          .ready
          .iter()
          .any(|(k, _)| k.reusable(&key.file, key.stamp, &key.still))
      {
        continue;
      }
      // Decode the first cold member on the ordinary render worker.
      // A one-layer pass and a repeated hold need no extra thread.
      if main.is_none() {
        main = Some(key);
        continue;
      }
      let Some(bytes) = key.reservation().filter(|b| *b <= SLOT_BYTES) else {
        continue;
      };
      if let Some(rx) = self
        .readers
        .send(batch.ready.len(), &key, self.cost.is_some())
      {
        batch.ready.push((key, rx));
        if let Some(c) = &mut self.cost {
          c.frames.get_or_insert_default().reserved_bytes += bytes;
        }
      }
    }
    batch
  }
}
