//! Meter only audio which passed the playback cursor. The queued samples
//! can be more than half a second ahead of the displayed picture.
use review_media::SAMPLE_RATE;
use std::collections::VecDeque;

const WINDOW: u64 = SAMPLE_RATE as u64 * 80 / 1000;

pub(super) struct Meter {
  first: u64,
  data: VecDeque<[f32; 2]>,
}

impl Meter {
  pub fn new(origin: u64) -> Self {
    Self {
      first: origin,
      data: VecDeque::with_capacity((super::DEVICE_AHEAD + super::buffer::BLOCK + WINDOW) as usize),
    }
  }

  pub fn push(&mut self, at: u64, data: &[[f32; 2]]) {
    debug_assert_eq!(at, self.first + self.data.len() as u64);
    self.data.extend(data);
  }

  pub fn at(&mut self, end: u64) -> [f32; 2] {
    let mut peaks = [0f32; 2];
    let played = (end.saturating_sub(self.first) as usize).min(self.data.len());
    let remove = played.saturating_sub(WINDOW as usize);
    self.first += remove as u64;
    self.data.drain(..remove);
    for [l, r] in self.data.iter().take(played - remove) {
      peaks[0] = peaks[0].max(l.abs());
      peaks[1] = peaks[1].max(r.abs());
    }
    peaks
  }
}

#[test]
fn excludes_pending_audio_and_expires_earlier_peaks_on_the_playback_clock() {
  let mut m = Meter::new(81000);
  m.push(81000, &[[0.; 2]; 32]);
  m.push(81032, &[[-1.25, 0.2]]);
  m.push(81033, &[[0., -0.9]; 4096]);
  assert_eq!(m.at(81032), [0., 0.]);
  assert_eq!(m.at(81033), [1.25, 0.2]);
  assert_eq!(m.at(81032 + WINDOW), [1.25, 0.9]);
  assert_eq!(m.at(81033 + WINDOW), [0., 0.9]);
  m.push(85129, &[[0.1, 0.4]]);
  assert_eq!(m.at(85130), [0.1, 0.9]);
}
