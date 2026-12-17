use super::*;

fn cut(order: &[&str]) -> Edit {
  let shots = order
    .iter()
    .map(|id| {
      json!({
        "shot_id":id,"segment_id":"shared","source_collection":"set","source_file":"source.mov",
        "source_start_ms":0,"source_end_ms":2000,"start_ms":0,"end_ms":1000
      })
    })
    .collect::<Vec<_>>();
  serde_json::from_value(json!({
    "schema_version":1,"sequence_id":"cut","resume":{"playhead":{"tape_ms":0}},"shots":shots
  }))
  .unwrap()
}

#[test]
fn removed_occurrences_do_not_reset_settings_or_move_their_neighbors() {
  let mut before = cut(&["a", "middle shot", "b"]);
  before
    .effects
    .shots
    .entry("middle shot".to_string())
    .or_default()
    .audio
    .muted = true;
  let after = cut(&["a", "b"]);
  let (lines, groups) = describe(&before, &after).unwrap();
  assert_eq!(lines, ["Removed shot   middle shot"]);
  assert_eq!(groups.len(), 1);
  assert_eq!(groups[0].before_ms, Some(1500));
  assert_eq!(groups[0].after_ms, None);
  let (lines, groups) = describe(&after, &before).unwrap();
  assert_eq!(lines, ["Added shot   middle shot"]);
  assert_eq!(groups[0].before_ms, None);
  assert_eq!(groups[0].after_ms, Some(1500));
}

#[test]
fn moved_and_muted_occurrence_stays_in_one_group_across_two_output_clocks() {
  let a = cut(&["a", "b", "c"]);
  let mut b = cut(&["b", "c", "a"]);
  b.effects.shots.entry("a".into()).or_default().audio.muted = true;
  let (lines, groups) = describe(&a, &b).unwrap();
  assert_eq!(groups.len(), 1);
  let g = &groups[0];
  assert_eq!(g.lines, 0..2);
  assert_eq!(g.before_ms, Some(500));
  assert_eq!(g.after_ms, Some(2500));
  assert!(lines[0].contains("Moved a"));
  assert!(lines[1].contains("Muted"));
}

#[test]
fn placements_and_shots_with_the_same_id_have_independent_intervals() {
  let mut edit = cut(&["item", "second"]);
  let mut before = edit.clone();
  before.effects.scene = Some(Box::new(
    serde_json::from_value(json!({"tracks":[{
      "id":"foreground","placements":[{"id":"item","start_ms":800,"end_ms":1500,
      "source":{"kind":"clip","clip_id":"shared"}}]
    }]}))
    .unwrap(),
  ));
  edit.effects = before.effects.clone();
  edit
    .effects
    .shots
    .entry("item".into())
    .or_default()
    .audio
    .muted = true;
  edit.effects.scene.as_mut().unwrap().tracks[0].placements[0].end_ms = 1900;
  let (lines, groups) = describe(&before, &edit).unwrap();
  assert_eq!(summary(&groups, &lines), "1 shot · 1 layer");
  for group in groups {
    let times = (group.before_ms, group.after_ms);
    match group.subject {
      Subject::Shot { id } if id == "item" => assert_eq!(times, (Some(500), Some(500))),
      Subject::Placement { id } if id == "item" => assert_eq!(times, (Some(1150), Some(1350))),
      other => panic!("{other:?}"),
    }
  }
}

#[test]
fn scene_keys_match_on_local_time_and_jump_on_each_output_clock() {
  let mut a = cut(&["x", "y"]);
  a.effects.scene=Some(Box::new(serde_json::from_value(json!({
    "camera_keys":[{"time_ms":1400,"camera":{"x":0.496}}],
    "primary":{"keys":[{"time_ms":2000,"pose":{"x":0.25}}]},
    "tracks":[{"id":"top","placements":[{"id":"moving","start_ms":200,"end_ms":1000,
      "source":{"kind":"solid","color":[1,0,0,1]},
      "time":{"keys":[{"time_ms":180,"source_ms":60}]},
      "surface":{"keys":[{"time_ms":200,"pose":{"glow":0.75}},{"time_ms":800,"pose":{"rotation":[0,0,-12]}}]}
    }]}]
  })).unwrap()));
  let mut b = a.clone();
  let stage = b.effects.scene.as_mut().unwrap();
  let p = &mut stage.tracks[0].placements[0];
  p.start_ms += 450;
  p.end_ms += 450;
  let (_, groups) = describe(&a, &b).unwrap();
  assert_eq!(groups.len(), 1);
  assert!(groups[0].key.is_none());
  let stage = b.effects.scene.as_mut().unwrap();
  stage.camera_keys[0].camera.x = 0.496175;
  stage.primary.keys.clear();
  let p = &mut stage.tracks[0].placements[0];
  p.time.keys[0].source_ms = 96;
  p.surface.keys[1].pose.rotation[2] = -18.75;
  let (lines, groups) = describe(&a, &b).unwrap();
  assert_eq!(summary(&groups, &lines), "1 layer · 4 keys");
  assert!(lines.iter().any(|l| l.contains("0.496 → 0.496175")));
  assert!(lines.iter().any(|l| l.contains("-12° → -18.75°")));
  let find = |kind: &str, local: u64| {
    groups
      .iter()
      .map(|g| json!(g))
      .find(|g| g["key"]["curve"] == kind && g["key"]["local_ms"] == local)
      .unwrap()
  };
  let pose = find("pose", 800);
  assert_eq!(pose["before_ms"], 999);
  assert_eq!(pose["after_ms"], 1449);
  assert_eq!(pose["key"]["before_key_ms"], 1000);
  assert_eq!(pose["key"]["after_key_ms"], 1450);
  assert_eq!(pose["key"]["fields"][0]["field"], "rotation_z");
  let camera = find("camera", 1400);
  assert_eq!(camera["before_ms"], 1400);
  assert_eq!(camera["after_ms"], 1400);
  let primary = find("pose", 2000);
  assert_eq!(primary["kind"], "primary");
  assert_eq!(primary["after_ms"], 1999);
  assert!(primary["key"]["after_key_ms"].is_null());
  let time = find("time", 180);
  assert_eq!(time["before_ms"], 380);
  assert_eq!(time["after_ms"], 830);
  assert_eq!(time["key"]["before_source_ms"], 60);
  assert_eq!(time["key"]["after_source_ms"], 96);
  let mut shortened = b.clone();
  shortened.effects.scene.as_mut().unwrap().tracks[0].placements[0].end_ms = 1050;
  let (_, groups) = describe(&a, &shortened).unwrap();
  let pose = groups
    .iter()
    .find(|g| g.key.as_ref().is_some_and(|k| k.local_ms == 800))
    .unwrap();
  assert_eq!(pose.before_ms, Some(999));
  assert_eq!(pose.after_ms, None);
}

#[test]
fn inserting_and_removing_keys_compares_the_evaluated_value() {
  let mut a = cut(&["x"]);
  let mut stage = crate::scene::Stage::default();
  stage.primary.keys.push(crate::scene::PoseKey {
    time_ms: 1000,
    pose: crate::scene::Pose {
      x: 1.,
      ..Default::default()
    },
  });
  a.effects.scene = Some(Box::new(stage));
  let mut b = a.clone();
  let s = b.effects.scene.as_mut().unwrap();
  s.primary.keys.insert(
    0,
    crate::scene::PoseKey {
      time_ms: 500,
      pose: crate::scene::Pose {
        x: 0.625,
        ..Default::default()
      },
    },
  );
  for (from, to, verb, before, after) in [
    (&a, &b, "added", 0.75, 0.625),
    (&b, &a, "removed", 0.625, 0.75),
  ] {
    let (lines, groups) = describe(from, to).unwrap();
    assert_eq!(groups.len(), 1);
    let key = json!(&groups[0]);
    assert!(summary(&groups, &lines).contains(verb));
    assert_eq!(
      key["key"]["fields"],
      json!([{"field":"x","before":before,"after":after}])
    );
    assert_eq!(key["before_ms"], 500);
    assert_eq!(key["after_ms"], 500);
  }
  b.effects.scene.as_mut().unwrap().primary.keys[0].pose.x = 0.75;
  let (lines, groups) = describe(&a, &b).unwrap();
  assert_eq!(groups.len(), 1);
  assert_eq!(lines.len(), 1);
  assert!(lines[0].contains("added"));
  assert_eq!(json!(&groups[0])["key"]["fields"], json!([]));
}
