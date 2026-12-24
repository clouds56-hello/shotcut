use review_core::{Span, Time, TimeError};

#[test]
fn exact_fractional_frames_and_audio_across_a_long_cut() {
  let step = Time::new(1001, 30_000).unwrap();
  let end = step.times(360_000).unwrap();
  assert_eq!(end, Time::seconds(12_012));
  assert_eq!(end.units_floor(48_000).unwrap(), 576_576_000);
  assert_eq!(step.units_floor(48_000).unwrap(), 1601);
  assert_eq!(end.index_of(step).unwrap(), 360_000);
  let before = end.minus(Time::new(1, 48_000).unwrap()).unwrap();
  assert_eq!(before.index_of(step).unwrap(), 359_999);
  assert_eq!(before.index_ceil(step), Ok(360_000));
  assert_eq!(end.index_ceil(step), Ok(360_000));
  let after = end.plus(Time::new(1, 48000).unwrap()).unwrap();
  assert_eq!(after.index_ceil(step), Ok(360_001));
  assert_eq!(Time::ZERO.index_ceil(step), Ok(0));
  assert_eq!(end.index_ceil(Time::ZERO), Err(TimeError::ZeroStep));
  assert_eq!(
    Time::seconds(u64::MAX).index_ceil(step),
    Err(TimeError::Overflow)
  );
  assert_eq!(before.plus(Time::new(1, 48_000).unwrap()).unwrap(), end);
}

#[test]
fn selection_end_is_exclusive_and_no_invalid_time_can_be_loaded() {
  let start = Time::new(1, 3).unwrap();
  let span = Span {
    start,
    duration: Time::new(1, 2).unwrap(),
  };
  assert_eq!(span.local(start).unwrap(), Some(Time::ZERO));
  assert_eq!(span.local(Time::new(5, 6).unwrap()).unwrap(), None);
  assert_eq!(span.local(Time::millis(333)).unwrap(), None);
  assert_eq!(Time::new(0, 0), Err(TimeError::ZeroScale));
  assert_eq!(
    Time::seconds(1).index_of(Time::ZERO),
    Err(TimeError::ZeroStep)
  );
  assert_eq!(Time::ZERO.minus(start), Err(TimeError::Negative));
  assert_eq!(
    Time::seconds(u64::MAX).plus(start),
    Err(TimeError::Overflow)
  );
  assert_eq!(Time::seconds(u64::MAX).times(2), Err(TimeError::Overflow));
  assert!(serde_json::from_str::<Time>(r#"{"ticks":1,"scale":0}"#).is_err());
  let same: Time = serde_json::from_str(r#"{"ticks":16000,"scale":48000}"#).unwrap();
  assert_eq!(start, same);
  assert_eq!(
    serde_json::to_string(&same).unwrap(),
    r#"{"ticks":1,"scale":3}"#
  );
}

#[test]
fn arithmetic_reduces_before_checking_limits() {
  let large = Time::new(u64::MAX, 2).unwrap();
  assert_eq!(large.plus(large).unwrap(), Time::seconds(u64::MAX));
  assert_eq!(
    large.cmp(&Time::seconds(u64::MAX)),
    std::cmp::Ordering::Less
  );
  assert_eq!(
    Time::new(1, u32::MAX)
      .unwrap()
      .plus(Time::new(1, u32::MAX - 1).unwrap()),
    Err(TimeError::Overflow)
  );
}

#[test]
fn a_middle_frame_never_rounds_into_an_adjacent_placement() {
  let t = Time::millis;
  let frame = t(40);
  assert_eq!(frame.middle_frame(t(19), t(55)), t(40));
  assert_eq!(frame.middle_frame(t(30), t(40)), t(35));
  assert_eq!(frame.middle_frame(t(30), t(30)), t(30));
  assert_eq!(frame.middle_frame(t(1000), t(2000)), t(1480));
  let end = Time::new(1, u32::MAX).unwrap();
  assert!(frame.middle_frame(Time::ZERO, end) < end);
}
