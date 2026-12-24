//! Subtract a symmetric triangular average from each channel. A finite
//! window needs no decoder history and introduces no timing offset.
use super::SAMPLE_RATE;

pub(super) struct LowCut {
  width: usize,
}

// Fixed-point sums make results independent of how a range is partitioned.
// The extra precision keeps the rounding floor below 32-bit PCM. Even
// saturated i64 inputs times the full kernel weight fit in i128.
const SCALE: f64 = (1u64 << 40) as f64;

impl LowCut {
  pub(super) fn new(hz: u16) -> Option<Self> {
    // The triangular kernel is two box filters. 1 - sinc(x)^2 reaches
    // 1/sqrt(2) at x ~= 0.57283, with x = frequency * width / sample rate.
    (hz != 0).then(|| Self {
      width: (0.57283127 * f64::from(SAMPLE_RATE) / f64::from(hz)).round() as usize,
    })
  }

  pub(super) fn radius(&self) -> u64 {
    (self.width - 1) as u64
  }

  /// The caller provides up to one radius on each side of the block.
  /// At the ends of a trim extend the edge sample, avoiding a step to
  /// silence or a leak from an adjacent take.
  pub(super) fn process(&self, input: &[[f32; 2]], first: usize, out: &mut [[f32; 2]]) {
    let width = self.width as isize;
    let weight = i128::from((self.width * self.width) as u64);
    let divisor = SCALE * weight as f64;
    for channel in 0..2 {
      let sample = |pos: isize| {
        let x = input[pos.clamp(0, input.len() as isize - 1) as usize][channel];
        if x.is_finite() {
          i128::from((f64::from(x) * SCALE).round() as i64)
        } else {
          0
        }
      };
      let mut center = first as isize;
      let (mut left, mut right, mut sum) = (0, 0, 0);
      for d in 0..width {
        let a = sample(center - d);
        let b = sample(center + d + 1);
        left += a;
        right += b;
        sum += a * (width - d) as i128 + b * (width - d - 1) as i128;
      }
      // Advancing the triangle adds one copy of the right half and
      // removes one of the left. Both half sums slide in constant time.
      for frame in out.iter_mut() {
        frame[channel] = ((sample(center) * weight - sum) as f64 / divisor) as f32;
        sum += right - left;
        center += 1;
        let middle = sample(center);
        left += middle - sample(center - width);
        right += sample(center + width) - middle;
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn rolling_kernel_matches_the_centered_average_even_at_the_trim() {
    let input: Vec<_> = (0..393)
      .map(|i| [((i * 71) % 43 - 21) as f32 / 32., 0.25])
      .collect();
    assert!(LowCut::new(0).is_none());
    for hz in [20, 175, 500] {
      let filter = LowCut::new(hz).unwrap();
      let mut out = vec![[0.; 2]; input.len()];
      filter.process(&input, 0, &mut out);
      let w = filter.width as isize;
      for (i, frame) in out.iter().enumerate() {
        let total: f64 = (1 - w..w)
          .map(|d| {
            let j = (i as isize + d).clamp(0, input.len() as isize - 1) as usize;
            (w - d.abs()) as f64 * f64::from(input[j][0])
          })
          .sum();
        let expected = f64::from(input[i][0]) - total / (w * w) as f64;
        assert_eq!(*frame, [expected as f32, 0.]);
      }
      let mut one = [[1.; 2]];
      filter.process(&input[3..4], 0, &mut one);
      assert_eq!(one, [[0.; 2]]);
    }
  }

  #[test]
  fn impulse_has_zero_delay_and_no_leak_between_channels() {
    let filter = LowCut::new(175).unwrap();
    let mut input = [[0.; 2]; 501];
    input[250] = [1., 0.];
    input[400][1] = f32::NAN;
    let mut out = [[0.; 2]; 501];
    filter.process(&input, 0, &mut out);
    assert!(out[250][0] > 0.99);
    assert!(out.iter().all(|x| x[1] == 0.));
    assert!(out.iter().eq(out.iter().rev()));
    assert!(out.iter().map(|x| f64::from(x[0])).sum::<f64>().abs() < 1e-7);
    for k in [0usize, 80, 249, 250, 251, 360, 500] {
      let start = k.saturating_sub(filter.width - 1);
      let end = input.len().min(k + filter.width);
      let mut sample = [[0.; 2]];
      filter.process(&input[start..end], k - start, &mut sample);
      assert_eq!(sample[0], out[k]);
    }
  }
}
