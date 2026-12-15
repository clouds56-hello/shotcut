use super::*;

fn key(source_ms: u64, rate: f64, hold_ms: u64) -> SpeedKey {
  SpeedKey {
    source_ms,
    rate,
    hold_ms,
  }
}

fn speed(rate: f64) -> Speed {
  Speed {
    rate,
    ..Speed::default()
  }
}

fn dissolve(duration_ms: u64) -> Transition {
  Transition {
    kind: TransitionKind::Dissolve,
    duration_ms,
  }
}

#[test]
fn plain_edits_keep_the_same_endpoints_and_identity_clock() {
  let empty = Timeline::new([]).unwrap();
  assert!(empty.is_empty());
  assert_eq!(empty.at(0), None);
  assert_eq!(empty.position(0, 0), None);
  let ranges = [500..750, 840..990, 120..310];
  let native = Timeline::identity(ranges.clone().into_iter());
  let timeline =
    Timeline::new(ranges.map(|range| (range, Speed::default(), Transition::default()))).unwrap();
  for t in 0..=timeline.duration_ms() {
    let (row, source_ms) = native.at(t).unwrap();
    assert_eq!(timeline.at(t), Some((row, source_ms)));
    assert_eq!(timeline.position(row, source_ms), Some(t));
    let point = timeline.sample(t as f64).first;
    assert_eq!(point.row, row);
    assert_eq!(point.source_ms, source_ms as f64);
    assert!(!point.frozen);
  }
  assert_eq!(timeline.sample(-3.).first.source_ms, 500.);
  assert_eq!(timeline.sample(250.).first.source_ms, 840.);
  assert_eq!(timeline.sample(1500.).first.source_ms, 310.);
}

#[test]
fn ramp_is_linear_in_source_time_and_invertible_without_frame_steps() {
  let ramp = Speed {
    rate: 1.,
    keyframes: vec![key(1000, 1., 0), key(2000, 2., 0), key(3000, 1., 0)],
  };
  let timeline = Timeline::new([(1000..3000, ramp, Transition::default())]).unwrap();
  assert_eq!(timeline.duration_ms(), 1386);
  assert_eq!(timeline.position(0, 2000), Some(693));
  let midpoint = 1.5_f64.ln() * 1000.;
  assert!((timeline.sample(midpoint).first.source_ms - 1500.).abs() < 1e-8);
  assert!(
    (timeline
      .sample(2000. * 2_f64.ln() - midpoint)
      .first
      .source_ms
      - 2500.)
      .abs()
      < 1e-8
  );
  for time in 0..timeline.duration_ms() {
    let (row, source) = timeline.at(time).unwrap();
    assert_eq!(timeline.position(row, source), Some(time));
  }
}

#[test]
fn trim_interpolates_between_original_keys_without_pulling_an_excluded_hold_inside() {
  let speed = Speed {
    rate: 2.,
    keyframes: vec![key(0, 0.5, 200), key(2000, 1.5, 500)],
  };
  let timeline = Timeline::new([(1000..2000, speed, Transition::default())]).unwrap();
  assert_eq!(timeline.duration_ms(), 405);
  assert_eq!(timeline.at(0), Some((0, 1000)));
  assert!(!timeline.sample(0.).first.frozen);
  assert_eq!(timeline.outgoing_position(0, 2300), Some(1005));
  assert_eq!(timeline.position(0, 2300), Some(405));
}

#[test]
fn freezes_use_output_time_and_retain_both_source_clocks_in_an_overlap() {
  let held = Speed {
    rate: 2.,
    keyframes: vec![key(1100, 1., 500)],
  };
  let timeline = Timeline::new([
    (1000..1300, held, dissolve(300)),
    (8200..8500, speed(0.5), Transition::default()),
  ])
  .unwrap();
  assert_eq!(timeline.duration_ms(), 950);
  assert_eq!(timeline.dominant_range(0), 0..500);
  assert_eq!(timeline.dominant_range(1), 500..950);
  assert_eq!(timeline.position(0, 1100), Some(50));
  assert_eq!(timeline.position(0, 1102), Some(551));
  assert!(timeline.sample(50.).first.frozen);
  assert!(timeline.sample(549.99).first.frozen);
  assert!(!timeline.sample(550.).first.frozen);
  assert!(timeline.sample(349.99).second.is_none());
  let sample = timeline.sample(500.);
  assert_eq!(sample.kind, TransitionKind::Dissolve);
  assert_eq!(sample.progress, 0.5);
  assert_eq!(
    sample.first,
    Point {
      row: 0,
      source_ms: 1100.,
      frozen: true
    }
  );
  assert_eq!(
    sample.second.unwrap(),
    Point {
      row: 1,
      source_ms: 8275.,
      frozen: false
    }
  );
  assert_eq!(timeline.at(499), Some((0, 1100)));
  assert_eq!(timeline.at(500), Some((1, 8275)));
  assert_eq!(timeline.position(1, 8275), Some(500));
  assert_eq!(timeline.sample(650.).kind, TransitionKind::Cut);
  assert_eq!(timeline.sample(650.).second, None);
}

#[test]
fn a_fractional_freeze_boundary_seeks_to_the_first_held_millisecond() {
  let speed = Speed {
    rate: 3.,
    keyframes: vec![key(1001, 1., 200)],
  };
  let timeline = Timeline::new([(1000..1300, speed, Transition::default())]).unwrap();
  let first = timeline.position(0, 1001).unwrap();
  assert_eq!(first, 1);
  assert_eq!(timeline.at(first), Some((0, 1001)));
  assert!(timeline.sample(first as f64).first.frozen);
}

#[test]
fn odd_overlap_midpoint_switches_at_the_first_dominant_millisecond() {
  let timeline = Timeline::new([
    (0..100, speed(1.), dissolve(31)),
    (900..1000, speed(1.), Transition::default()),
  ])
  .unwrap();
  assert_eq!(timeline.join_ms(1), 85);
  assert_eq!(timeline.transition_midpoint(0), 85);
  assert_eq!(timeline.sample(84.5).progress, 0.5);
  assert_eq!(timeline.at(84), Some((0, 84)));
  assert_eq!(timeline.at(85), Some((1, 916)));
  let brief = Timeline::new([
    (0..100, speed(1.), dissolve(1)),
    (900..1000, speed(1.), Transition::default()),
  ])
  .unwrap();
  assert_eq!(brief.transition_midpoint(0), 99);
  assert!(brief.sample(99.).second.is_some());
}

#[test]
fn schema_defaults_are_identity_and_the_cache_key_distinguishes_different_edits() {
  let default: Speed = serde_json::from_str("{}").unwrap();
  assert_eq!(default, Speed::default());
  let held: Speed =
    serde_json::from_str(r#"{"keyframes":[{"source_ms":50,"hold_ms":20}]}"#).unwrap();
  assert_eq!(held.keyframes, [key(50, 1., 20)]);
  let cut: Transition = serde_json::from_str(r#"{"kind":"cut"}"#).unwrap();
  assert_eq!(cut, Transition::default());
  assert!(serde_json::from_str::<Speed>(r#"{"ratio":2}"#).is_err());
  let serialize =
    |speed| serde_json::to_value(Timeline::new([(0..100, speed, cut)]).unwrap()).unwrap();
  assert_ne!(serialize(default), serialize(held));
}

#[test]
fn invalid_rates_keys_and_overlaps_are_rejected_before_sampling() {
  for rate in [0., -1., 17., 0.05, f64::NAN, f64::INFINITY] {
    assert!(speed(rate).validate().is_err());
  }
  for keys in [
    vec![key(30, 1., 0), key(30, 2., 0)],
    vec![key(30, 1., 0), key(10, 2., 0)],
    vec![key(30, 9., 0)],
  ] {
    assert!(
      Speed {
        rate: 2.,
        keyframes: keys
      }
      .validate()
      .is_err()
    );
  }
  let shot = |range, transition| (range, Speed::default(), transition);
  let cut = Transition::default();
  assert!(Timeline::new([shot(0..0, cut)]).is_err());
  assert!(Timeline::new([shot(0..100, dissolve(10))]).is_err());
  assert!(Timeline::new([shot(0..100, dissolve(0)), shot(0..100, cut)]).is_err());
  assert!(Timeline::new([shot(0..100, dissolve(60)), shot(0..50, cut)]).is_err());
  assert!(
    Timeline::new([
      shot(0..100, dissolve(60)),
      shot(0..100, dissolve(50)),
      shot(0..100, cut)
    ])
    .is_err()
  );
  assert!(Timeline::new([shot(0..u64::MAX, cut), shot(0..50, cut)]).is_err());
}
