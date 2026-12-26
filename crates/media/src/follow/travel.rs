//! Estimate the direction of travel from a world-locked downward view.
//! The pole, nearby people and their shadows may move independently.
//! Use the consensus of patches spread across the image.
use review_core::{Camera, Horizon, Panorama, Picture, Projection, Size};
use review_render::{Input, Renderer};

#[cfg(test)]
mod tests;

const SIDE: usize = 192;
const SIZE: Size = Size {
  width: (SIDE * 2) as u32,
  height: (SIDE * 2) as u32,
};
const SEARCH: i32 = 19;
const R: i32 = 4;

#[derive(Clone, Copy, Debug)]
pub(super) struct Motion {
  pub heading: f64,
  pub strength: f64,
}

// Sum of absolute differences. Quit as soon as this offset loses.
fn sad(a: &[u8], b: &[u8], i: usize, j: usize, stop: u32) -> u32 {
  let mut total = 0;
  let n = (R * 2 + 1) as usize;
  for k in 0..n {
    let row = k * SIDE;
    let x = &a[i + row..i + row + n];
    let y = &b[j + row..j + row + n];
    total += x
      .iter()
      .zip(y)
      .map(|(&a, &b)| u32::from(a.abs_diff(b)))
      .sum::<u32>();
    if total >= stop {
      break;
    }
  }
  total
}

// Search every integer displacement. Skipping alternate offsets loses
// low-contrast snow texture. Refine the best match along each axis.
fn flow(a: &[u8], b: &[u8], x: i32, y: i32) -> Option<[f64; 2]> {
  let offset = |x: i32, y: i32| ((y - R) * SIDE as i32 + x - R) as usize;
  let i = offset(x, y);
  let zero = sad(a, b, i, i, u32::MAX);
  if zero < 150 {
    return None;
  }
  let (mut vx, mut vy, mut best) = (0, 0, zero);
  for dy in -SEARCH..=SEARCH {
    for dx in -SEARCH..=SEARCH {
      let cost = sad(a, b, i, offset(x + dx, y + dy), best);
      if cost < best {
        best = cost;
        vx = dx;
        vy = dy;
      }
    }
  }
  if best * 100 > zero * 78 {
    return None;
  }
  let refine = |u: i32, v: i32| {
    let side = |s| {
      f64::from(sad(
        a,
        b,
        i,
        offset(x + vx + s * u, y + vy + s * v),
        u32::MAX,
      ))
    };
    let (l, r) = (side(-1), side(1));
    let denom = l + r - 2. * f64::from(best);
    if denom > 0. {
      ((l - r) * 0.5 / denom).clamp(-0.5, 0.5)
    } else {
      0.
    }
  };
  let dx = f64::from(vx) + refine(1, 0);
  let dy = f64::from(vy) + refine(0, 1);
  let length = dx.hypot(dy);
  // In a nadir view the top of the picture is the initial heading.
  // A forward translation moves the ground down in the image.
  (length > 1.25).then(|| [dy / length, -dx / length])
}

fn estimate(a: &[u8], b: &[u8]) -> Option<Motion> {
  if a.len() != SIDE * SIDE || b.len() != SIDE * SIDE {
    return None;
  }
  // Require texture at separated locations. A single moving object
  // or one quadrant of the image must not define the travel bearing.
  let mut vectors = Vec::with_capacity(81);
  let mut avg = [0.; 2];
  for y in (28..=164).step_by(17) {
    for x in (28..=164).step_by(17) {
      if let Some([vx, vy]) = flow(a, b, x, y) {
        avg[0] += vx;
        avg[1] += vy;
        vectors.push((x, y, vx, vy));
      }
    }
  }
  let size = avg[0].hypot(avg[1]);
  if size < 12. || size < 0.38 * vectors.len() as f64 {
    return None;
  }
  let (mut dx, mut dy, mut count, mut quadrants) = (0., 0., 0, 0u8);
  for (x, y, vx, vy) in vectors {
    if vx * avg[0] + vy * avg[1] > size * 0.82 {
      dx += vx;
      dy += vy;
      count += 1;
      quadrants |= 1 << (u8::from(x >= 96) + u8::from(y >= 96) * 2);
    }
  }
  if count < 16 || quadrants.count_ones() < 3 {
    return None;
  }
  Some(Motion {
    heading: dy.atan2(dx).to_degrees(),
    strength: count as f64 / 81.,
  })
}

// Sampling the snow directly at search resolution aliases fine texture
// when it moves by a fraction of a pixel. Integrate each 2 by 2 footprint.
fn downsample(rgba: &[u8]) -> Vec<u8> {
  let luma = |&[r, g, b, _, x, y, z, _]: &[u8; 8]| {
    u16::from(r) + 2 * u16::from(g) + u16::from(b) + u16::from(x) + 2 * u16::from(y) + u16::from(z)
  };
  let mut image = Vec::with_capacity(SIDE * SIDE);
  for rows in rgba.as_chunks::<{ SIDE * 16 }>().0 {
    let (top, bottom) = rows.split_at(SIDE * 8);
    for (a, b) in top.as_chunks::<8>().0.iter().zip(bottom.as_chunks::<8>().0) {
      image.push(((luma(a) + luma(b) + 8) / 16) as u8);
    }
  }
  image
}

pub(super) fn observe(
  renderer: &mut Renderer,
  picture: &Picture,
  first: &Input,
  second: &Input,
) -> anyhow::Result<Option<Motion>> {
  let mut down = picture.clone();
  down.size = SIZE;
  down.camera = Camera {
    pitch: -90.,
    projection: Projection::Panorama(Panorama {
      // Optical flow on the snow plane needs a rectilinear view.
      correction: Some(review_core::PanoramaCorrection::Perspective),
      horizon: Horizon::Locked,
      horizontal_fov: 124.,
      ..Default::default()
    }),
    ..Default::default()
  };
  let mut luma = |input: &Input| -> anyhow::Result<Vec<u8>> {
    let rendered = renderer.render(&down, SIZE, &mut |_, _| Ok(input.clone()))?;
    let pixels = renderer.capture(&rendered)?;
    Ok(downsample(&pixels.rgba))
  };
  Ok(estimate(&luma(first)?, &luma(second)?))
}

/// Average vectors on both sides of each observation. A stationary or
/// textureless interval should not inherit an arbitrary absolute angle.
pub(super) fn bearings(samples: &[Option<Motion>], step: f64) -> Vec<Option<f64>> {
  let radius = ((1.8 / step).ceil() as usize).min(samples.len());
  let weight: Vec<_> = (0..=radius)
    .map(|d| (-0.5 * (d as f64 * step / 0.72).powi(2)).exp())
    .collect();
  let mut result = Vec::with_capacity(samples.len());
  let mut previous = None;
  for i in 0..samples.len() {
    let mut sum = [0.; 2];
    let mut total = 0.;
    let mut count = 0;
    for (j, sample) in samples
      .iter()
      .enumerate()
      .take(i + radius + 1)
      .skip(i.saturating_sub(radius))
    {
      if let Some(m) = sample {
        let (s, c) = m.heading.to_radians().sin_cos();
        let w = weight[i.abs_diff(j)] * m.strength;
        sum[0] += w * c;
        sum[1] += w * s;
        total += w;
        count += 1;
      }
    }
    let length = sum[0].hypot(sum[1]);
    let value = (count >= 3 && length >= 0.75 && length >= total * 0.72)
      .then(|| sum[1].atan2(sum[0]).to_degrees());
    if let Some(heading) = value {
      if let Some((index, prior)) = previous {
        let elapsed = (i - index) as f64 * step;
        if elapsed <= 2.6 {
          let turn = super::delta(prior, heading);
          for (j, v) in result[index + 1..i].iter_mut().enumerate() {
            *v = Some(prior + turn * (j + 1) as f64 / (i - index) as f64);
          }
        }
      }
      previous = Some((i, heading));
    }
    result.push(value);
  }
  result
}
