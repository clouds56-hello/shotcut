use review_core::*;
use serde_json::{Value, json};

fn id(s: &str) -> Id {
  s.parse().unwrap()
}
fn t(n: u64) -> Time {
  Time::seconds(n)
}
fn ms(n: u64) -> Time {
  Time::millis(n)
}
fn edit(p: &Project, commands: Value) -> Result<Project, Error> {
  p.edit(&serde_json::from_value::<Vec<Edit>>(commands).unwrap())
}
fn scale(duration: u64, input: u64) -> Value {
  json!([{"at":t(0),"input":t(0)},{"at":t(duration),"input":t(input)}])
}
fn ramp() -> Value {
  // One second at double speed, one on a held cue, then a smooth catch-up.
  json!([{"at":t(0),"input":t(0)},{"at":t(1),"input":t(2)},
    {"at":t(2),"input":t(2),"speed":0.},{"at":t(4),"input":t(4),"speed":2.}])
}
fn fixture() -> Project {
  let size = json!({"width":640,"height":360});
  let full = json!({"start":t(0),"duration":t(4)});
  edit(&Project::default(),json!([
    {"op":"create","id":"rush","name":"Approach","object":{"kind":"media","media":{"kind":"video","duration":t(12),"has_audio":true,"size":size},"path":"turn.mp4"}},
    {"op":"create","id":"select","name":"Turn","object":{"kind":"clip","source":"rush","span":{"start":t(1),"duration":t(8)}}},
    {"op":"create","id":"raw","name":"Profile","object":{"kind":"shot","source":"select","size":size,"duration":t(4),"offset":t(1),
      "time_map":ramp(),"motion":{"kind":"inline","animation":{"duration":t(4),"channels":[{"property":"zoom","keys":[
        {"at":t(0),"value":1.},{"at":t(4),"value":2.}
      ]}]}}}},
    {"op":"create","id":"film","name":"Run","object":{"kind":"sequence","size":size,"frame_duration":ms(40),
      "shots":[{"id":"one","shot":"raw"},{"id":"two","shot":"raw"}],
      "audio":[{"id":"score","source":"rush","span":{"start":t(0),"duration":t(8)},"gain":0.7}]}},
    {"op":"create","id":"insert","name":"Replay","object":{"kind":"clip","source":"raw","span":full}}
  ])).unwrap()
}

#[test]
fn a_hold_keeps_the_taking_camera_and_score_moving_and_has_one_entry() {
  let p = fixture();
  let film = id("film");
  let at = |time| p.frame(&film, time).unwrap();
  assert_eq!(at(ms(500)).sources()[0].at, t(3));
  let a = at(t(1));
  let b = at(ms(1500));
  assert_eq!(a.sources()[0].at, t(4));
  assert_eq!(a.sources()[0].at, b.sources()[0].at);
  assert!(a.picture.camera.zoom < b.picture.camera.zoom);
  assert_eq!(b.audio[0].input.at, ms(1500));
  assert_eq!(at(t(3)).sources()[0].at, ms(4500));
  assert_eq!(at(t(4)).sources()[0].at, t(2));
  let shot = p.shot(&id("raw")).unwrap();
  assert!(shot.timing(ms(1300)).unwrap().holding);
  assert!(!shot.timing(t(2)).unwrap().holding);
  assert_eq!(shot.timing(t(3)).unwrap().speed, 1.);
  let found = p.occurrences(&id("rush")).unwrap();
  let uses: Vec<_> = found.iter().filter(|u| u.shot.is_some()).collect();
  assert_eq!(uses.len(), 2);
  for (n, u) in uses.iter().enumerate() {
    let start = t(n as u64 * 4);
    assert_eq!(
      u.sequence_time(t(4)).unwrap(),
      Some(start.plus(t(1)).unwrap())
    );
    assert_eq!(
      u.sequence_time(ms(4500)).unwrap(),
      Some(start.plus(t(3)).unwrap())
    );
    assert_eq!(u.sequence_time(t(6)).unwrap(), None);
    assert_eq!(
      u.input_time(start.plus(ms(1500)).unwrap()).unwrap(),
      Some(t(4))
    );
    assert_eq!(u.input_time(start.plus(t(4)).unwrap()).unwrap(), None);
  }
}

#[test]
fn retiming_a_layer_through_a_virtual_clip_composes_clocks_in_both_directions() {
  let p = fixture();
  let size = json!({"width":640,"height":360});
  let q=edit(&p,json!([
    {"op":"create","id":"stage","name":"Playback","object":{"kind":"scene_2d","size":size,"duration":t(4),"layers":[
       {"id":"monitor","source":"insert","span":{"start":t(2),"duration":t(2)},"transform":{"width":640,"height":360}}
    ]}},
    {"op":"set_time_map","id":"stage","layer":"monitor","time_map":scale(2,4)},
    {"op":"create","id":"master","name":"Close","object":{"kind":"shot","source":"stage","size":size,"duration":t(4),"time_map":ramp()}},
    {"op":"create","id":"nested","name":"Finish","object":{"kind":"sequence","size":size,"frame_duration":ms(40),
       "shots":[{"id":"final","shot":"master"}]}}
  ])).unwrap();
  let film = id("nested");
  let counts = q.source_uses(None).unwrap();
  let scoped = q.source_uses(Some(&film)).unwrap();
  assert_eq!(counts.count(&id("rush")), 4);
  assert_eq!(counts.count(&id("select")), 3);
  assert_eq!(scoped.count(&id("select")), 1);
  for (source, e) in q.entries() {
    if matches!(&e.object, Object::Sequence(_)) {
      continue;
    }
    let rows = q.occurrences(source).unwrap();
    assert_eq!(counts.count(source), rows.len());
    assert_eq!(
      scoped.count(source),
      rows.iter().filter(|o| o.sequence == film).count()
    );
  }
  let index = SourceIndex::new(&q);
  let filter = SourceFilter {
    usage: Some(SourceUsage::Used),
    sequence: Some(film.clone()),
    ..Default::default()
  };
  let query = SearchTerms::default();
  assert!(
    index
      .select(&query, &filter, SourceOrder::Uses, None)
      .is_err()
  );
  assert!(
    index
      .select(&query, &filter, SourceOrder::Uses, Some(&counts))
      .is_err()
  );
  let selected = index
    .select(&query, &filter, SourceOrder::Uses, Some(&scoped))
    .unwrap();
  assert_eq!(selected.len(), 6);
  let shots = selected
    .iter()
    .filter(|h| h.scope == SourceScope::Shots)
    .map(|h| h.id.as_str())
    .collect::<Vec<_>>();
  assert_eq!(shots, ["master", "raw"]);
  let found = selected.iter().find(|h| h.id == &id("insert")).unwrap();
  assert_eq!(found.facts.content, SourceType::Shot);
  assert_eq!(found.uses, Some(1));

  let found = q.occurrences(&id("rush")).unwrap();
  let u = found.iter().find(|u| u.sequence == film).unwrap();
  assert_eq!(
    u.span,
    Span {
      start: t(1),
      duration: t(3)
    }
  );
  assert_eq!(u.offset, t(2));
  assert_eq!(u.layers, [id("monitor")]);
  let inputs = q.input_occurrences(&id("rush")).unwrap();
  let mapped = inputs.iter().find(|item| item.route == *u).unwrap();
  assert_eq!(
    mapped.input_window,
    Some(SampleWindow {
      start: t(2),
      end: t(6),
      includes_end: false,
    })
  );
  assert_eq!(u.sequence_time(t(4)).unwrap(), Some(t(3)));
  for i in 0..100 {
    let sample = ms(i * 40);
    let picture = q.frame(&film, sample).unwrap();
    let value = picture.sources().first().map(|p| p.at);
    assert_eq!(u.input_time(sample).unwrap(), value);
    if let Some(input) = value {
      let returned = u.sequence_time(input).unwrap().unwrap();
      assert!(returned <= sample.plus(Time::new(1, 1_000_000).unwrap()).unwrap());
      let actual = q.frame(&film, returned).unwrap().sources()[0].at;
      assert!((actual.as_seconds() - input.as_seconds()).abs() < 1e-7);
    }
  }
}

#[test]
fn bad_curves_and_holding_the_exclusive_end_are_atomic_errors() {
  let p = fixture();
  let apply = |curve: Value| {
    edit(
      &p,
      json!([{"op":"set_time_map","id":"raw","time_map":curve}]),
    )
  };
  for curve in [
    scale(3, 4),
    scale(4, 8),
    scale(4, 9),
    json!([{"at":t(0),"input":t(1)},{"at":t(4),"input":t(4)}]),
    json!([{"at":t(0),"input":t(0)},{"at":t(2),"input":t(3)},{"at":t(4),"input":t(2)}]),
    json!([{"at":t(0),"input":t(0)},{"at":t(2),"input":t(7)},{"at":t(4),"input":t(7)}]),
    json!([{"at":t(0),"input":t(0),"speed":10.},{"at":t(4),"input":t(4)}]),
    json!([{"at":t(0),"input":t(0),"speed":0.5},{"at":t(4),"input":t(0)}]),
  ] {
    assert!(apply(curve.clone()).is_err(), "{curve}");
  }
  let held = apply(scale(4, 0)).unwrap();
  let u = held.occurrences(&id("select")).unwrap().remove(0);
  assert_eq!(u.sequence_time(t(1)).unwrap(), Some(t(0)));
  assert_eq!(u.sequence_time(ms(1001)).unwrap(), None);
  assert_eq!(
    held.picture(&id("raw"), ms(3999)).unwrap().sources()[0].at,
    t(2)
  );
  let straight = apply(json!([])).unwrap();
  let c = p.component_changes(&straight);
  assert_eq!(c.len(), 1);
  assert_eq!(c[0].at.part, Part::TimeMap);
  assert_eq!(
    straight.picture(&id("raw"), t(3)).unwrap().sources()[0].at,
    t(5)
  );
  assert_eq!(p, fixture());
}

#[test]
fn exact_fractional_rates_and_quantized_ramps_share_the_same_endpoints() {
  let clock = |n: u64| Time::new(n * 1001, 30_000).unwrap();
  let constant: TimeMap = serde_json::from_value(json!([
    {"at":t(0),"input":t(0)},{"at":clock(60),"input":clock(45)}
  ]))
  .unwrap();
  for i in 0..=60 {
    let p = constant.sample(clock(i)).unwrap();
    assert_eq!(p.speed, 0.75);
    assert_eq!(p.input, Time::new(i * 1001, 40_000).unwrap());
    assert_eq!(constant.first_at(p.input).unwrap(), Some(clock(i)));
  }
  let curved: TimeMap = serde_json::from_value(json!([
    {"at":t(0),"input":t(0),"speed":0.0},{"at":clock(60),"input":clock(45),"speed":0.0}
  ]))
  .unwrap();
  let mut previous = t(0);
  for i in 0..600 {
    let at = Time::new(i * 1001, 300_000).unwrap();
    let p = curved.sample(at).unwrap();
    assert!(p.input >= previous && p.input < clock(45));
    let first = curved.first_at(p.input).unwrap().unwrap();
    assert!((first.as_seconds() - at.as_seconds()).abs() < 1e-6);
    assert!(curved.sample(first).unwrap().input >= p.input);
    previous = p.input;
  }
  assert_eq!(curved.sample(clock(60)).unwrap().input, clock(45));
}

#[test]
fn a_ramp_over_a_trim_with_an_unrelated_clock_never_skips_a_frame() {
  let tick = Time::new(1, 27_000_000).unwrap();
  let map: TimeMap = serde_json::from_value(json!([
    {"at":t(0),"input":t(0),"speed":0.},
    {"at":t(4),"input":t(4),"speed":0.}
  ]))
  .unwrap();
  let tick_27 = tick.as_seconds();
  let mut precision_limited = 0;
  for i in 0..96 {
    let at = Time::new(i * 1001, 24000).unwrap();
    let raw = map.sample(at).unwrap().input;
    let input = map.with_offset(at, tick).unwrap().input;
    if let Ok(exact) = raw.plus(tick) {
      assert_eq!(input, exact);
    } else {
      precision_limited += 1;
      let error = raw.as_seconds() + tick_27 - input.as_seconds();
      assert!((-1e-15..3e-10).contains(&error));
      assert_eq!(
        input.index_of(Time::new(1, 60000).unwrap()).unwrap(),
        ((raw.as_seconds() + tick_27) * 60000.).floor() as u64
      );
    }
  }
  assert!(precision_limited > 0);
}

#[test]
fn continuous_held_intervals_and_directional_rounding_at_mixed_scales() {
  let curve: TimeMap = serde_json::from_value(json!([
    {"at":t(0),"input":t(0),"speed":0.},
    {"at":t(1),"input":t(1),"speed":0.},
    {"at":t(2),"input":t(1)},
    {"at":t(3),"input":t(1),"speed":0.},
    {"at":t(4),"input":t(2),"speed":0.}
  ]))
  .unwrap();
  let profile = curve.sections().next().unwrap();
  assert_eq!(profile.peak(), 1.5);
  for at in [t(1), ms(1584), t(2), ms(2999)] {
    let active = curve.sample(at).unwrap();
    assert_eq!(
      active.interval,
      Some(Span {
        start: t(1),
        duration: t(2)
      })
    );
    assert!(active.holding);
    assert_eq!(active.speed, 0.);
  }
  assert!(!curve.sample(t(3)).unwrap().holding);
  let offset = Time::new(1, 27_000_000).unwrap();
  let v = Time::new(1_000_003, 3_528_000_000).unwrap();
  assert!(v.plus(offset).is_err());
  assert!(v.minus(offset).is_err());
  let down = v.sample_plus(offset).unwrap();
  let up = v.boundary_plus(offset).unwrap();
  assert!(down < up && down.boundary_since(offset).unwrap() <= v);
  assert!(up.sample_since(offset).unwrap() >= v);
  assert_eq!(
    up.minus(down).unwrap(),
    Time::new(1, 3_528_000_000).unwrap()
  );
}

#[test]
fn prepare_only_selected_video_windows_and_keep_the_last_held_sample() -> Result<(), Error> {
  let p = fixture();
  let windows = |a, b, includes_end| SampleWindow {
    start: t(a),
    end: t(b),
    includes_end,
  };
  let rush = id("rush");
  assert!(p.video_windows(&rush).is_err());
  assert!(p.video_windows(&id("film")).is_err());
  assert_eq!(
    p.video_windows(&id("select"))?[&rush],
    [windows(1, 9, false)]
  );
  assert_eq!(p.video_windows(&id("raw"))?[&rush], [windows(2, 6, false)]);
  let size = json!({"width":640,"height":360});
  let layer = |name: &str, source: &str, start: u64, duration: u64, offset: u64| {
    json!({
      "id":name,"source":source,"span":{"start":t(start),"duration":t(duration)},"offset":t(offset),
      "transform":{"width":640,"height":360}
    })
  };
  let mut hidden = layer("disabled", "rush", 0, 4, 5);
  hidden["visible"] = json!(false);
  let q = edit(
    &p,
    json!([
      {"op":"create","id":"hold","name":"Wait","object":{"kind":"clip","source":"raw","span":{"start":t(1),"duration":t(1)}}},
      {"op":"create","id":"trim","name":"Ready","object":{"kind":"clip","source":"raw","span":{"start":t(0),"duration":t(2)}}},
      {"op":"create","id":"scene","name":"Dawn","object":{"kind":"scene_2d","size":size,"duration":t(4),"layers":[
        layer("replay","insert",0,4,0),layer("late","rush",2,2,10),hidden
      ]}},
      {"op":"create","id":"final","name":"Intro","object":{"kind":"shot","source":"scene","size":size,"duration":t(4),
        "time_map":scale(4,2),"post":[
          {"kind":"overlay","layer":layer("cutaway","rush",3,1,8)},
          {"kind":"overlay","layer":layer("overlap","rush",2,1,3)}
        ]}}
    ]),
  )?;
  assert_eq!(q.video_windows(&id("hold"))?[&rush], [windows(4, 4, true)]);
  assert_eq!(q.video_windows(&id("trim"))?[&rush], [windows(2, 4, true)]);
  let final_id = id("final");
  let wanted = q.video_windows(&final_id)?;
  assert_eq!(wanted[&rush], [windows(2, 4, true), windows(8, 9, false)]);
  for i in 0..4000 {
    for input in q.picture(&final_id, ms(i))?.sources() {
      assert!(wanted[&input.media].iter().any(|w| w.contains(input.at)));
    }
  }
  let mut intervals = vec![
    windows(4, 5, false),
    windows(2, 3, false),
    windows(2, 4, true),
    windows(5, 5, true),
    windows(7, 8, false),
  ];
  SampleWindow::merge(&mut intervals);
  assert_eq!(intervals, [windows(2, 5, true), windows(7, 8, false)]);
  assert!(intervals[0].covers(windows(5, 5, true)));
  assert!(!intervals[1].covers(windows(8, 8, true)));
  Ok(())
}

#[test]
fn a_layer_moves_during_held_video_and_a_shot_can_hold_both_clocks() -> Result<(), Error> {
  let size = json!({"width":640,"height":360});
  let p = edit(
    &fixture(),
    json!([
      {"op":"create","id":"stage","name":"Moving picture","object":{"kind":"scene_2d","size":size,"duration":t(5),"layers":[
        {"id":"panel","source":"rush","span":{"start":ms(2500),"duration":t(2)},"offset":t(5),"time_map":[
          {"at":t(0),"input":t(0)},{"at":t(1),"input":t(0)},{"at":t(2),"input":t(1)}
        ],"transform":{"width":640,"height":360},"motion":{"kind":"inline","animation":{"duration":t(2),"channels":[
          {"property":"x","keys":[{"at":t(0),"value":0},{"at":ms(500),"value":90},{"at":t(2),"value":110}]}
        ]}}},
        {"id":"before","source":"rush","span":{"start":ms(0),"duration":ms(500)},"transform":{"width":30,"height":10}}
      ]}},
      {"op":"create","id":"take","name":"Camera","object":{"kind":"shot","source":"stage","size":size,"duration":t(4),"offset":ms(500),"time_map":ramp()}},
      {"op":"create","id":"copy","name":"Another edit","object":{"kind":"sequence","size":size,"frame_duration":ms(40),
        "shots":[{"id":"placement","shot":"take"}]}}
    ]),
  )?;
  let sequence = id("copy");
  let tracks = p.scene_tracks(&sequence, &id("stage"))?;
  assert_eq!(tracks.layers.len(), 2);
  assert!(tracks.layers[1].intervals.is_empty());
  let panel = &tracks.layers[0].intervals[0];
  let layer = &p.get(&id("stage"))?.object.stage().unwrap().layers[0];
  assert_eq!(panel.span.start, t(1));
  assert_eq!(panel.span.duration, t(3));
  assert_eq!(panel.input_start, t(5));
  let positions = panel
    .keys
    .iter()
    .filter(|k| {
      matches!(
        k.source,
        LayerKeySource::Motion {
          property: Property::X
        }
      )
    })
    .map(|k| (k.at, k.terminal))
    .collect::<Vec<_>>();
  assert_eq!(positions, [(t(1), false), (t(3), false), (t(4), true)]);
  for i in 0..4000 {
    let at = ms(i);
    let input = tracks.sample(panel, layer, at)?;
    let frame = p.frame(&sequence, at)?;
    assert_eq!(
      frame.sources().first().map(|s| s.at),
      input.map(|v| v.timing.input)
    );
    if let Some(sample) = input {
      let take = p.shot(&id("take"))?.timing(at)?;
      let local = take.input.sample_since(ms(2500))?;
      let read = layer.timing(local)?;
      assert_eq!(sample.scene_at, take.input);
      assert_eq!(sample.layer_at, local);
      assert_eq!(sample.timing.speed, read.speed * take.speed);
      assert_eq!(sample.timing.holding, read.holding || take.holding);
    }
  }
  let layer_at = |at| tracks.sample(panel, layer, at).unwrap().unwrap();
  assert_eq!(layer_at(ms(1500)).layer_at, t(0));
  assert_eq!(layer_at(t(3)).layer_at, ms(500));
  assert_eq!(layer_at(t(3)).timing.input, t(5));
  assert!(layer_at(t(3)).timing.holding);
  assert!(tracks.sample(panel, layer, t(4))?.is_none());
  Ok(())
}

/// The source bar, reverse lookup and preparation all describe the
/// same clock, including the instant held at a right boundary.
#[test]
fn retained_input_windows_keep_each_placement_and_its_right_boundary() -> Result<(), Error> {
  let project = fixture();
  let expected = |start: Time, end: Time, includes_end: bool| SampleWindow {
    start,
    end,
    includes_end,
  };
  let rush = id("rush");
  let items = project.input_occurrences(&rush)?;
  assert_eq!(items.len(), 3);
  for item in items {
    let input = item.input_window.unwrap();
    if item.route.shot.is_some() {
      assert_eq!(input, expected(t(2), t(6), false));
    } else {
      assert_eq!(input, expected(t(0), t(8), false));
    }
    for n in 0..=200 {
      let at = ms(n * 40);
      assert_eq!(input.contains(at), item.route.sequence_time(at)?.is_some());
    }
  }
  let hold = |end| {
    edit(
      &project,
      json!([{"op":"set_time_map","id":"raw","time_map":[
        {"at":t(0),"input":t(0)},{"at":t(2),"input":t(end)},{"at":t(4),"input":t(end)}
      ]}]),
    )
  };
  for end in [0, 3] {
    let held = hold(end)?;
    let used = held.input_occurrences(&id("select"))?;
    assert_eq!(used.len(), 2);
    for item in used {
      let input = item.input_window.unwrap();
      assert_eq!(input, expected(t(1), t(1 + end), true));
      assert!(item.route.sequence_time(input.end)?.is_some());
      assert!(input.contains(input.end));
      assert!(!input.contains(input.end.plus(ms(1))?));
    }
    let prepared = held.video_windows(&id("raw"))?;
    for item in held
      .input_occurrences(&rush)?
      .iter()
      .filter(|u| u.route.shot.is_some())
    {
      assert_eq!(item.input_window, Some(prepared[&rush][0]));
    }
  }
  Ok(())
}
