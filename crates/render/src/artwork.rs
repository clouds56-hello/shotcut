//! Measure a thumbnail before its alpha channel is flattened onto a
//! checkerboard. The rectangle includes every nontransparent sample.
use crate::{Gpu, Rendered, Renderer, measure::Meter};
use anyhow::{Result, ensure};
use review_core::Size;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AlphaBounds {
  Empty,
  /// Half-open pixel coordinates on the sampled surface.
  Rect {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
  },
}

pub(super) fn meter() -> Meter<AlphaBounds> {
  Meter::new(
    "Artwork bounds",
    || wgpu::include_wgsl!("artwork.wgsl"),
    16,
    |size, bytes| {
      let Size { width, height } = size;
      let [west, north, right, bottom] = bytemuck::pod_read_unaligned::<[u32; 4]>(bytes);
      if [west, north, right, bottom] == [0; 4] {
        return Ok(AlphaBounds::Empty);
      }
      ensure!(
        west <= width && north <= height && right <= width && bottom <= height,
        "invalid artwork coordinates"
      );
      let left = width - west;
      let top = height - north;
      ensure!(left < right && top < bottom, "invalid artwork size");
      Ok(AlphaBounds::Rect {
        left,
        top,
        right,
        bottom,
      })
    },
  )
}

impl Renderer {
  /// Present the very same surface while its four edge values transfer.
  /// An unavailable measurement leaves the full picture usable.
  pub fn alpha_bounds_during<T>(
    &mut self,
    frame: &Rendered,
    present: impl FnOnce(&Gpu) -> T,
  ) -> (T, Result<AlphaBounds>) {
    self.artwork.measure(&self.gpu, frame, present)
  }
}
