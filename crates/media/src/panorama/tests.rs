use super::*;

#[test]
fn never_guess_a_pose_from_an_empty_or_malformed_packet() {
  for bad in [
    &[][..],
    &[0x1a, 1, 255],
    &[0x80; 12],
    &[0x1a, 4, 18, 2, 74, 0],
    &[0x1a, 255, 255, 255, 255, 127],
  ] {
    assert!(telemetry::attitude(bad).is_err());
    assert!(telemetry::optics(bad).is_err());
  }
}
