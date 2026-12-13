use crate::{media::AudioBuffer, timing::Timeline};
use std::ops::Range;

// At most 32 KiB per finished clip. A short clip keeps one bin per millisecond.
const MAX_BINS: u64 = 8192;

#[derive(Clone, Copy, Default)]
pub(super) struct Level {
  pub peak: u16,
  pub rms: u16,
}

#[derive(Clone, Default)]
struct Bucket {
  peak: u16,
  sum_squared: f64,
  count: u64,
}

impl Bucket {
  fn add(&mut self, frame: &[i16]) {
    for &value in frame {
      self.peak = self.peak.max(value.unsigned_abs());
      self.sum_squared += f64::from(value).powi(2);
    }
    self.count += frame.len() as u64;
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
    for (i, frame) in buffer.samples.chunks_exact(buffer.channels).enumerate() {
      // Absorb floating point noise for exact millisecond boundaries.
      let position = origin + i as f64 * step + 1e-8;
      if position < 0. {
        continue;
      }
      let Some(bucket) = self.bins.get_mut(position as usize) else {
        break;
      };
      bucket.add(frame);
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
    (0..width).map(move |i| {
      let (left, right) = (edge(i), edge(i + 1));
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
    })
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
