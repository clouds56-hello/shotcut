use super::*;
fn shifted(dx: i32, dy: i32) -> (Vec<u8>, Vec<u8>) {
  let mut a = vec![0; SIDE * SIDE];
  let mut b = a.clone();
  let mut seed = 11u32;
  for y in 0..SIDE as i32 {
    for x in 0..SIDE as i32 {
      seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
      let level = 136 + (seed >> 26) as u8;
      a[y as usize * SIDE + x as usize] = level;
      let j = (x + dx).rem_euclid(SIDE as i32) as usize;
      let k = (y + dy).rem_euclid(SIDE as i32) as usize;
      b[k * SIDE + j] = level;
    }
  }
  (a, b)
}
#[test]
fn texture_moving_below_the_camera_reveals_travel_even_with_a_distractor() {
  for (dx, dy, yaw) in [(1, 9, -6.34), (-7, 0, 90.), (9, -9, -135.), (-11, 5, 65.56)] {
    let (a, mut b) = shifted(dx, dy);
    for j in 0..SIDE / 2 {
      b[j * SIDE..j * SIDE + SIDE / 2].fill(5);
    }
    let m = estimate(&a, &b).unwrap();
    assert!(super::super::delta(m.heading, yaw).abs() < 3., "{m:?}");
  }
}
#[test]
fn stillness_blank_snow_and_an_isolated_object_do_not_turn_the_camera() {
  let (a, mut b) = shifted(7, 3);
  assert!(estimate(&a, &a).is_none());
  let empty = vec![236; SIDE * SIDE];
  assert!(estimate(&empty, &empty).is_none());
  for row in 0..SIDE {
    let start = row * SIDE + if row < SIDE / 2 { SIDE / 2 } else { 0 };
    let end = (row + 1) * SIDE;
    b[start..end].copy_from_slice(&a[start..end]);
  }
  assert!(estimate(&a, &b).is_none());
}
#[test]
fn the_travel_bearing_crosses_the_seam_and_does_not_extrapolate_a_stop() {
  let m = |heading| {
    Some(Motion {
      heading,
      strength: 0.6,
    })
  };
  let mut samples = vec![None; 68];
  samples[2..15].fill(m(177.));
  samples[19..32].fill(m(-177.));
  samples[16] = m(10.);
  samples[65] = m(30.);
  let path = bearings(&samples, 0.2);
  for v in &path[2..32] {
    assert!(v.unwrap().abs() > 170.);
  }
  assert!(path[47..].iter().all(Option::is_none));
}

#[test]
fn integrate_fine_texture_across_rows_and_ignore_alpha() {
  let mut pixels = vec![255; SIDE * 16 * SIDE];
  pixels[..8].copy_from_slice(&[0, 0, 0, 0, 255, 255, 255, 0]);
  pixels[SIDE * 8..SIDE * 8 + 8].copy_from_slice(&[128, 128, 128, 0, 128, 128, 128, 255]);
  let out = super::downsample(&pixels);
  assert_eq!(out.len(), SIDE * SIDE);
  assert_eq!(out[0], 128);
  assert!(out[1..].iter().all(|&v| v == 255));
}
