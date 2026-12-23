//! Sample the body attitude at sensor row times. Use the packet clock,
//! never a nominal IMU rate or a frame count accumulated during playback.
use super::{Recording, telemetry};
use anyhow::{Result, ensure};
use review_core::{PanoramaReadout, Time};
use review_render::RowOrientations;

fn interpolate(samples: &[[f32; 4]], at: f64) -> [f32; 4] {
  let i = at.floor() as usize;
  let a = samples[i];
  let b = samples[(i + 1).min(samples.len() - 1)];
  let t = at.fract() as f32;
  // Opposite signs represent the same pose. Take the short arc between
  // adjacent high-rate samples even when the recorder changes sign.
  let dot: f32 = a.iter().zip(b).map(|(a, b)| a * b).sum();
  let mixed: [f32; 4] = std::array::from_fn(|k| a[k] * (1. - t) + b[k] * t * dot.signum());
  let norm = mixed.iter().map(|x| x * x).sum::<f32>().sqrt();
  mixed.map(|x| x / norm)
}

fn rows(
  samples: &[[f32; 4]],
  sample_us: f64,
  start_us: f64,
  timing: PanoramaReadout,
) -> Result<RowOrientations> {
  ensure!(
    samples.len() >= 2 && sample_us > 0. && sample_us.is_finite(),
    "invalid OSV motion cadence"
  );
  let mut out = RowOrientations::default();
  let last = (out.len() - 1) as f64;
  for (i, q) in out.iter_mut().enumerate() {
    let time = timing.first_row_ms + (timing.last_row_ms - timing.first_row_ms) * i as f64 / last;
    let x = (time * 1000. - start_us) / sample_us;
    // Packet boundaries may leave less than one interval on either edge.
    ensure!(
      (-1.0..=samples.len() as f64).contains(&x),
      "sensor row time outside OSV motion coverage"
    );
    *q = interpolate(samples, x.clamp(0., (samples.len() - 1) as f64));
  }
  Ok(out)
}

impl Recording {
  pub(crate) fn readout(&self, pts: Time, timing: PanoramaReadout) -> Result<RowOrientations> {
    let base = self
      .motion_start
      .ok_or_else(|| anyhow::anyhow!("missing initial OSV motion clock"))?;
    let frame = self.index.frame(pts)?;
    let data = self.index.packet(&self.file, frame)?;
    let start = telemetry::motion_time(&data)?;
    let rotations = telemetry::motion(&data)?;
    // Each packet reports the first sample's time in microseconds.
    let sample_us = if frame + 1 < self.index.count() {
      let next = telemetry::motion_time(&self.index.packet(&self.file, frame + 1)?)?;
      next.saturating_sub(start) as f64 / rotations.len() as f64
    } else {
      ensure!(
        frame > 0,
        "a single OSV packet has no measured motion cadence"
      );
      let prev = self.index.packet(&self.file, frame - 1)?;
      start.saturating_sub(telemetry::motion_time(&prev)?) as f64
        / telemetry::motion(&prev)?.len() as f64
    };
    // Differences in packet length account for one fractional sample at
    // each end. A discontinuous clock must not silently compress a scan.
    let period_us = self.frame_duration().as_seconds() * 1e6;
    ensure!(
      (rotations.len() as f64 * sample_us - period_us).abs() <= 2. * sample_us,
      "OSV motion cadence disagrees with video"
    );
    let offset = (i128::from(start) - i128::from(base)) as f64 - pts.as_seconds() * 1e6;
    rows(&rotations, sample_us, offset, timing)
  }
}
