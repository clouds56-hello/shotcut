//! An optional reduction of the same linear surface used for presentation.
//! The CPU receives 4 KiB of counters irrespective of the picture size.
use crate::{Gpu, Rendered, Renderer, measure::Meter};
use anyhow::{Result, ensure};
use review_core::Size;
use serde::Serialize;

const COUNTERS: u64 = 4 * 256 + 9;
const BYTES: u64 = COUNTERS * 4;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Histogram {
  pub red: Vec<u32>,
  pub green: Vec<u32>,
  pub blue: Vec<u32>,
  pub luma: Vec<u32>,
}

/// Count the union as well as individual channels. A pixel can exceed
/// white in red and fall below black in blue at the same time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Excursions {
  pub pixels: u32,
  pub rgb: [u32; 3],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ColorReport {
  pub size: Size,
  pub samples: u32,
  pub transparent: u32,
  pub below: Excursions,
  pub above: Excursions,
  pub histogram: Histogram,
}

impl ColorReport {
  fn parse(size: Size, bytes: &[u8]) -> Result<Self> {
    let counts: &[u32] = bytemuck::cast_slice(bytes);
    ensure!(
      counts.len() == COUNTERS as usize,
      "invalid scope buffer length"
    );
    let samples = size.width * size.height;
    for channel in counts[..1024].as_chunks::<256>().0 {
      ensure!(
        channel.iter().copied().map(u64::from).sum::<u64>() == u64::from(samples),
        "incomplete color histogram"
      );
    }
    let excursions = |i: usize| Excursions {
      pixels: counts[i],
      rgb: [counts[i + 1], counts[i + 2], counts[i + 3]],
    };
    Ok(Self {
      size,
      samples,
      transparent: counts[1032],
      below: excursions(1024),
      above: excursions(1028),
      histogram: Histogram {
        red: counts[0..256].to_vec(),
        green: counts[256..512].to_vec(),
        blue: counts[512..768].to_vec(),
        luma: counts[768..1024].to_vec(),
      },
    })
  }
}
pub(super) fn meter() -> Meter<ColorReport> {
  Meter::new(
    "SDR histogram",
    || wgpu::include_wgsl!("scopes.wgsl"),
    BYTES,
    ColorReport::parse,
  )
}

impl Renderer {
  /// Enqueue before presentation, then collect the report once the display
  /// submission has completed. A failed meter cannot take the picture down.
  pub fn measure_during<T>(
    &mut self,
    frame: &Rendered,
    present: impl FnOnce(&Gpu) -> T,
  ) -> (T, Result<ColorReport>) {
    self.meter.measure(&self.gpu, frame, present)
  }

  pub fn measure_color(&mut self, frame: &Rendered) -> Result<ColorReport> {
    self.measure_during(frame, |_| ()).1
  }
}
