//! Invert the same lens that will rasterize the finished shot.
//! A bearing goes through a chosen point in the picture. The smoothed
//! aim of a follow camera does not enter this calculation.
use super::Projected;
use crate::{Panorama, PanoramaCorrection, Size, TrackedPerson};

#[derive(Clone, Copy)]
pub(super) struct Lens {
  pub yaw: f64,
  pub pitch: f64,
  pub roll: f64,
  pub fov: f64,
}

pub(super) fn tangent(fov: f64) -> f64 {
  (0.5 * fov.to_radians()).tan()
}

#[derive(Clone, Copy)]
pub(super) struct Framing {
  pub person: TrackedPerson,
  pub anchor: [f64; 2],
  pub roll: f64,
  pub gate: Size,
  pub correction: PanoramaCorrection,
}

impl Framing {
  /// A preset is a suggestion. Bound its push-in on distant people
  /// and pull-out on close passes, reporting the actual achieved size.
  /// An explicit size request instead uses the exact solver below.
  pub fn suggested_height(self, height: f64) -> Option<(Lens, Projected)> {
    let limits = crate::PanoramaZoom::default();
    let near = self.at_fov(limits.min_fov)?;
    if near.1.height <= height {
      return Some(near);
    }
    if let Some(result) = self.at_height(height)
      && result.0.fov <= limits.max_fov
    {
      return Some(result);
    }
    self.at_fov(limits.max_fov)
  }

  /// Undo the field of view, picture aspect and roll. Pitch rotates
  /// forward and down together until the ray has the measured elevation.
  /// Take the forward solution to avoid flipping over the vertical.
  pub fn at_fov(self, fov: f64) -> Option<(Lens, Projected)> {
    let aspect = f64::from(self.gate.width) / f64::from(self.gate.height);
    let mapping = self.correction.at_fov(fov);
    let t = mapping.half_width();
    let [u, v] = self.anchor;
    let (s, c) = self.roll.to_radians().sin_cos();
    let ray = mapping.ray([u - 0.5, (v - 0.5) / aspect]);
    let (x, y) = (ray.y / ray.x, ray.z / ray.x);
    let right = x * c - y * s;
    let down = x * s + y * c;
    let radius = 1_f64.hypot(down);
    let elevation = self.person.pitch.to_radians().sin() * radius.hypot(right) / radius;
    if elevation.abs() > 1. + 1e-12 {
      return None;
    }
    let tilt = elevation.clamp(-1., 1.).asin();
    let pitch = (down.atan() + tilt).to_degrees();
    if pitch.abs() > 90. + 1e-9 {
      return None;
    }
    let yaw = self.person.yaw - right.atan2(radius * tilt.cos()).to_degrees();
    let lens = Lens {
      yaw,
      pitch: pitch.clamp(-90., 90.),
      roll: self.roll,
      fov,
    };
    let pose = Panorama::rotation(lens.yaw, lens.pitch, lens.roll).inverse();
    let [x, y] = mapping.project(pose, self.person.yaw, self.person.pitch)?;
    let center = [0.5 + 0.5 * x / t, 0.5 + 0.5 * y * aspect / t];
    let bounds = self
      .person
      .bounds_in(aspect, |yaw, pitch| mapping.project(pose, yaw, pitch))?
      .map(|a| 0.5 + 0.5 * a / t);
    Some((
      lens,
      Projected {
        center,
        bounds,
        height: bounds[3] - bounds[1],
      },
    ))
  }

  /// At the edge of a wide view, stretching can make a person grow
  /// again as the lens widens. Search from the narrow end and refine
  /// both crossings and local minima, including the last usable ray.
  pub fn at_height(self, height: f64) -> Option<(Lens, Projected)> {
    const EPS: f64 = 1e-9;
    let first = self.at_fov(1.)?;
    let delta = first.1.height - height;
    if delta.abs() <= EPS {
      return Some(first);
    }
    let distance = |fov| {
      self
        .at_fov(fov)
        .map_or(f64::INFINITY, |(_, p)| (p.height - height) * delta.signum())
    };
    let mut previous = (1., delta.abs());
    let mut current = previous;
    loop {
      let end = (current.0 + 4_f64).min(170.);
      let next = distance(end);
      let limit = !next.is_finite() || end == 170.;
      let valley = current.1 < previous.1 && (next >= current.1 || limit);
      if next <= EPS || valley || !next.is_finite() {
        // Narrow towards the first crossing. When the two endpoints
        // miss a shallow minimum, look for a bracket within the interval.
        let mut a = if valley { previous.0 } else { current.0 };
        let mut b = end;
        for _ in 0..64 {
          let l = a + (b - a) / 3.;
          let r = b - (b - a) / 3.;
          let left = distance(l);
          let right = distance(r);
          if left <= 0. {
            b = l;
          } else if right <= 0. {
            a = l;
            b = r;
          } else if left <= right {
            b = r;
          } else {
            a = l;
          }
          if (b - a) < 1e-10 {
            break;
          }
        }
        if let Some(result) = self.at_fov((a + b) * 0.5)
          && (result.1.height - height).abs() <= EPS
        {
          return Some(result);
        }
      }
      if limit {
        return None;
      }
      previous = current;
      current = (end, next);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_wide_angle_can_fit_the_same_height_twice() {
    let mut checked = 0;
    for (width, height) in [(1920, 1080), (1080, 1920), (960, 960)] {
      for anchor in [
        [0.5, 0.5],
        [0.34, 0.96],
        [0.64, 0.95],
        [0.27, 0.66],
        [0.74, 0.15],
        [0.07, 0.6],
      ] {
        for (pitch, roll) in [(-22., -29.), (8., -9.), (63., 33.), (-52., -28.), (12., 0.)] {
          let framing = Framing {
            correction: PanoramaCorrection::Perspective,
            gate: Size { width, height },
            anchor,
            roll,
            person: TrackedPerson {
              id: 1,
              yaw: 172.,
              pitch,
              width: 11.,
              height: 16.,
              aim_yaw: 175.,
              aim_pitch: pitch,
              visible: true,
            },
          };
          for fov in [
            29.7, 43.25, 62., 85., 91.5, 111., 117.72, 138.1, 149.97, 162.9, 170.,
          ] {
            let Some((_, p)) = framing.at_fov(fov) else {
              continue;
            };
            if p.height > 1. {
              continue;
            }
            let (chosen, result) = framing
              .at_height(p.height)
              .unwrap_or_else(|| panic!("no solution for {width} {anchor:?} {pitch} {roll} {fov}"));
            assert!((result.height - p.height).abs() < 1e-7);
            assert!(chosen.fov <= fov + 1e-5, "{} > {fov}", chosen.fov);
            checked += 1;
          }
        }
      }
    }
    assert!(checked > 400);
  }
}
