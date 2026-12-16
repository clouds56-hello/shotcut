use super::*;
use crate::library::Clip;
use serde_json::json;

#[test]
fn source_and_output_clocks_drive_different_parts_of_a_held_frame() {
  let mut recipe: Recipe = serde_json::from_value(json!({
    "shots":{"a":{
      "camera":{"timebase":"source_ms","keyframes":[
        {"time_ms":1000,"center_x":0.4,"center_y":0.5,"zoom":2},
        {"time_ms":2000,"center_x":0.6,"center_y":0.5,"zoom":2}]},
      "speed":{"keyframes":[{"source_ms":1500,"hold_ms":500}]},
      "grade_keys":[{"time_ms":500,"grade":{"color":{"exposure":0}}},
        {"time_ms":1000,"grade":{"color":{"exposure":2},"filters":{"vignette":1}}}]
    }},"look":{"grade_keys":[
      {"time_ms":100,"grade":{"color":{"saturation":0.1}}},
      {"time_ms":300,"grade":{"color":{"saturation":0.3}}}]}
  }))
  .unwrap();
  let timeline = recipe.timeline([("a", 1000..2000)]).unwrap();
  assert_eq!(timeline.duration_ms(), 1500);
  let source = timeline.sample(750.).first;
  assert!(source.frozen);
  let layer = recipe.layer("a", source.source_ms, 750.);
  assert_eq!(layer.camera.center_x, 0.5);
  assert_eq!(layer.grade.color.exposure, 1.);
  assert_eq!(layer.grade.filters.vignette, 0.5);
  assert_eq!(recipe.grade(200.).color.saturation, 0.2);
  recipe.shots.get_mut("a").unwrap().bypass = Bypass {
    color: true,
    camera: true,
    speed: true,
    filters: false,
  };
  let layer = recipe.layer("a", source.source_ms, 750.);
  assert_eq!(layer.camera, Default::default());
  assert_eq!(layer.grade.color, Default::default());
  assert_eq!(layer.grade.filters.vignette, 0.5);
  assert_eq!(
    recipe.timeline([("a", 1000..2000)]).unwrap().duration_ms(),
    1000
  );
}

#[test]
fn follow_uses_only_visible_guides_and_preserves_the_advisory_path() {
  let clip:Clip=serde_json::from_value(json!({
    "schema_version":1,"source_collection":"test","segment_id":"turn","source_file":"turn.mp4",
    "start_ms":1000,"end_ms":4000,"description":"turn","image_quality":{"score":4,"reason":"clear"},
    "recommended_camera_path":{"schema_version":1,"timebase":"source_ms",
      "framing_guides":[{"time_ms":1000,"visible":false},{"time_ms":2000,"x":0.65,"top_y":0.4,"bottom_y":0.6}],
      "keyframes":[{"time_ms":1000,"center_x":0.5,"center_y":0.5,"zoom":1.1,"zoom_range":[1,2]}]}
  })).unwrap();
  let raw = recommend(&clip, None).unwrap();
  let intent = serde_json::from_value(
    json!({"target_x":0.4,"target_y":0.5,"anchor":0.5,"zoom":2,"dead_zone":0}),
  )
  .unwrap();
  let follow = recommend(&clip, Some(intent)).unwrap();
  assert_eq!(guides(&clip)[0], (1000, None));
  assert_eq!(follow.at(1000., 0.), raw.at(1000., 0.));
  let pose = follow.at(2000., 0.);
  assert!((0.5 + (0.65 - pose.center_x) * pose.zoom - 0.4).abs() < 1e-6);
  assert_eq!(recommend(&clip, None).unwrap(), raw);
}

#[test]
fn camera_rejects_edge_crossings_and_constrains_intermediate_rotation() {
  let path: CameraPath = serde_json::from_value(
    json!({"timebase":"shot_ms","interpolation":"monotone","keyframes":[
      {"time_ms":0,"center_x":0.5,"center_y":0.5,"zoom":1},
      {"time_ms":1000,"center_x":0.5,"center_y":0.5,"zoom":1,"roll_deg":180}
    ]}),
  )
  .unwrap();
  path.validate().unwrap();
  for t in 0..1001 {
    path.at(10000., t as f64).validate().unwrap()
  }
  assert!(path.at(0., 500.).zoom > 1.7);
  let bad: Recipe = serde_json::from_value(json!({"shots":{"a":{"camera":{"keyframes":[
    {"time_ms":0,"center_x":0.1,"center_y":0.5,"zoom":2}
  ]}}}}))
  .unwrap();
  assert!(bad.timeline([("a", 0..1000)]).is_err());
}

#[test]
fn reordering_prunes_only_detached_transitions() {
  let mut recipe: Recipe = serde_json::from_value(json!({"shots":{"b":{"filters":{"grain":0.2}}},
    "transitions":[{"from":"a","to":"b","kind":"whip","duration_ms":150},
    {"from":"b","to":"c","kind":"blur","duration_ms":100}]}))
  .unwrap();
  assert!(
    recipe
      .timeline([("a", 0..500), ("b", 100..350), ("c", 400..900)])
      .is_err()
  );
  recipe.retain(&["b".into(), "c".into(), "a".into()]);
  assert_eq!(recipe.transitions.len(), 1);
  assert_eq!(
    recipe
      .timeline([("b", 0..500), ("c", 0..500), ("a", 0..500)])
      .unwrap()
      .duration_ms(),
    1400
  );
  recipe.retain(&["c".into(), "a".into()]);
  assert!(recipe.is_empty());
}

#[test]
fn a1_defaults_leave_older_recipes_unchanged_and_invalid_gains_are_rejected() {
  let mut recipe: Recipe =
    serde_json::from_value(json!({"shots":{"take":{"speed":{"rate":2.}}}})).unwrap();
  assert!(recipe.audio("take").is_default());
  assert_eq!(recipe.audio("new").amplitude(), 1.);
  assert!(
    serde_json::to_value(&recipe).unwrap()["shots"]["take"]
      .get("audio")
      .is_none()
  );
  for gain in [f64::NAN, -60.1, 12.1, f64::INFINITY] {
    recipe.shots.get_mut("take").unwrap().audio.gain_db = gain;
    assert!(recipe.timeline([("take", 100..600)]).is_err());
  }
  for gain in [-60., 0., 12.] {
    recipe.shots.get_mut("take").unwrap().audio.gain_db = gain;
    assert!(recipe.timeline([("take", 100..600)]).is_ok());
  }
  recipe.shots.get_mut("take").unwrap().audio.muted = true;
  assert_eq!(recipe.audio("take").amplitude(), 0.);
  assert!(serde_json::from_value::<ShotEffects>(json!({"audio":{"gain":0.5}})).is_err());
}

#[test]
fn audio_inspector_balance_keeps_existing_json_and_attenuates_the_opposite_channel() {
  let stored = json!({"gain_db":-5.25,"muted":true});
  let old: ClipAudio = serde_json::from_value(stored.clone()).unwrap();
  assert_eq!(old.balance, 0);
  assert_eq!(serde_json::to_value(old).unwrap(), stored);
  assert_eq!(old.stereo(), [0., 0.]);
  let mut recipe = Recipe::default();
  for (balance, expected) in [
    (-100, [1., 0.]),
    (-25, [1., 0.75]),
    (0, [1., 1.]),
    (50, [0.5, 1.]),
    (100, [0., 1.]),
  ] {
    recipe.shots.entry("take".into()).or_default().audio.balance = balance;
    assert_eq!(recipe.audio("take").stereo(), expected);
    assert!(recipe.timeline([("take", 100..600)]).is_ok());
  }
  for balance in [-101, 101, i16::MIN] {
    recipe.shots.get_mut("take").unwrap().audio.balance = balance;
    assert!(recipe.timeline([("take", 100..600)]).is_err());
  }
}

#[test]
fn transition_curve_preserves_legacy_edits_and_music_timing() {
  let old = json!({"from":"a","to":"b","kind":"dissolve","duration_ms":400});
  let linear: Recipe = serde_json::from_value(json!({"transitions":[old]})).unwrap();
  assert_eq!(json!(&linear)["transitions"][0], old);
  let mut shaped = linear.clone();
  shaped.transitions[0].curve = TransitionCurve::IN;
  assert!(linear.same_overlaps(&shaped));
  let sequence = |r: &Recipe| r.timeline([("a", 0..1800), ("b", 2500..3900)]).unwrap();
  let (a, b) = (sequence(&linear), sequence(&shaped));
  assert_ne!(json!(&a), json!(&b));
  assert!(json!(&a)[0][2].get("curve").is_none());
  assert_eq!(json!(&b)[0][2]["curve"], "ease_in");
  let point = b.edit_point(0).unwrap();
  assert_eq!(point.standard().curve, TransitionCurve::IN);
  assert_eq!(
    point.aligned(Alignment::Center, false).unwrap().curve,
    TransitionCurve::IN
  );
  for t in [1399., 1400., 1500., 1600., 1733., 1800.] {
    let (before, after) = (a.sample(t), b.sample(t));
    assert_eq!(before.first, after.first);
    assert_eq!(before.second, after.second);
    assert_eq!(before.progress, after.progress);
    assert_eq!(before.video_progress(), after.progress);
    assert!((after.video_progress() - after.progress.powi(2)).abs() < 1e-12);
  }
  shaped.transitions[0].duration_ms += 1;
  assert!(!linear.same_overlaps(&shaped));
  let cut = Transition {
    curve: TransitionCurve::OUT,
    ..Default::default()
  };
  assert!(cut.validate().is_err());
}
