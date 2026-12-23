//! The source file owns its calibration and frame clock. Neither is
//! affected by the direction chosen in a review window or an edit.
mod index;
mod telemetry;
use anyhow::{Context, Result};
use review_core::Time;
use review_render::Capture;
use std::{fs::File, path::Path};

pub(crate) struct Recording {
  file: File,
  index: index::Index,
  first: Capture,
}

impl Recording {
  pub fn open(path: &Path, duration: Time) -> Result<Self> {
    let file = File::open(path)?;
    let index = index::Index::open(&file, duration)?;
    let packet = index.packet(&file, Time::ZERO)?;
    let [rear, front] = telemetry::optics(&packet)?;
    let initial = telemetry::attitude(&packet).context("missing initial OSV orientation")?;
    let first = Capture {
      rear,
      front,
      initial,
      current: initial,
    };
    Ok(Self { file, index, first })
  }
  pub fn frame_duration(&self) -> Time {
    self.index.step
  }
  pub fn capture(&self, pts: Time) -> Result<Capture> {
    if pts == Time::ZERO {
      return Ok(self.first);
    }
    let data = self.index.packet(&self.file, pts)?;
    Ok(Capture {
      current: telemetry::attitude(&data).context("missing OSV frame orientation")?,
      ..self.first
    })
  }
}

#[cfg(test)]
mod tests;
