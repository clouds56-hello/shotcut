//! On-demand observations on the source clock. Track people independently
//! of the mount and distinguish a skier's path from the camera's motion.
#[cfg(target_os = "macos")]
use crate::native::failure;
use anyhow::Result;
use review_core::{Size, Time};
use review_render::Pixels;
mod analysis;
pub use analysis::analyze_panorama;
mod reconnect;
pub use reconnect::reconnect_panorama;
mod associate;
mod director;
mod framing;
mod recovery;
#[cfg(test)]
mod tests;
mod travel;

fn delta(from: f64, to: f64) -> f64 {
  (to - from + 180.).rem_euclid(360.) - 180.
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Body {
  x: f32,
  y: f32,
  width: f32,
  height: f32,
  score: f32,
}
#[cfg(target_os = "macos")]
unsafe extern "C" {
  fn rv_detect_people(
    bytes: *const u8,
    width: i32,
    height: i32,
    detail: i32,
    out: *mut Body,
    capacity: i32,
    error: *mut u8,
  ) -> i32;
}

#[derive(Clone, Copy, Debug)]
struct Detection {
  pub yaw: f64,
  pub pitch: f64,
  pub width: f64,
  pub height: f64,
  pub score: f64,
  pub color: [u8; 3],
}
#[derive(Debug)]
struct Observation {
  pub at: Time,
  pub heading: f64,
  pub people: Vec<Detection>,
}

const SIZE: Size = Size {
  width: 1152,
  height: 648,
};
const PITCH: f64 = -13.;
const FOV: f64 = 105.;

#[cfg_attr(windows, allow(dead_code))] // The native detector reads the selected gate.
enum Scan {
  Sector { detailed: bool },
  Close { pitch: f64, fov: f64 },
}

#[cfg(any(target_os = "macos", test))]
fn ray(x: f64, y: f64, pitch: f64, fov: f64) -> [f64; 2] {
  // Both detection gates have the same aspect ratio.
  let f = 2. * (fov.to_radians() / 2.).tan();
  let right = (x - 0.5) * f;
  let down = (y - 0.5) * f * SIZE.height as f64 / SIZE.width as f64;
  let (s, c) = pitch.to_radians().sin_cos();
  let forward = c + s * down;
  [
    right.atan2(forward).to_degrees(),
    (s - c * down).atan2(right.hypot(forward)).to_degrees(),
  ]
}

#[cfg(target_os = "macos")]
fn garment(pixels: &Pixels, b: Body) -> [u8; 3] {
  let mut samples = vec![];
  for i in -3..=3 {
    for j in -4..=1 {
      let x = ((b.x + b.width * i as f32 / 13.) * pixels.size.width as f32) as u32;
      let y = ((b.y + b.height * j as f32 / 18.) * pixels.size.height as f32) as u32;
      let p = pixels.pixel(x.min(pixels.size.width - 1), y.min(pixels.size.height - 1));
      samples.push([p[0], p[1], p[2]]);
    }
  }
  std::array::from_fn(|i| {
    samples.sort_unstable_by_key(|p| p[i]);
    samples[samples.len() / 2][i]
  })
}

#[cfg(windows)]
fn detect(_: &Pixels, _: f64, _: Scan) -> Result<Vec<Detection>> {
  anyhow::bail!("New panorama person detections require Apple Vision")
}

#[cfg(target_os = "macos")]
fn detect(pixels: &Pixels, heading: f64, scan: Scan) -> Result<Vec<Detection>> {
  let (size, pitch, fov, detail) = match scan {
    Scan::Sector { detailed } => (SIZE, PITCH, FOV, i32::from(detailed)),
    Scan::Close { pitch, fov } => (recovery::SIZE, pitch, fov, -1),
  };
  let ray = |x, y| ray(x, y, pitch, fov);
  let mut bodies = [Body::default(); 64];
  let mut error = [0; 512];
  anyhow::ensure!(
    pixels.size == size && pixels.rgba.len() == (size.width * size.height * 4) as usize,
    "invalid tracking image"
  );
  // SAFETY: The pixel buffer covers the specified gate. The output and
  // message have fixed capacities and live for the synchronous call.
  let n = unsafe {
    rv_detect_people(
      pixels.rgba.as_ptr(),
      size.width as i32,
      size.height as i32,
      detail,
      bodies.as_mut_ptr(),
      bodies.len() as i32,
      error.as_mut_ptr(),
    )
  };
  if n < 0 {
    return Err(failure(&error));
  }
  let bounds = &mut bodies[..n as usize];
  bounds.sort_by(|a, b| b.score.total_cmp(&a.score));
  let mut out = Vec::<Detection>::new();
  for b in bounds {
    let (x, y, w, h) = (b.x as f64, b.y as f64, b.width as f64, b.height as f64);
    if !(0.0..=1.).contains(&x)
      || !(0.0..=1.).contains(&y)
      || !(0.01..=1.).contains(&h)
      || !(0.001..=1.).contains(&w)
      || !b.score.is_finite()
    {
      continue;
    }
    let [offset, pitch] = ray(x, y);
    let yaw = heading + offset;
    let width = ray(x + 0.5 * w, y)[0] - ray(x - 0.5 * w, y)[0];
    let height = ray(x, y - 0.5 * h)[1] - ray(x, y + 0.5 * h)[1];
    if out.iter().any(|d| {
      (d.yaw - yaw).abs() < (d.width + width) * 0.33
        && (d.pitch - pitch).abs() < (d.height + height) * 0.28
    }) {
      continue;
    }
    out.push(Detection {
      yaw,
      pitch,
      width,
      height,
      score: b.score as f64,
      color: garment(pixels, *b),
    });
  }
  Ok(out)
}
