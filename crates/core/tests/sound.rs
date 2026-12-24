use review_core::*;
use serde_json::{Value, json};

fn id(s: &str) -> Id {
  s.parse().unwrap()
}
fn ms(n: u64) -> Time {
  Time::millis(n)
}
fn apply(p: &Project, ops: Value) -> Result<Project, Error> {
  p.edit(&serde_json::from_value::<Vec<Edit>>(ops).unwrap())
}

fn project() -> Project {
  let size = json!({"width":160,"height":90});
  apply(&Project::default(),json!([
    {"op":"create","id":"original","name":"Ride","object":{"kind":"media","path":"ridge.mp4","media":{"kind":"video","duration":ms(13000),"has_audio":true,"size":size}}},
    {"op":"create","id":"select","name":"Bells","object":{"kind":"clip","source":"original","span":{"start":ms(3000),"duration":ms(8000)}}},
    {"op":"create","id":"wide","name":"View","object":{"kind":"shot","source":"original","size":size,"duration":ms(8000)}},
    {"op":"create","id":"film","name":"On the lift","object":{"kind":"sequence","size":size,"frame_duration":ms(40),
      "shots":[{"id":"one","shot":"wide"}],"audio":[
        {"id":"score","source":"select","span":{"start":ms(1000),"duration":ms(4000)},"offset":ms(1000),"gain":0.8},
        {"id":"voice","source":"original","span":{"start":ms(2000),"duration":ms(2000)},"offset":ms(10000),"gain":0.5}
    ]}}
  ])).unwrap()
}

fn volume(keys: Value, clock: &str) -> Value {
  json!({"op":"set_mix","id":"film","placement":"score","balance":-0.5,
    "envelope":{"clock":clock,"keys":keys}})
}

#[test]
fn a_recording_curve_keeps_the_phrase_when_the_trim_changes() {
  let base = project();
  let film = id("film");
  let change = volume(
    json!([
      {"at":ms(3000),"value":0.,"easing":"smooth"},
      {"at":ms(5000),"value":1.,"easing":"hold"},
      {"at":ms(6000),"value":0.25},
      {"at":ms(7000),"value":0.75}
    ]),
    "recording",
  );
  let p = apply(&base, json!([change])).unwrap();
  let at = |p: &Project, t| p.audio(&film, ms(t)).unwrap();
  assert!(at(&p, 999).is_empty());
  assert_eq!(at(&p, 1000)[0].channels, [0.4, 0.2]);
  assert_eq!(at(&p, 1500)[0].gain, 0.8 * 0.84375);
  let voices = at(&p, 2999);
  assert_eq!(voices.len(), 2);
  assert_eq!(voices[0].input.at, ms(5999));
  assert_eq!(voices[0].channels, [0.8, 0.4]);
  assert_eq!(voices[1].channels, [0.5, 0.5]);
  assert_eq!(at(&p, 3000)[0].gain, 0.2);
  assert_eq!(at(&p, 3500)[0].gain, 0.4);
  assert!(at(&p, 5000).is_empty());
  let q = apply(
    &p,
    json!([{"op":"set_sound_input","id":"film","placement":"score","offset":ms(2000)}]),
  )
  .unwrap();
  assert_eq!(at(&q, 2000)[0].channels, [0.2, 0.1]);
  let s = q.sound_regions(&film).unwrap();
  assert_eq!(s[0].curve_start(), ms(5000));
  assert_eq!(s[0].level(ms(1000)).unwrap(), [0.2, 0.1]);
  assert_eq!(q.frame(&film, ms(2500)).unwrap().audio, at(&q, 2500));
  assert_eq!(p.component_changes(&q).len(), 1);
  assert_eq!(p.component_changes(&q)[0].at.part, Part::SoundInput);
  assert_eq!(base.component_changes(&p).len(), 2);
}

#[test]
fn local_fade_follows_placement_and_can_be_cleared_without_changing_balance() {
  let film = id("film");
  let change = volume(
    json!([{"at":ms(0),"value":0.},{"at":ms(4000),"value":1.}]),
    "placement",
  );
  let p = apply(
    &project(),
    json!([
      change,{"op":"set_sound_input","id":"film","placement":"score","offset":ms(3000),
        "span":{"start":ms(500),"duration":ms(4000)}}
    ]),
  )
  .unwrap();
  assert_eq!(p.audio(&film, ms(2500)).unwrap()[0].channels, [0.4, 0.2]);
  let q = apply(
    &p,
    json!([{"op":"set_mix","id":"film","placement":"score","envelope":{"keys":[]}}]),
  )
  .unwrap();
  assert_eq!(q.audio(&film, ms(2500)).unwrap()[0].channels, [0.8, 0.4]);
  let difference = p.component_changes(&q);
  assert_eq!(difference.len(), 1);
  assert_eq!(difference[0].at.part, Part::Envelope);
  assert_eq!(
    q.component_uses(&difference[0].at).unwrap()[0].placement,
    id("score")
  );
}

#[test]
fn low_cut_follows_one_sound_and_merges_independently_of_gain() {
  let base = project();
  let film = id("film");
  let score = id("score");
  let cut = |hz| json!({"op":"set_mix","id":"film","placement":"score","low_cut_hz":hz});
  let bypassed = serde_json::to_value(base.sound_region(&film, &score).unwrap()).unwrap();
  assert!(bypassed.get("low_cut_hz").is_none());
  for hz in [20, 175, 500] {
    let edited = apply(&base, json!([cut(hz)])).unwrap();
    let region = edited.sound_region(&film, &score).unwrap();
    assert_eq!(region.low_cut_hz, hz);
    assert_eq!(region.source.at, ms(4000));
    let sounds = edited.frame(&film, ms(2000)).unwrap().audio;
    assert_eq!(sounds[0].low_cut_hz, hz);
    assert_eq!(sounds[1].low_cut_hz, 0);
    assert_eq!(
      edited
        .source_sound(&id("select"))
        .unwrap()
        .unwrap()
        .low_cut_hz,
      0
    );
    let changes = base.component_changes(&edited);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].at.part, Part::LowCut);
    assert_eq!(
      edited.component_uses(&changes[0].at).unwrap()[0].placement,
      score
    );
    assert_eq!(apply(&edited, json!([cut(0)])).unwrap(), base);
  }
  let working = apply(&base, json!([cut(175)])).unwrap();
  let other = apply(
    &base,
    json!([{"op":"set_mix","id":"film","placement":"score","gain":0.4}]),
  )
  .unwrap();
  let merged = base
    .reconcile(&working, &other, &[])
    .unwrap()
    .preview
    .unwrap();
  let sound = merged.sound_region(&film, &score).unwrap();
  assert_eq!(sound.gain, 0.4);
  assert_eq!(sound.low_cut_hz, 175);
  let competing = apply(&other, json!([cut(80)])).unwrap();
  assert_eq!(
    base
      .reconcile(&working, &competing, &[])
      .unwrap()
      .unresolved,
    1
  );
}

#[test]
fn invalid_volume_edits_do_not_change_the_soundtrack() {
  let p = project();
  for bad in [
    volume(json!([{"at":ms(0),"value":-1}]), "placement"),
    volume(json!([{"at":ms(4001),"value":1}]), "placement"),
    volume(json!([{"at":ms(13001),"value":1}]), "recording"),
    volume(
      json!([{"at":ms(100),"value":1},{"at":ms(100),"value":0.5}]),
      "placement",
    ),
    json!({"op":"set_mix","id":"film","placement":"score","balance":1.01}),
    json!({"op":"set_mix","id":"film","placement":"score","low_cut_hz":19}),
    json!({"op":"set_mix","id":"film","placement":"score","low_cut_hz":501}),
    json!({"op":"set_mix","id":"film","placement":"score"}),
    json!({"op":"set_mix","id":"film","placement":"one","gain":0}),
    json!({"op":"set_sound_input","id":"film","placement":"score","offset":ms(5000)}),
  ] {
    assert!(
      apply(
        &p,
        json!([{"op":"set_mix","id":"film","placement":"voice","gain":0},bad])
      )
      .is_err()
    );
  }
  assert_eq!(p, project());
}

#[test]
fn index_preserves_mix_order_through_ten_thousand_edits_and_a_long_bed() {
  let spans: Vec<_> = (0..10001)
    .map(|n| {
      if n == 75 {
        Span {
          start: ms(0),
          duration: ms(100_000),
        }
      } else {
        Span {
          start: ms((n * 419 % 10000) * 10),
          duration: ms(47),
        }
      }
    })
    .collect();
  let index = SoundIndex::new(spans.iter().copied()).unwrap();
  let mut out = vec![];
  for t in [0, 1, 10, 47, 860, 1974, 83000, 99999, 100000, 100100] {
    let start = ms(t);
    let end = ms(t + 31);
    let expected = |last| {
      spans
        .iter()
        .enumerate()
        .filter_map(|(i, s)| (s.start < last && s.end().unwrap() > start).then_some(i))
        .collect::<Vec<_>>()
    };
    assert_eq!(index.at(start), expected(ms(t + 1)));
    index.during(start..end, &mut out);
    assert_eq!(out, expected(end));
    index.during(start..start, &mut out);
    assert!(out.is_empty());
  }
}

#[test]
fn reconcile_fader_and_trim_then_resolve_only_a_competing_curve() {
  let p = project();
  let score = id("score");
  let film = id("film");
  let curve = |to: f64, clock: &str| {
    volume(
      json!([{"at":ms(0),"value":1.},{"at":ms(4000),"value":to}]),
      clock,
    )
  };
  let working = apply(&p, json!([curve(0.2, "recording")])).unwrap();
  let published = apply(
    &p,
    json!([
      {"op":"set_sound_input","id":"film","placement":"score","offset":ms(0)},
      {"op":"set_mix","id":"film","placement":"score","gain":0.25}
    ]),
  )
  .unwrap();
  let review = p.reconcile(&working, &published, &[]).unwrap();
  assert_eq!(review.unresolved, 0);
  assert_eq!(review.changes.len(), 4);
  let result = review.preview.unwrap();
  let region = result.sound_region(&film, &score).unwrap();
  assert_eq!(region.source.at, ms(3000));
  assert_eq!(region.balance, -0.5);
  assert_eq!(region.gain, 0.25);
  assert_eq!(region.envelope.clock, VolumeClock::Recording);
  assert!((region.level(ms(0)).unwrap()[0] - 0.10).abs() < 1e-12);
  assert!(result.sound_region(&film, &id("missing")).is_err());
  assert!(result.sound_region(&score, &film).is_err());
  let other = apply(&published, json!([curve(0.9, "recording")])).unwrap();
  let review = p.reconcile(&working, &other, &[]).unwrap();
  assert_eq!(review.unresolved, 1);
  assert!(review.preview.is_none());
  let at = Address {
    object: film.clone(),
    item: Some(score.clone()),
    part: Part::Envelope,
  };
  let keep = Resolution {
    at,
    take: Side::Working,
  };
  let resolved = p
    .reconcile(&working, &other, &[keep])
    .unwrap()
    .preview
    .unwrap();
  assert_eq!(resolved.sound_region(&film, &score).unwrap(), region);

  let shorter=apply(&published,json!([
    {"op":"set_sound_input","id":"film","placement":"score","span":{"start":ms(1000),"duration":ms(2000)}}
  ])).unwrap();
  let long = apply(&p, json!([curve(0.2, "placement")])).unwrap();
  let conflict = p.reconcile(&long, &shorter, &[]).unwrap();
  assert!(conflict.preview.is_none());
  let message = conflict.problem.unwrap();
  assert!(
    message.contains("score") && message.contains("volume key"),
    "{message}"
  );
}
