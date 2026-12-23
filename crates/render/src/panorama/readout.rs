//! Re-express motion during sensor readout in each eye's optical basis.
//! The taking camera and the hover projection both stay in the same
//! reference frame. A ray is corrected only when looking up its pixel.
use super::{Capture, R, rotation};
use anyhow::Result;
use std::f64::consts::FRAC_1_SQRT_2;

pub(super) const COUNT: usize = 9;
/// Body-to-world quaternions at evenly spaced rows, including both edges.
pub type RowOrientations = [[f32; 4]; COUNT];

pub(super) fn encode(out: &mut [[f32; 4]], capture: Capture, rows: &RowOrientations) -> Result<()> {
  let frame = rotation(capture.current)?;
  // Same change of basis as lens(): (forward,right,down) -> (right,forward,up).
  let basis = R::quaternion(FRAC_1_SQRT_2, FRAC_1_SQRT_2, 0., 0.);
  for (dest, eye) in out
    .as_chunks_mut::<COUNT>()
    .0
    .iter_mut()
    .zip([capture.rear, capture.front])
  {
    let optical = basis.then(&rotation(eye.rotation)?);
    let world = optical.inverse().then(&frame);
    for (slot, &row) in dest.iter_mut().zip(rows) {
      let q = world.then(&rotation(row)?.inverse()).then(&optical);
      // Keep interpolation on one hemisphere of the unit sphere.
      let sign = if q.r < 0. { -1. } else { 1. };
      *slot = [q.i, q.j, q.k, q.r].map(|v| (sign * v) as f32);
    }
  }
  Ok(())
}
