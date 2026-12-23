//! When the forward axis approaches vertical a small tilt can make
//! its horizontal bearing flip. Keep the actual turn around gravity,
//! smoothing just the excess change of bearing in that neighbourhood.
use super::{R, V, rotation};
use anyhow::Result;
use review_core::Time;
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy)]
struct Pose {
  rotation: R,
  bearing: f64,
  weight: f64,
}

impl Pose {
  fn new(q: R) -> Self {
    let f = q.transform_vector3d(V::new(1., 0., 0.));
    let horizontal = f.x.hypot(f.y);
    let bearing = if horizontal < 1e-5 {
      let side = q.transform_vector3d(V::new(0., 1., 0.));
      (-side.x).atan2(side.y)
    } else {
      f.y.atan2(f.x)
    };
    // Follow the lens directly up to 50 degrees of tilt. Between
    // 50 and 70 degrees gradually transfer to the motion estimate.
    let low = 50_f64.to_radians().cos();
    let high = 70_f64.to_radians().cos();
    let t = ((low - horizontal) / (low - high)).clamp(0., 1.);
    Self {
      rotation: q,
      bearing,
      weight: t * t * (3. - 2. * t),
    }
  }

  fn excess(self, next: Self) -> f64 {
    let weight = self.weight.max(next.weight);
    if weight == 0. {
      return 0.;
    }
    // Swing-twist decomposition of the relative world rotation.
    // The twist is unambiguous for the small inter-frame motion.
    let delta = self.rotation.inverse().then(&next.rotation);
    let turn = 2. * delta.k.atan2(delta.r);
    let difference = next.bearing - self.bearing - turn;
    weight * ((difference + PI).rem_euclid(TAU) - PI)
  }
}

pub(super) fn heading(q: R) -> f64 {
  Pose::new(q).bearing
}

/// A time-symmetric correction calculated on the source clock. Arbitrary
/// seeks, reverse playback and a trim in the middle of a turn agree.
pub struct HeadingFilter {
  tails: Vec<f64>,
}

impl HeadingFilter {
  pub fn new(step: Time) -> Self {
    // Two thirds of a second on either side. Cache the integrated
    // Hann weights so a change on the wrap boundary is counted once.
    let radius = (2. / (3. * step.as_seconds())).round().clamp(1., 160.) as usize;
    let mut sum = 0.;
    let mut tails: Vec<_> = (1..=radius)
      .rev()
      .map(|n| {
        sum += 0.5 + 0.5 * (PI * n as f64 / (radius + 1) as f64).cos();
        sum
      })
      .collect();
    tails.reverse();
    for w in &mut tails {
      *w /= 1. + 2. * sum;
    }
    Self { tails }
  }

  pub fn radius(&self) -> usize {
    self.tails.len()
  }

  /// Return an angular correction in radians. The center sample must
  /// be valid. Stop each side at the first unavailable neighbour.
  pub fn correction(
    &self,
    center: [f32; 4],
    mut at: impl FnMut(isize) -> Option<[f32; 4]>,
  ) -> Result<f32> {
    let center = Pose::new(rotation(center)?);
    let mut offset = 0.;
    for direction in [-1, 1] {
      let mut previous = center;
      for (i, weight) in self.tails.iter().enumerate() {
        let distance = (i + 1) as isize;
        let Some(q) = at(direction * distance).and_then(|q| rotation(q).ok()) else {
          break;
        };
        let next = Pose::new(q);
        offset += weight
          * if direction > 0 {
            previous.excess(next)
          } else {
            -next.excess(previous)
          };
        previous = next;
      }
    }
    Ok(offset as f32)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use euclid::Angle;

  fn tilt(pitch: f64, yaw: f64) -> [f32; 4] {
    let q = R::around_y(Angle::degrees(pitch)).then(&R::around_z(Angle::degrees(yaw)));
    [q.r, q.i, q.j, q.k].map(|x| x as f32)
  }
  fn change(a: f64, b: f64) -> f64 {
    ((b - a + PI).rem_euclid(TAU) - PI).abs().to_degrees()
  }

  #[test]
  fn crossing_a_pole_does_not_turn_the_view_by_half_a_revolution_in_one_frame() -> Result<()> {
    for rate in [30, 60] {
      let filter = HeadingFilter::new(Time::new(1, rate)?);
      let samples: Vec<_> = (0..=2 * rate)
        .map(|i| {
          tilt(
            55. + 35. * i as f64 / rate as f64,
            175. + i as f64 / rate as f64 * 10.,
          )
        })
        .collect();
      let corrected = |i: usize| -> Result<f64> {
        let offset = filter.correction(samples[i], |d| {
          samples.get(i.checked_add_signed(d)?).copied()
        })?;
        Ok(heading(rotation(samples[i])?) + offset as f64)
      };
      let angles: Vec<_> = (0..samples.len()).map(corrected).collect::<Result<_>>()?;
      for i in (0..samples.len()).rev() {
        assert_eq!(angles[i], corrected(i)?);
      }
      assert!(
        angles
          .windows(2)
          .all(|w| change(w[0], w[1]) < 320. / rate as f64)
      );
      assert!(change(angles[0], *angles.last().unwrap()) > 150.);
    }
    Ok(())
  }

  #[test]
  fn physical_yaw_near_a_pole_survives_sign_and_angle_wraps() -> Result<()> {
    let filter = HeadingFilter::new(Time::new(1, 30)?);
    for tilt_angle in [0., 45., 85., 90., -89.] {
      let offset = filter.correction(tilt(tilt_angle, 179.), |i| {
        let q = tilt(tilt_angle, 179. + if i > 0 { i as f64 * 2. } else { 0. });
        Some(if i % 2 == 0 { q } else { q.map(|x| -x) })
      })?;
      assert!(offset.abs() < 1e-4, "{tilt_angle} -> {offset}");
    }
    Ok(())
  }
}
