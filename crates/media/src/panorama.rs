//! The source file owns the calibration, attitude and frame clock. A
//! filtered heading belongs to a source time regardless of the playback order.
mod index;
mod readout;
mod telemetry;
use anyhow::{Context, Result};
use review_core::Time;
use review_render::{Capture, HeadingFilter};
use review_storage::OpenFile;
use std::sync::Mutex;

#[derive(Clone, Copy)]
struct Pose {
  frame: usize,
  orientation: [f32; 4],
}

pub(crate) struct Recording {
  file: OpenFile,
  index: index::Index,
  first: Capture,
  motion_start: Option<u64>,
  filter: HeadingFilter,
  // A small ring shared by readers of this recording. An ordinary
  // playback step needs only one new packet, even across a vertical turn.
  poses: Mutex<Vec<Option<Pose>>>,
}

impl Recording {
  #[cfg(test)]
  pub fn open(path: &std::path::Path, duration: Time) -> Result<Self> {
    let (member, stamp) = review_storage::Member::resolve(path)?;
    Self::from_file(member.open_blocking(stamp)?, duration)
  }

  pub fn from_file(file: OpenFile, duration: Time) -> Result<Self> {
    let index = index::Index::open(&file, duration)?;
    let packet = index.packet(&file, 0)?;
    let [rear, front] = telemetry::optics(&packet)?;
    let initial = telemetry::attitude(&packet).context("missing initial OSV orientation")?;
    let filter = HeadingFilter::new(index.step);
    let poses = Mutex::new(vec![None; 2 * filter.radius() + 1]);
    let first = Capture {
      rear,
      front,
      initial,
      current: initial,
      level_offset: 0.,
    };
    Ok(Self {
      file,
      index,
      first,
      motion_start: telemetry::motion_time(&packet).ok(),
      filter,
      poses,
    })
  }
  pub fn frame_duration(&self) -> Time {
    self.index.step
  }
  pub fn capture(&self, pts: Time) -> Result<Capture> {
    let center = self.index.frame(pts)?;
    let mut slots = self.poses.lock().unwrap_or_else(|e| e.into_inner());
    let mut read = |frame: usize| -> Result<[f32; 4]> {
      if frame == 0 {
        return Ok(self.first.initial);
      }
      let index = frame % slots.len();
      let entry = &mut slots[index];
      if let Some(hit) = entry
        && hit.frame == frame
      {
        return Ok(hit.orientation);
      }
      let data = self.index.packet(&self.file, frame)?;
      let orientation = telemetry::attitude(&data).context("missing OSV frame orientation")?;
      *entry = Some(Pose { frame, orientation });
      Ok(orientation)
    };
    let current = read(center)?;
    let level_offset = self.filter.correction(current, |offset| {
      read(center.checked_add_signed(offset)?).ok()
    })?;
    Ok(Capture {
      current,
      level_offset,
      ..self.first
    })
  }
}

#[cfg(test)]
mod tests;
