use super::*;

/// Per-channel sample peaks. The first two taps are post-fader. Main is the
/// quantized WAV output, with a separate tap ahead of the limiter.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Peaks {
  pub a1: Stereo,
  pub a2: Stereo,
  pub main: Stereo,
  pub before_limiter: Stereo,
}

impl Peaks {
  pub fn include(&mut self, other: Self) {
    for (out, pair) in [
      (&mut self.a1, other.a1),
      (&mut self.a2, other.a2),
      (&mut self.main, other.main),
      (&mut self.before_limiter, other.before_limiter),
    ] {
      for ch in 0..2 {
        out[ch] = out[ch].max(pair[ch]);
      }
    }
  }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum MeterPreview {
  Clip(usize, ClipAudio),
  MusicFades(Region),
}

/// Raw audio near the playhead, after transition weighting and before shot gain.
/// A fader drag can be auditioned visually without restarting the decoders.
pub(crate) struct MeterWindow {
  pub range: Range<u64>,
  blocks: Vec<Inputs>,
  music: Option<Music>,
}

impl MeterWindow {
  pub const MAX_MS: u64 = 6_000;
  pub const PEAK_MS: u64 = 80;

  pub fn decode(mut plan: Plan, range: Range<u64>, cancel: &AtomicBool) -> Result<Self, String> {
    validate(&plan, &range)?;
    if range.end - range.start > Self::MAX_MS {
      return Err("Meter interval is too long.".into());
    }
    check(cancel)?;
    // Also buffer the song at zero so the first movement off the floor works.
    if let Some(m) = &mut plan.music {
      m.level = 100;
    }
    let mut mixer = Mixer::new(&plan, &range, cancel)?;
    let mut blocks = Vec::with_capacity((range.end - range.start) as usize);
    for time in range.clone() {
      check(cancel)?;
      blocks.push(mixer.block(time, cancel)?);
    }
    drop(mixer);
    Ok(Self {
      range,
      blocks,
      music: plan.music,
    })
  }

  /// End the sample window at the displayed millisecond, never at a future cut.
  pub fn read(
    &self,
    at: u64,
    settings: TrackMix,
    level: u8,
    preview: Option<MeterPreview>,
  ) -> Option<Peaks> {
    let start = (at + 1).saturating_sub(Self::PEAK_MS);
    if start < self.range.start || at >= self.range.end {
      return None;
    }
    let mut bus = Bus::new(settings, self.music.as_ref(), level);
    match preview {
      Some(MeterPreview::Clip(row, audio)) => bus.preview = Some((row, audio)),
      Some(MeterPreview::MusicFades(fades)) => {
        if let Some((region, _)) = &mut bus.music {
          // Only the multipliers can change over a decoded A2 window.
          if region.source_in_ms != fades.source_in_ms
            || region.source_out_ms != fades.source_out_ms
            || region.tape_in_ms != fades.tape_in_ms
            || region.tape_out_ms != fades.tape_out_ms
          {
            return None;
          }
          *region = fades;
        }
      }
      None => (),
    }
    let mut peaks = Peaks::default();
    for t in start..=at {
      let block = &self.blocks[(t - self.range.start) as usize];
      bus.samples(block, t, |index, a1, a2, raw, output| {
        let ch = index % 2;
        peaks.a1[ch] = peaks.a1[ch].max(a1.abs());
        peaks.a2[ch] = peaks.a2[ch].max(a2.abs());
        peaks.before_limiter[ch] = peaks.before_limiter[ch].max(raw.abs());
        peaks.main[ch] = peaks.main[ch].max(f32::from(output).abs() / f32::from(i16::MAX));
      });
    }
    Some(peaks)
  }
}
