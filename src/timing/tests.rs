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
    ..Default::default()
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

fn aligned(alignment: Alignment, duration_ms: u64) -> Transition {
  Transition {
    alignment,
    ..dissolve(duration_ms)
  }
}

#[test]
fn alignment_moves_the_blend_while_the_cut_and_source_clocks_stay_put() {
  let media = Media::Video {
    start: 100,
    end: 3500,
  };
  let make = |transition| {
    Timeline::with_media([
      (1000..2000, speed(1.), transition, media),
      (1600..2600, speed(1.), Transition::default(), media),
    ])
  };
  let base = make(Transition::default()).unwrap();
  for (alignment, start, end) in [
    (Alignment::Start, 1000, 1400),
    (Alignment::Center, 800, 1200),
    (Alignment::End, 600, 1000),
  ] {
    let join = aligned(alignment, 400);
    let proposed = base.edit_point(0).unwrap().with(join).unwrap();
    let timeline = make(join).unwrap();
    assert_eq!(timeline.edit_point(0), Some(proposed));
    assert_eq!(timeline.duration_ms(), 2000);
    assert_eq!(timeline.placement_range(0), 0..1000);
    assert_eq!(timeline.placement_range(1), 1000..2000);
    assert_eq!(timeline.position(0, 2000), Some(1000));
    assert_eq!(timeline.position(1, 1600), Some(1000));
    assert_eq!(timeline.start_ms(1), start);
    assert_eq!(timeline.end_ms(0), end);
    assert_eq!(timeline.transition_midpoint(0), start + 200);
    let preview = base.preview_edit(0, join).unwrap();
    for t in 0..2000 {
      let sample = timeline.sample(t as f64);
      assert_eq!(sample, preview.sample(t as f64));
      assert_eq!(sample.second.is_some(), (start..end).contains(&t));
      for p in std::iter::once(sample.first).chain(sample.second) {
        let source = t + if p.row == 0 { 1000 } else { 600 };
        assert_eq!(p.source_ms, source as f64);
        assert_eq!(timeline.position(p.row, source), Some(t));
        assert_eq!(
          timeline.shot_ms(p.row, t),
          if p.row == 0 {
            t.min(1000)
          } else {
            t.saturating_sub(1000)
          }
        );
      }
    }
    let resized = timeline.preview_edit(0, aligned(alignment, 201)).unwrap();
    assert_eq!(resized.duration_ms(), 2000);
    assert_eq!(resized.cut_ms(1), 1000);
    assert_eq!(resized.edit_point(0).unwrap().anchor(), 1000);
    assert_eq!(
      resized
        .preview_edit(0, Transition::default())
        .unwrap()
        .duration_ms(),
      2000
    );
    assert_eq!(
      resized
        .preview_edit(0, dissolve(201))
        .unwrap()
        .duration_ms(),
      1799
    );
  }
}

#[test]
fn alignment_limits_include_real_media_edge_rates_stills_and_neighboring_edits() {
  use Alignment::*;
  let media = Media::Video {
    start: 100,
    end: 2000,
  };
  let make = |join| {
    Timeline::with_media([
      (600..1800, speed(2.), join, media),
      (200..400, speed(0.5), aligned(End, 50), media),
      (0..1000, speed(1.), Transition::default(), Media::Still),
    ])
  };
  let base = make(Transition::default()).unwrap();
  let point = base.edit_point(0).unwrap();
  assert_eq!(
    point.limits,
    Limits {
      overlap: 349,
      start: 100,
      center: 201,
      end: 200
    }
  );
  for mode in [Overlap, Start, Center, End] {
    let limit = point.limits.get(mode);
    let joined = make(aligned(mode, limit)).unwrap();
    assert_eq!(joined.edit_point(0).unwrap().limits, point.limits);
    assert!(make(aligned(mode, limit + 1)).is_err());
    assert!(point.with(aligned(mode, limit + 1)).is_err());
    assert_eq!(
      joined
        .sample((joined.duration_ms() - 1020) as f64)
        .second
        .unwrap()
        .source_ms,
      0.
    );
  }
  let center = make(aligned(Center, 201)).unwrap();
  assert_eq!(center.sample(499.).second.unwrap().source_ms, 149.5);
  assert_eq!(center.sample(699.75).first.source_ms, 1999.5);
  assert_eq!(center.placement_range(1), 600..1000);
  assert_eq!(center.used_source(1), 150..400);
  let fixed = point.with(aligned(End, 200)).unwrap();
  assert!(fixed.aligned(Start, false).is_err());
  assert_eq!(fixed.aligned(Start, true).unwrap(), aligned(Start, 100));
  assert!(base.preview_edit(1, aligned(End, 400)).is_err());
}

#[test]
fn alignment_cannot_borrow_unavailable_frames_or_import_trimmed_freezes() {
  use Alignment::*;
  let media = Media::Video {
    start: 0,
    end: 1500,
  };
  let keys = Speed {
    rate: 1.,
    keyframes: vec![key(250, 1., 900), key(750, 1., 600), key(1100, 1., 2000)],
  };
  let make = |left: Range<u64>, right: Range<u64>, t| {
    Timeline::with_media([
      (left, keys.clone(), t, media),
      (right, speed(1.), Transition::default(), media),
    ])
  };
  let cut = make(500..1000, 0..500, Transition::default()).unwrap();
  assert!(cut.edit_point(0).unwrap().aligned(End, true).is_err());
  let no_tail = make(500..1500, 300..800, Transition::default())
    .unwrap()
    .edit_point(0)
    .unwrap();
  assert_eq!(no_tail.limits.center, 0);
  assert_eq!(no_tail.limits.start, 0);
  assert!(no_tail.aligned(Center, true).is_err());
  assert!(no_tail.aligned(End, true).is_ok());
  assert!(make(500..1500, 300..800, aligned(Start, 1)).is_err());
  assert!(make(500..1000, 0..500, aligned(Center, 400)).is_err());
  let timeline = make(500..1000, 0..500, aligned(Start, 320)).unwrap();
  assert_eq!(timeline.cut_ms(1), 1100);
  assert_eq!(timeline.duration_ms(), 1600);
  assert!(timeline.sample(280.).first.frozen);
  let sample = timeline.sample(1210.);
  assert!(!sample.first.frozen);
  assert_eq!(sample.first.source_ms, 1110.);
  assert_eq!(sample.second.unwrap().source_ms, 110.);
  let unchanged: Transition = serde_json::from_str(r#"{"kind":"whip","duration_ms":500}"#).unwrap();
  assert_eq!(unchanged.alignment, Overlap);
  assert_eq!(
    serde_json::to_string(&unchanged).unwrap(),
    r#"{"kind":"whip","duration_ms":500}"#
  );
}

#[test]
fn transition_trim_only_exposes_the_missing_source_and_restores_an_old_overlap() {
  use Alignment::*;
  let media = Media::Video {
    start: 100,
    end: 2100,
  };
  let make = |next| {
    Timeline::with_media([
      (500..2000, speed(2.), next, media),
      (100..1600, speed(0.5), Transition::default(), media),
    ])
    .unwrap()
  };
  for (alignment, out_ms, in_ms, lost) in [
    (Start, 1300, 100, 350),
    (Center, 1700, 200, 350),
    (End, 2000, 300, 400),
  ] {
    for old in [Transition::default(), dissolve(170)] {
      let before = make(old);
      let fixed = aligned(alignment, 400);
      let point = before.edit_point(0).unwrap();
      assert_eq!(point.handles.outgoing_tail_ms, Some(50));
      assert_eq!(point.handles.incoming_head_ms, Some(0));
      assert!(point.with(fixed).is_err());
      let plan = before.trim_plan(0, fixed).unwrap();
      assert_eq!(plan.outgoing.after_ms, out_ms);
      assert_eq!(plan.incoming.after_ms, in_ms);
      assert_eq!(
        plan.timeline_delta_ms,
        i128::from(old.duration_ms) - i128::from(lost)
      );
      let after = before.preview_trim(plan).unwrap();
      assert_eq!(after.duration_ms(), 3750 - lost);
      assert_eq!(plan.duration_ms, after.duration_ms());
      assert_eq!(after.edit_point(0), Some(plan.edit));
      assert!(!after.trim_plan(0, fixed).unwrap().changes_source());
      assert_eq!(before.duration_ms(), 3750 - old.duration_ms);
    }
  }
  let unchanged = make(Transition::default());
  assert!(unchanged.trim_plan(0, dissolve(150)).is_err());
  assert!(unchanged.trim_plan(0, aligned(Center, 1)).is_err());
  assert!(unchanged.trim_plan(0, aligned(Start, u64::MAX)).is_err());
  assert!(unchanged.trim_plan(1, aligned(End, 1)).is_err());
}

#[test]
fn transition_trim_finds_the_nearest_edge_on_ramps_holds_and_neighbors() {
  use Alignment::*;
  let media = Media::Video { start: 0, end: 400 };
  let ramp = Speed {
    rate: 1.,
    keyframes: vec![
      key(15, 2.5, 0),
      key(45, 0.4, 61),
      key(150, 4., 0),
      key(210, 0.25, 0),
      key(310, 2., 100),
      key(383, 0.5, 0),
    ],
  };
  let base = Timeline::with_media([
    (0..200, speed(1.), dissolve(48), media),
    (0..400, ramp.clone(), Transition::default(), media),
    (0..400, ramp.clone(), dissolve(64), media),
    (0..200, speed(1.), Transition::default(), media),
  ])
  .unwrap();
  for alignment in [Start, Center, End] {
    let max = base.trim_limit(1, alignment);
    assert!(max > 100);
    for d in 1..=max + 1 {
      let next = aligned(alignment, d);
      let plan = base.trim_plan(1, next);
      if d > max || (d == 1 && alignment == Center) {
        assert!(plan.is_err());
        continue;
      }
      let plan = plan.unwrap();
      let out = (1..=400)
        .rev()
        .find(|&ms| media.tail(&(0..ms), &ramp) >= next.tail_ms());
      let incoming = (0..400).find(|&ms| media.head(&(ms..400), &ramp) >= next.head_ms());
      assert_eq!(out, Some(plan.outgoing.after_ms));
      assert_eq!(incoming, Some(plan.incoming.after_ms));
      let after = base.preview_trim(plan).unwrap();
      assert_eq!(plan.duration_ms, after.duration_ms());
      assert_eq!(after.edit_point(1), Some(plan.edit));
      assert_eq!(after.outgoing(0), dissolve(48));
      assert_eq!(after.outgoing(2), dissolve(64));
    }
  }
}

#[test]
fn transition_trim_leaves_stills_intact_and_protects_short_shots() {
  use Alignment::*;
  let make = |d| {
    Timeline::with_media([
      (
        0..d,
        speed(1.),
        Transition::default(),
        Media::Video { start: 0, end: d },
      ),
      (0..600, speed(1.), Transition::default(), Media::Still),
    ])
    .unwrap()
  };
  assert_eq!(make(1).trim_limit(0, Start), 0);
  assert_eq!(make(2).trim_limit(0, Center), 0);
  assert_eq!(make(3).trim_limit(0, Center), 2);
  let base = make(500);
  let plan = base.trim_plan(0, aligned(Center, 301)).unwrap();
  assert_eq!(plan.outgoing.after_ms, 350);
  assert_eq!(plan.incoming.after_ms, 0);
  assert_eq!(plan.edit.handles.incoming_head_ms, None);
  let preview = base.preview_trim(plan).unwrap();
  assert_eq!(preview.sample(215.).second.unwrap().source_ms, 0.);
}
