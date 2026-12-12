use crate::media::AudioBuffer;

// Five milliseconds resolves the leading edge of a drum hit. Keep only
// the strongest rise in a short cluster and suppress rises below -40 dBFS.
const BIN_MS: u64 = 5;
const SEPARATION_MS: u64 = 175;
const FLOOR: f64 = i16::MAX as f64 * 0.01;
const RELEASE: f64 = 0.97;

#[derive(Default)]
pub(super) struct Detector {
  bin: Option<u64>,
  first: u64,
  previous: Vec<i16>,
  count: usize,
  energy: f64,
  change: f64,
  level_peak: f64,
  change_peak: f64,
  last_strength: f64,
  hits: Vec<u64>,
}

impl Detector {
  pub fn push(&mut self, buffer: &AudioBuffer<'_>) {
    if buffer.channels == 0
      || buffer.channels > buffer.samples.len()
      || !buffer.sample_rate.is_finite()
      || buffer.sample_rate <= 0.
      || !buffer.start_seconds.is_finite()
    {
      return;
    }
    let bins_per_second = 1000. / BIN_MS as f64;
    let start = buffer.start_seconds * bins_per_second;
    let step = bins_per_second / buffer.sample_rate;
    for (index, frame) in buffer.samples.chunks_exact(buffer.channels).enumerate() {
      // Buffer timestamps account for edits, decoder preroll and missing audio.
      let time = start + index as f64 * step + 1e-7;
      if !(0.0..(u64::MAX / BIN_MS) as f64).contains(&time) {
        continue;
      }
      let bin = time as u64;
      match self.bin {
        Some(last) if bin < last => continue,
        Some(last) if bin > last => {
          self.flush(last);
          if bin > last + 1 {
            // Skip a gap in constant time. Never differentiate across it.
            let decay = RELEASE.powi((bin - last - 1).min(1024) as i32);
            self.level_peak *= decay;
            self.change_peak *= decay;
            self.previous.clear();
          }
        }
        None => self.first = bin,
        _ => {}
      }
      self.bin = Some(bin);
      if self.previous.len() != frame.len() {
        self.previous.clear();
        self.previous.extend_from_slice(frame);
      }
      // Square before combining channels so opposite phases cannot cancel.
      // First differences also catch a snare over an already loud bass note.
      for (&value, last) in frame.iter().zip(&mut self.previous) {
        let sample = f64::from(value);
        self.energy += sample * sample;
        self.change += (sample - f64::from(*last)).powi(2);
        *last = value;
      }
      self.count += frame.len();
    }
  }

  fn flush(&mut self, bin: u64) {
    let level = (self.energy / self.count as f64).sqrt();
    let change = (self.change / self.count as f64).sqrt();
    self.count = 0;
    self.energy = 0.;
    self.change = 0.;

    // Establish a baseline before reporting a rise. Both thresholds follow
    // recent peaks with a release of about 6 dB per 115 ms.
    if bin - self.first >= 5
      && (level > self.level_peak * 1.4 + FLOOR || change > self.change_peak * 1.6 + FLOOR)
    {
      let ms = bin * BIN_MS;
      let strength = (level - self.level_peak).max(change - self.change_peak);
      match self.hits.last_mut() {
        Some(last) if ms - *last < SEPARATION_MS => {
          if strength > self.last_strength {
            *last = ms;
            self.last_strength = strength;
          }
        }
        _ => {
          self.hits.push(ms);
          self.last_strength = strength;
        }
      }
    }
    self.level_peak = level.max(self.level_peak * RELEASE);
    self.change_peak = change.max(self.change_peak * RELEASE);
  }

  pub fn finish(mut self) -> Vec<u64> {
    if let Some(bin) = self.bin {
      self.flush(bin);
    }
    self.hits
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn detect(samples: &[i16], channels: usize, chunk: usize) -> Vec<u64> {
    let mut detector = Detector::default();
    for (i, block) in samples.chunks(chunk * channels).enumerate() {
      detector.push(&AudioBuffer {
        start_seconds: (i * chunk) as f64 / 8000.,
        sample_rate: 8000.,
        channels,
        samples: block,
      });
    }
    detector.finish()
  }

  #[test]
  fn silence_and_steady_tones_are_not_attacks() {
    for hz in [0., 31., 440., 1871.] {
      let samples: Vec<_> = (0..8000)
        .map(|i| (16000. * (std::f64::consts::TAU * hz * i as f64 / 8000.).sin()) as i16)
        .collect();
      assert!(detect(&samples, 1, 113).is_empty());
    }
  }

  #[test]
  fn keeps_strongest_in_cluster_and_handles_antiphase_and_partial_tail() {
    let mut frames = vec![[0i16; 2]; 4401];
    for (at, level) in [(100, 5000), (150, 24000), (335, 17000), (550, 30000)] {
      frames
        .iter_mut()
        .skip(at * 8)
        .take(80)
        .for_each(|frame| *frame = [level, -level]);
    }
    for chunk in [1, 137, 5000] {
      assert_eq!(detect(frames.as_flattened(), 2, chunk), vec![150, 335, 550]);
    }
  }

  #[test]
  fn hears_a_bright_attack_over_a_sustained_bass_note() {
    let samples: Vec<_> = (0..8000)
      .map(|i| {
        let bass = (16000. * (std::f64::consts::TAU * i as f64 / 100.).sin()) as i16;
        if (3200..3360).contains(&i) {
          bass + if i % 2 == 0 { 3000 } else { -3000 }
        } else {
          bass
        }
      })
      .collect();
    assert_eq!(detect(&samples, 1, 311), vec![400]);
  }

  #[test]
  fn timestamps_place_attacks_after_a_gap_without_filling_it() {
    let mut detector = Detector::default();
    let mut samples = [0; 1200];
    samples[800..880].fill(12000);
    for start_seconds in [1.25, 3800.75] {
      detector.push(&AudioBuffer {
        start_seconds,
        sample_rate: 8000.,
        channels: 1,
        samples: &samples,
      });
    }
    assert_eq!(detector.finish(), vec![1350, 3_800_850]);
  }
}
