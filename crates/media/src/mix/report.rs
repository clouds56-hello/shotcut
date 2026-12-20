//! Measure only requested samples. Peaks before clamping expose overloads
//! even if the delivered mix never exceeds full scale.
use super::*;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Serialize)]
pub struct LevelsReport {
  pub samples: u64,
  pub peak: [f32; 2],
  pub rms: [f64; 2],
  pub over: [u64; 2],
}

#[derive(Debug, PartialEq, Serialize)]
pub struct MixReport {
  pub sample_rate: u32,
  pub first: u64,
  pub end: u64,
  pub placements: BTreeMap<Id, LevelsReport>,
  pub before_clamp: LevelsReport,
  pub output: LevelsReport,
}

#[derive(Default)]
struct Measure {
  frames: u64,
  peak: [f32; 2],
  power: [f64; 2],
  over: [u64; 2],
}

impl Measure {
  fn add(&mut self, data: &[[f32; 2]]) {
    self.frames += data.len() as u64;
    for frame in data {
      for (channel, v) in frame.iter().copied().enumerate() {
        let level = v.abs();
        self.peak[channel] = self.peak[channel].max(level);
        self.power[channel] += f64::from(v) * f64::from(v);
        self.over[channel] += u64::from(level > 1.);
      }
    }
  }

  fn report(self) -> LevelsReport {
    LevelsReport {
      samples: self.frames,
      peak: self.peak,
      rms: self.power.map(|p| (p / self.frames.max(1) as f64).sqrt()),
      over: self.over,
    }
  }
}

impl Mixer {
  pub fn measure(&mut self, range: Range<u64>) -> Result<MixReport> {
    ensure!(
      range.start < range.end,
      "no audio samples in requested range"
    );
    let mut tracks = BTreeMap::<Id, Measure>::new();
    let mut before = Measure::default();
    let mut output = Measure::default();
    let mut n = range.start;
    while n < range.end {
      let end = range.end.min(n.saturating_add(u64::from(SAMPLE_RATE)));
      self.render_tapped(n..end, |tap, _, data| {
        let meter = match tap {
          Tap::Placement(id) => tracks.entry(id.clone()).or_default(),
          Tap::BeforeClamp => &mut before,
          Tap::Output => &mut output,
        };
        meter.add(data);
      })?;
      n = end;
    }
    Ok(MixReport {
      sample_rate: SAMPLE_RATE,
      first: range.start,
      end: range.end,
      placements: tracks
        .into_iter()
        .map(|(id, meter)| (id, meter.report()))
        .collect(),
      before_clamp: before.report(),
      output: output.report(),
    })
  }
}
