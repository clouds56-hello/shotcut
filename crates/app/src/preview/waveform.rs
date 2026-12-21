//! Analyze each placement while building the combined waveform. The same
//! decoder pass supplies the envelope, channel peaks and overload warning.
use super::*;
use review_media::{SAMPLE_RATE, Tap};
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Default)]
pub struct TrackWave {
  first: u64,
  count: u64,
  pub data: Vec<f32>,
  pub peak: [f32; 2],
}

impl TrackWave {
  fn new(first: u64, end: u64, limit: usize) -> Self {
    let count = end - first;
    Self {
      first,
      count,
      data: vec![0.; count.min(limit as u64) as usize],
      peak: [0.; 2],
    }
  }

  fn include(&mut self, at: u64, samples: &[[f32; 2]]) {
    let count = u128::from(self.count);
    let size = self.data.len() as u128;
    for (i, [l, r]) in samples.iter().copied().enumerate() {
      self.peak[0] = self.peak[0].max(l.abs());
      self.peak[1] = self.peak[1].max(r.abs());
      if size > 0 {
        let pos = (u128::from(at - self.first) + i as u128) * size / count;
        let value = &mut self.data[pos as usize];
        *value = value.max(l.abs()).max(r.abs());
      }
    }
  }
}

#[derive(Default)]
struct Analysis {
  mix: TrackWave,
  tracks: BTreeMap<Id, TrackWave>,
}

/// Pack non-overlapping cues onto a common row. Preserve authored order
/// for simultaneous starts, with the lowest available row chosen first.
#[derive(Default)]
pub struct Lanes {
  pub rows: Vec<Vec<usize>>,
  positions: Vec<usize>,
}

impl Lanes {
  fn build(spans: impl Iterator<Item = review_core::Span>) -> Self {
    use std::{cmp::Reverse, collections::BinaryHeap};
    let mut cues = spans.enumerate().collect::<Vec<_>>();
    cues.sort_unstable_by_key(|(i, span)| (span.start, *i));
    let mut rows = Vec::<Vec<usize>>::new();
    let mut positions = vec![0; cues.len()];
    let mut occupied = BinaryHeap::<Reverse<(Time, usize)>>::new();
    let mut free = BinaryHeap::new();
    for (i, span) in cues {
      while let Some(&Reverse((end, lane))) = occupied.peek() {
        if end > span.start {
          break;
        }
        occupied.pop();
        free.push(Reverse(lane));
      }
      let lane = free.pop().map_or(rows.len(), |Reverse(lane)| lane);
      if lane == rows.len() {
        rows.push(vec![]);
      }
      rows[lane].push(i);
      positions[i] = lane;
      occupied.push(Reverse((span.end().unwrap_or_default(), lane)));
    }
    Self { rows, positions }
  }
  pub fn position(&self, i: usize) -> usize {
    self.positions.get(i).copied().unwrap_or_default()
  }
}

#[derive(Default)]
pub struct Waveform {
  pub lanes: Lanes,
  pub data: Vec<f32>,
  pub peak: [f32; 2],
  pub tracks: BTreeMap<Id, TrackWave>,
  pub error: Option<String>,
  pub missing: Option<review_media::MissingOriginal>,
  work: Option<Receiver<Result<Analysis>>>,
  cancel: Option<Sender<()>>,
  progress: Arc<AtomicU8>,
  last: u8,
}

impl Waveform {
  pub fn request(root: MediaRoot, project: &Arc<Project>, subject: Option<Subject>) -> Self {
    let mut result = Self::default();
    if let Some(subject) = subject
      && match &subject {
        // Opening a frame of a long recording needs no whole-file scan.
        Subject::Source(id) => model::is_audio(project, id),
        Subject::Sequence(_) => subject.sound(project),
      }
    {
      if let Subject::Sequence(id) = &subject
        && let Ok(sequence) = project.sequence(id)
      {
        result.lanes = Lanes::build(sequence.audio.iter().map(|s| s.span));
      }
      let project = project.clone();
      let (tx, rx) = mpsc::channel();
      let (cancel, closed) = mpsc::channel();
      result.work = Some(rx);
      result.cancel = Some(cancel);
      let progress = result.progress.clone();
      thread::spawn(move || {
        let _ = tx.send(analyze(root, project, subject, closed, progress));
      });
    }
    result
  }
  pub fn pending(&self) -> bool {
    self.work.is_some()
  }
  pub fn percent(&self) -> u8 {
    self.progress.load(Ordering::Relaxed)
  }
  pub fn poll(&mut self) -> bool {
    let Some(rx) = &self.work else {
      return false;
    };
    match rx.try_recv() {
      Ok(Ok(analysis)) => {
        self.data = analysis.mix.data;
        self.peak = analysis.mix.peak;
        self.tracks = analysis.tracks;
      }
      Ok(Err(e)) => {
        let err = MonitorError::from(e);
        self.error = Some(err.message);
        self.missing = err.missing;
      }
      Err(mpsc::TryRecvError::Empty) => {
        let now = self.percent();
        return std::mem::replace(&mut self.last, now) != now;
      }
      Err(mpsc::TryRecvError::Disconnected) => self.error = Some("Audio analysis stopped".into()),
    }
    self.work = None;
    self.cancel = None;
    true
  }
}

fn analyze(
  root: MediaRoot,
  project: Arc<Project>,
  subject: Subject,
  closed: Receiver<()>,
  progress: Arc<AtomicU8>,
) -> Result<Analysis> {
  let mut mixer = subject.mixer(&project, &root)?;
  let duration = project
    .duration(subject.id())?
    .context("expected a timed source")?;
  let count = duration.units_ceil(SAMPLE_RATE)?;
  let mut mix = TrackWave::new(0, count, 1100);
  let mut tracks = BTreeMap::new();
  if let Subject::Sequence(id) = &subject {
    let audio = &project.sequence(id)?.audio;
    let limit = (1_048_576 / audio.len().max(1)).min(768);
    for s in audio {
      let first = s.span.start.units_ceil(SAMPLE_RATE)?;
      let end = s.span.end()?.units_ceil(SAMPLE_RATE)?;
      tracks.insert(s.id.clone(), TrackWave::new(first, end, limit));
    }
  }
  let mut n = 0;
  while n < count {
    if closed
      .try_recv()
      .is_err_and(|e| e == mpsc::TryRecvError::Disconnected)
    {
      return Ok(Analysis::default());
    }
    let end = count.min(n.saturating_add(u64::from(SAMPLE_RATE)));
    mixer.render_tapped(n..end, |tap, at, data| match tap {
      Tap::Placement(id) => {
        if let Some(track) = tracks.get_mut(id) {
          track.include(at, data);
        }
      }
      Tap::BeforeClamp => mix.include(at, data),
      Tap::Output => {}
    })?;
    n = end;
    progress.store(
      (u128::from(n) * 100 / u128::from(count)) as u8,
      Ordering::Relaxed,
    );
  }
  Ok(Analysis { mix, tracks })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn keep_channel_peaks_when_the_wave_budget_is_exhausted() {
    let mut silent = TrackWave::new(31, 100, 0);
    silent.include(31, &[[1.2, -0.3], [-0.2, 0.7]]);
    assert_eq!(silent.peak, [1.2, 0.7]);
    assert!(silent.data.is_empty());
    let mut clip = TrackWave::new(100, 105, 2);
    clip.include(100, &[[0., 0.], [0.1, -0.4], [0.6, 0.2]]);
    clip.include(103, &[[0., 0.3], [-0.7, 0.1]]);
    assert_eq!(clip.data, vec![0.6, 0.7]);
  }

  #[test]
  fn pack_touching_cues_without_moving_the_long_score() {
    let lanes = Lanes::build(
      [(3, 1), (0, 9), (1, 2), (0, 1), (3, 5), (4, 1)]
        .into_iter()
        .map(|(start, duration)| review_core::Span {
          start: Time::seconds(start),
          duration: Time::seconds(duration),
        }),
    );
    assert_eq!(lanes.rows, [vec![1], vec![3, 2, 0, 5], vec![4]]);
    assert_eq!(lanes.position(0), 1);
    assert_eq!(lanes.position(4), 2);
  }
}
