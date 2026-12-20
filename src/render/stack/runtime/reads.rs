//! Overlap independent layer reads with V1. Each slot owns at most one
//! open stream or image job. Only the render thread touches the Metal mixer.
use super::*;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::Duration;

pub(super) enum Read {
  Video(decode::Stream, PathBuf, f64),
  Photo(PathBuf, Option<usize>),
}

pub(super) enum Sample {
  Video(decode::Stream),
  Photo(Frame, Option<usize>),
}

impl Read {
  pub(super) fn run(self, width: u32, cancel: &AtomicBool) -> Result<Sample, String> {
    check(cancel)?;
    match self {
      Self::Video(mut stream, path, ms) => {
        stream.sample(&path, ms, width, cancel)?;
        Ok(Sample::Video(stream))
      }
      Self::Photo(path, index) => Ok(Sample::Photo(photo(&path, width)?, index)),
    }
  }
}

impl Sample {
  pub(super) fn install(self, feed: &mut Feed<'_>) {
    match self {
      Self::Video(stream) => feed.stream = Some(stream),
      Self::Photo(frame, index) => {
        feed.frame = Some(frame);
        feed.index = index;
      }
    }
  }
}

struct Reader {
  input: SyncSender<Read>,
  output: Receiver<Result<Sample, String>>,
  stop: Arc<AtomicBool>,
}

impl Drop for Reader {
  fn drop(&mut self) {
    self.stop.store(true, Ordering::Release);
  }
}

impl Reader {
  fn start(width: u32) -> Option<Self> {
    let (input, rx) = mpsc::sync_channel::<Read>(1);
    let (tx, output) = mpsc::sync_channel(1);
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = stop.clone();
    std::thread::Builder::new()
      .spawn(move || {
        while let Ok(job) = rx.recv() {
          if tx.send(job.run(width, &cancel)).is_err() {
            break;
          }
        }
      })
      .ok()?;
    Some(Self {
      input,
      output,
      stop,
    })
  }

  fn receive(&self, cancel: &AtomicBool) -> Result<Sample, String> {
    loop {
      check(cancel)?;
      match self.output.recv_timeout(Duration::from_millis(16)) {
        Ok(result) => return result,
        Err(mpsc::RecvTimeoutError::Timeout) => continue,
        Err(mpsc::RecvTimeoutError::Disconnected) => break,
      }
    }
    Err("Layer reader stopped.".into())
  }
}

#[derive(Default)]
pub(super) struct Readers {
  slots: Vec<Reader>,
  pending: Vec<String>,
  at: u64,
  ahead: bool,
}

impl Readers {
  // The caller can abandon a prepared frame before drawing it. Never
  // apply an old reply to another clock tick, even after a failed render.
  pub(super) fn begin(&mut self, at: u64) {
    // A worker can start a PNG sequence's next frame during composition.
    // Adopt those reads only on the exact predicted tick, once.
    if std::mem::take(&mut self.ahead) && self.at == at {
      return;
    }
    self.at = at;
    if !self.pending.is_empty() {
      self.slots.clear();
      self.pending.clear();
    }
  }

  pub(super) fn ahead(&mut self, at: u64) {
    debug_assert!(self.pending.is_empty());
    self.at = at;
    self.ahead = true;
  }

  pub(super) fn contains(&self, id: &str) -> bool {
    self.pending.iter().any(|item| item == id)
  }

  pub(super) fn len(&self) -> usize {
    self.pending.len()
  }

  pub(super) fn submit(&mut self, id: &str, job: Read, width: u32) {
    let i = self.pending.len();
    if i == self.slots.len() {
      let Some(slot) = Reader::start(width) else {
        return;
      };
      self.slots.push(slot);
    }
    if self.slots[i].input.try_send(job).is_ok() {
      self.pending.push(id.to_owned());
    }
  }

  pub(super) fn receive(
    &mut self,
    at: u64,
    feeds: &mut HashMap<String, Feed<'_>>,
    cancel: &AtomicBool,
  ) -> Result<(), String> {
    if self.at != at {
      self.begin(at);
      return Ok(());
    }
    for (slot, id) in self.slots.iter().zip(&self.pending) {
      let sample = slot
        .receive(cancel)
        .map_err(|e| format!("Layer {id}: {e}"))?;
      sample.install(feeds.entry(id.clone()).or_default());
    }
    self.pending.clear();
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn parallel_layer_reads_keep_each_index_and_discard_abandoned_work() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("tile.png");
    image::RgbaImage::from_pixel(32, 18, image::Rgba([90, 60, 40, 255]))
      .save(&path)
      .unwrap();
    let stop = AtomicBool::new(false);
    let mut pool = Readers::default();
    let mut feeds = HashMap::new();
    pool.begin(33);
    pool.submit("back", Read::Photo(path.clone(), Some(4)), 160);
    pool.submit("front", Read::Photo(path.clone(), Some(8)), 160);
    pool.receive(33, &mut feeds, &stop).unwrap();
    assert_eq!(feeds["back"].index, Some(4));
    assert_eq!(feeds["front"].index, Some(8));
    assert_eq!(feeds["back"].image().unwrap().width, 32);
    assert_eq!(pool.slots.len(), 2);
    pool.begin(66);
    pool.submit("front", Read::Photo(path.clone(), Some(9)), 160);
    pool.receive(100, &mut feeds, &stop).unwrap();
    assert_eq!(feeds["front"].index, Some(8));
    pool.begin(133);
    pool.submit("front", Read::Photo(path.clone(), Some(11)), 160);
    pool.begin(166);
    pool.submit("back", Read::Photo(path, Some(12)), 160);
    pool.receive(166, &mut feeds, &stop).unwrap();
    assert_eq!(feeds["front"].index, Some(8));
    assert_eq!(feeds["back"].index, Some(12));
  }

  #[test]
  fn predicted_image_reads_survive_only_the_requested_tick() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("tile.png");
    image::RgbaImage::from_pixel(32, 18, image::Rgba([13, 56, 77, 255]))
      .save(&path)
      .unwrap();
    let mut pool = Readers::default();
    let mut feeds = HashMap::new();
    let stop = AtomicBool::new(false);
    pool.ahead(33);
    pool.submit("art", Read::Photo(path.clone(), Some(7)), 160);
    pool.begin(33);
    assert!(pool.contains("art"));
    assert_eq!(pool.len(), 1);
    pool.receive(33, &mut feeds, &stop).unwrap();
    assert_eq!(feeds["art"].index, Some(7));
    pool.ahead(66);
    pool.submit(
      "art",
      Read::Photo(folder.path().join("missing.png"), Some(8)),
      160,
    );
    pool.begin(100);
    assert!(!pool.contains("art"));
    pool.receive(100, &mut feeds, &stop).unwrap();
    assert_eq!(feeds["art"].index, Some(7));
    pool.ahead(133);
    pool.submit("art", Read::Photo(path, Some(9)), 160);
    pool.begin(33);
    assert_eq!(pool.len(), 0);
  }

  #[test]
  fn parallel_layer_reads_report_the_failing_layer_and_can_restart() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("missing.png");
    let stop = AtomicBool::new(false);
    let mut pool = Readers::default();
    let mut feeds = HashMap::new();
    pool.begin(100);
    pool.submit("underlay", Read::Photo(path, None), 160);
    let error = pool.receive(100, &mut feeds, &stop).unwrap_err();
    assert!(error.contains("underlay"));
    assert!(feeds.is_empty());
    pool.begin(133);
    pool.receive(133, &mut feeds, &stop).unwrap();
    assert!(feeds.is_empty());
  }
}
