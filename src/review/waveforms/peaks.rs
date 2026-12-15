use crate::{media::AudioBuffer, timing::Timeline};
use std::ops::Range;

// At most 32 KiB per finished clip. A short clip keeps one bin per millisecond.
pub(super) const MAX_BINS: u64 = 8192;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Level {
  pub peak: u16,
  pub rms: u16,
}

impl Level {
  pub(super) fn scaled(self, gain: f64) -> Self {
    let scale = |n: u16| (f64::from(n) * gain).round() as u16;
    Self {
      peak: scale(self.peak),
      rms: scale(self.rms),
    }
  }
}

#[derive(Clone, Default)]
struct Bucket {
  peak: u16,
  sum_squared: f64,
  count: u64,
}

impl Bucket {
  fn add(&mut self, samples: &[i16]) {
    // Duration is bounded by one decoder buffer. Sum integers in the
    // inner loop, then account for the whole run in one operation.
    let mut energy = 0u64;
    let mut peak = self.peak;
    for &value in samples {
      let magnitude = value.unsigned_abs();
      peak = peak.max(magnitude);
      let sample = u64::from(magnitude);
      energy += sample * sample;
    }
    self.peak = peak;
    self.sum_squared += energy as f64;
    self.count += samples.len() as u64;
  }

  fn level(self) -> Level {
    Level {
      peak: self.peak,
      rms: (self.sum_squared / self.count.max(1) as f64).sqrt().round() as u16,
    }
  }
}

pub(in crate::review) struct Builder {
  source: Range<u64>,
  bins: Vec<Bucket>,
}

impl Builder {
  pub fn new(source: Range<u64>) -> Self {
    let count = (source.end - source.start).min(MAX_BINS);
    Self {
      source,
      bins: vec![Bucket::default(); count as usize],
    }
  }

  pub fn push(&mut self, buffer: AudioBuffer<'_>) {
    if buffer.channels == 0
      || !buffer.sample_rate.is_finite()
      || buffer.sample_rate <= 0.
      || !buffer.start_seconds.is_finite()
    {
      return;
    }
    // Every buffer carries its own presentation time. Counting samples from
    // zero would shift delayed tracks, edit gaps and seeks into long files.
    let bins_per_ms = self.bins.len() as f64 / (self.source.end - self.source.start) as f64;
    let origin = (buffer.start_seconds * 1000. - self.source.start as f64) * bins_per_ms;
    let step = 1000. * bins_per_ms / buffer.sample_rate;
    // A 48 kHz stereo stream may put hundreds of samples in the same
    // bucket. Compute its next boundary once, keeping frames together.
    let origin = origin + 1e-8;
    let count = buffer.samples.len() / buffer.channels;
    let mut i = ((-origin / step).ceil() as usize).min(count);
    while i < count {
      let bin = (origin + i as f64 * step) as usize;
      let Some(bucket) = self.bins.get_mut(bin) else {
        break;
      };
      let past = (((bin as f64 + 1. - origin) / step).ceil() as usize).clamp(i + 1, count);
      bucket.add(&buffer.samples[i * buffer.channels..past * buffer.channels]);
      i = past;
    }
  }

  pub fn finish(self) -> Peaks {
    let levels: Box<[_]> = self.bins.into_iter().map(Bucket::level).collect();
    let silent = levels.iter().all(|level| level.peak == 0);
    Peaks {
      source: self.source,
      levels,
      silent,
    }
  }
}

pub(in crate::review) struct Peaks {
  source: Range<u64>,
  levels: Box<[Level]>,
  pub silent: bool,
}

impl Peaks {
  pub(super) fn silent_in(&self, range: Range<u64>) -> bool {
    if self.silent || self.source == range {
      return self.silent;
    }
    let left = self.source_bin(range.start as f64).floor() as usize;
    let right = self.source_bin(range.end as f64).ceil() as usize;
    self.levels[left..right].iter().all(|level| level.peak == 0)
  }

  pub(super) fn columns<'a>(
    &'a self,
    visible: Range<u64>,
    width: usize,
    timing: Option<&'a (Timeline, usize)>,
  ) -> impl Iterator<Item = Level> + 'a {
    let bins_per_ms = self.levels.len() as f64 / (self.source.end - self.source.start) as f64;
    let offset = (visible.start as i128 - self.source.start as i128) as f64 * bins_per_ms;
    let scale = (visible.end - visible.start) as f64 * bins_per_ms / width.max(1) as f64;
    // A retimed column spans the source interval between two *output*
    // edges. A freeze has no moving samples, so it contributes silence.
    let edge = move |i: usize| {
      let bin = if let Some((timeline, row)) = timing {
        let t =
          visible.start as f64 + (visible.end - visible.start) as f64 * i as f64 / width as f64;
        let source_ms = timeline.source_at(*row, t).unwrap_or_default();
        (source_ms - self.source.start as f64) * bins_per_ms
      } else {
        offset + scale * i as f64
      };
      bin.clamp(0., self.levels.len() as f64)
    };
    (0..width).map(move |i| self.level(edge(i), edge(i + 1)))
  }

  fn source_bin(&self, time: f64) -> f64 {
    ((time - self.source.start as f64) * self.levels.len() as f64
      / (self.source.end - self.source.start) as f64)
      .clamp(0., self.levels.len() as f64)
  }

  pub(super) fn source_level(&self, start: f64, end: f64) -> Level {
    self.level(self.source_bin(start), self.source_bin(end))
  }

  fn level(&self, left: f64, right: f64) -> Level {
    if left >= right {
      return Level::default();
    }
    let start = left.floor() as usize;
    let end = right.ceil() as usize;
    let slice = &self.levels[start..end];
    if let [only] = slice {
      return *only;
    }
    // Preserve transients when many bins map to one display column.
    let mut peak = 0;
    let mut energy = 0u64;
    for level in slice {
      peak = peak.max(level.peak);
      energy += u64::from(level.rms).pow(2);
    }
    Level {
      peak,
      rms: (energy as f64 / slice.len().max(1) as f64).sqrt() as u16,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn buffer(start_seconds: f64, samples: &[i16]) -> AudioBuffer<'_> {
    AudioBuffer {
      start_seconds,
      sample_rate: 1000.,
      channels: 2,
      samples,
    }
  }

  #[test]
  fn batched_pcm_matches_per_frame_binning_across_rates_and_partial_buffers() {
    let samples: Vec<i16> = (0..9011).map(|i| (i * 701) as i16).collect();
    for rate in [44100., 48000., 96000.] {
      for channels in [1, 2, 6] {
        for offset in [-0.011, 0., 0.000913] {
          let source = 1_025_567..1_025_634;
          let start = source.start as f64 / 1000. + offset;
          let mut grouped = Builder::new(source.clone());
          let mut reference = Builder::new(source.clone());
          grouped.push(AudioBuffer {
            start_seconds: start,
            sample_rate: rate,
            channels,
            samples: &samples,
          });
          let origin = start * 1000. - source.start as f64;
          for (i, frame) in samples.chunks_exact(channels).enumerate() {
            let bin = origin + i as f64 * (1000. / rate) + 1e-8;
            if bin >= 0.
              && let Some(bucket) = reference.bins.get_mut(bin as usize)
            {
              bucket.add(frame);
            }
          }
          assert_eq!(grouped.finish().levels, reference.finish().levels);
        }
      }
    }
  }

  #[test]
  fn source_pts_keep_gaps_and_exclude_preroll_and_the_out_point() {
    let mut builder = Builder::new(1000..1010);
    builder.push(buffer(0.999, &[9, 9, 8, 0, 0, 7]));
    builder.push(buffer(1.008, &[5, 0, 0, 6, 10, 10]));
    let data = builder.finish();
    let peaks = |range, width| {
      data
        .columns(range, width, None)
        .map(|c| c.peak)
        .collect::<Vec<_>>()
    };
    assert_eq!(peaks(1000..1010, 10), [8, 7, 0, 0, 0, 0, 0, 0, 5, 6]);
    assert_eq!(peaks(1006..1010, 4), [0, 0, 5, 6]);
    assert_eq!(peaks(999..1001, 2), [0, 8]);
    assert_eq!(peaks(1009..1011, 2), [6, 0]);
  }

  #[test]
  fn retimed_columns_follow_output_time_and_mute_held_frames() {
    use crate::timing::{Speed, SpeedKey, Transition};
    let mut builder = Builder::new(1000..1006);
    builder.push(buffer(1., &[1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6]));
    let speed = Speed {
      rate: 2.,
      keyframes: vec![SpeedKey {
        source_ms: 1002,
        rate: 1.,
        hold_ms: 2,
      }],
    };
    let timing = Timeline::new([(1000..1006, speed, Transition::default())]).unwrap();
    let data = builder.finish();
    let peaks = data
      .columns(0..5, 5, Some(&(timing, 0)))
      .map(|level| level.peak)
      .collect::<Vec<_>>();
    assert_eq!(peaks, [2, 0, 0, 4, 6]);
  }

  #[test]
  fn opposite_channels_do_not_cancel_and_the_negative_limit_is_valid() {
    let mut builder = Builder::new(0..2);
    builder.push(buffer(0., &[20_000, -20_000, 0, i16::MIN]));
    let data = builder.finish();
    assert_eq!(data.columns(0..2, 2, None).next().unwrap().rms, 20_000);
    assert_eq!(data.columns(0..2, 1, None).next().unwrap().peak, 32_768);
  }

  #[test]
  fn long_sources_have_bounded_storage_and_keep_brief_peaks_at_fit_zoom() {
    let mut builder = Builder::new(120_000..3_720_000);
    builder.push(buffer(1021., &[0, 32_000]));
    let data = builder.finish();
    assert_eq!(data.levels.len(), MAX_BINS as usize);
    assert_eq!(
      data
        .columns(120_000..3_720_000, 4, None)
        .map(|c| c.peak)
        .collect::<Vec<_>>(),
      [0, 32_000, 0, 0]
    );
  }

  #[test]
  fn digital_silence_and_incomplete_frames_are_safe() {
    let mut builder = Builder::new(0..2);
    builder.push(buffer(0., &[0, 0, 40]));
    assert!(builder.finish().silent);
  }
}
