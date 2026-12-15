use super::*;

fn setup() -> (tempfile::TempDir, Viewer) {
  let (folder, mut v, id) = cues();
  v.change(json!({"op":"assets","action":"set_music","asset_id":id,"start_ms":-70,"level":40}));
  (folder, v)
}

fn keys(v: &Viewer) -> Value {
  v.call(json!({"op":"music","action":"keys"}))["data"]["keys"].take()
}

fn sample(v: &Viewer, ms: u64) -> f64 {
  v.call(json!({"op":"music","action":"sample","tape_ms":ms}))["data"]["level_percent"]
    .as_f64()
    .unwrap()
}

#[test]
#[ignore = "uses a hidden native project viewer"]
fn music_volume_keys_stay_with_the_source_and_survive_history_and_reopen() {
  let (folder, mut v) = setup();
  let video = v.timeline();
  let before = v.state["music"].clone();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  let cursor = v.watch_cursor();
  let mut request = json!({"op":"music","action":"volume","duck":{"start_ms":400,"end_ms":800,
    "ramp_ms":200,"gain_percent":25},"dry_run":true,"if_revision":head,"if_timeline":video["timeline_id"]});
  let plan = v.call(request.clone())["data"].take();
  assert_eq!(
    plan["keys"],
    json!([
      {"source_ms":270,"gain_percent":100},{"source_ms":470,"gain_percent":25},
      {"source_ms":870,"gain_percent":25},{"source_ms":1070,"gain_percent":100}
    ])
  );
  assert_eq!(keys(&v), json!([]));
  for mut bad in [
    json!({}),
    json!({"keys":null}),
    json!({"set":{"gain_percent":10}}),
    json!({"keys":[{"source_ms":0,"gain_percent":201}]}),
    json!({"keys":[{"source_ms":350,"gain_percent":40},{"source_ms":350,"gain_percent":100}]}),
    json!({"set":{"source_ms":120,"gain_percent":60,"extra":5}}),
    json!({"set":{"source_ms":200,"gain_percent":50},"remove_source_ms":200}),
    json!({"set":{"tape_ms":500,"source_ms":570,"gain_percent":50}}),
    json!({"set":{"source_ms":4000,"gain_percent":50}}),
    json!({"set":{"tape_ms":1360,"gain_percent":50}}),
    json!({"duck":{}}),
    json!({"duck":{"start_ms":400}}),
    json!({"duck":{"start_ms":500,"end_ms":500}}),
    json!({"duck":{"start_ms":500,"end_ms":1000,"ramp_ms":null}}),
    json!({"duck":{"start_ms":500,"end_ms":1000,"gain_percent":100}}),
    json!({"remove_source_ms":500}),
    json!({"keys":[],"dry_run":true,"if_timeline":"stale"}),
  ] {
    bad["op"] = json!("music");
    bad["action"] = json!("volume");
    v.reject(bad);
  }
  v.reject(json!({"op":"music","action":"keys","limit":0}));
  assert_eq!(cursor, v.watch_cursor());
  request["dry_run"] = json!(false);
  assert_eq!(v.change(request.clone()), plan);
  v.reject(request);
  let updated = v.state["music"].clone();
  assert_eq!(updated["volume_key_count"], 4);
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  assert_ne!(v.watch_cursor()["music"], cursor["music"]);
  assert_eq!(sample(&v, 200), 40.);
  assert_eq!(sample(&v, 300), 25.);
  assert_eq!(sample(&v, 600), 10.);
  assert_eq!(sample(&v, 1000), 40.);
  let page = v.call(json!({"op":"music","action":"keys","limit":2,"offset":1}));
  assert_eq!(page["data"]["next_offset"], 3);
  assert_eq!(
    page["data"]["keys"][1],
    json!({"source_ms":870,"tape_ms":800,"gain_percent":25})
  );
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["music"], before);
  v.change(json!({"op":"redo"}));
  assert_eq!(v.state["music"], updated);
  let change = json!({"op":"music","action":"volume","set":{"tape_ms":400,"gain_percent":50}});
  assert_eq!(v.change(change.clone())["changed"], true);
  let edited_head = v.state["edit"]["history"]["head"].clone();
  assert_ne!(v.state["music"]["volume_id"], updated["volume_id"]);
  assert_eq!(v.change(change)["changed"], false);
  assert_eq!(v.state["edit"]["history"]["head"], edited_head);
  v.reject(json!({"op":"music","action":"volume","set":{"from_source_ms":470,"source_ms":870,"gain_percent":20}}));
  v.change(json!({"op":"music","action":"volume","set":{"from_source_ms":470,"source_ms":540,"gain_percent":30}}));
  assert_eq!(keys(&v)[1]["tape_ms"], 470);
  v.change(json!({"op":"music","action":"volume","remove_source_ms":540}));
  assert_eq!(v.state["music"]["volume_key_count"], 3);
  for _ in 0..3 {
    v.change(json!({"op":"undo"}));
  }
  assert_eq!(v.state["music"], updated);
  v.change(
    json!({"op":"music","action":"clip","in_ms":370,"out_ms":970,"tape_ms":400,"fade_in_ms":200}),
  );
  let trimmed = keys(&v);
  assert!(trimmed[0]["tape_ms"].is_null() && trimmed[3]["tape_ms"].is_null());
  assert_eq!(trimmed[1]["tape_ms"], 500);
  assert_eq!(sample(&v, 500), 5.);
  assert_eq!(sample(&v, 400), 0.);
  v.change(json!({"op":"music","action":"place","source_ms":470,"tape_ms":320}));
  assert_eq!(keys(&v)[1]["tape_ms"], 320);
  assert_eq!(sample(&v, 320), 5.);
  let exported = v.call(json!({"op":"edit","action":"export"}));
  assert_eq!(exported["data"]["music"]["volume_keys"], plan["keys"]);
  v.change(json!({"op":"edit","action":"save"}));
  assert_eq!(v.timeline(), video);
  drop(v);
  let root = folder.path().canonicalize().unwrap();
  fs::remove_file(root.join("s")).unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(sample(&v, 320), 5.);
  assert_eq!(keys(&v)[1]["tape_ms"], 320);
  v.change(json!({"op":"music","action":"clip","reset":true}));
  assert_eq!(keys(&v)[0]["tape_ms"], 120);
  assert_eq!(sample(&v, 320), 10.);
  v.change(json!({"op":"music","action":"volume","keys":[]}));
  assert_eq!(sample(&v, 320), 40.);
  v.change(json!({"op":"undo"}));
  assert_eq!(sample(&v, 320), 10.);
}

#[test]
#[ignore = "uses a hidden native project viewer"]
fn music_volume_uses_a_parked_sequences_marks_and_keeps_the_viewer_in_place() {
  let (_folder, mut v, id) = cues();
  let before = v.state["music"].clone();
  let video = v.timeline();
  v.change(json!({"op":"project","action":"open","sequence_id":"second","background":true}));
  v.change(
    json!({"op":"assets","action":"set_music","asset_id":id,"target_sequence":"second","level":40}),
  );
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":300,"end_ms":550,"target_sequence":"second"}));
  let mut req =
    json!({"op":"music","action":"volume","duck":{},"target_sequence":"second","dry_run":true});
  let plan = v.call(req.clone())["data"].take();
  req["dry_run"] = json!(false);
  assert_eq!(v.change(req), plan);
  let page = v.call(json!({"op":"music","action":"keys","target_sequence":"second"}));
  assert_eq!(page["data"]["keys"][1]["tape_ms"], 300);
  let hear = |v: &Viewer| {
    v.call(json!({"op":"music","action":"sample","tape_ms":400,"target_sequence":"second"}))["data"]
      ["level_percent"]
      .take()
  };
  assert_eq!(hear(&v), 10.);
  v.change(json!({"op":"undo","target_sequence":"second"}));
  assert_eq!(hear(&v), 40.);
  assert_eq!(v.state["music"], before);
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.timeline(), video);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "uses a hidden native project viewer"]
fn music_volume_native_key_and_segment_edits_preview_and_commit_once() {
  let (_folder, mut v) = setup();
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  let video = v.timeline();
  let original = v.state["music"].clone();
  let heights = v.state["view"]["track_heights"].clone();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  v.change(click("music-curve"));
  assert_eq!(v.state["view"]["volume_curve"], true);
  let bigger = &v.state["view"]["track_heights"];
  assert_eq!(bigger["source_audio"], heights["source_audio"]);
  assert_eq!(bigger["video"], heights["video"]);
  assert!(bigger["music"].as_f64().unwrap() > heights["music"].as_f64().unwrap());
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":520,"end_ms":820}));
  let plan =
    v.call(json!({"op":"music","action":"volume","duck":{},"dry_run":true}))["data"].take();
  v.change(click("music-duck"));
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  assert_eq!(
    v.call(json!({"op":"edit","action":"export"}))["data"]["music"]["volume_keys"],
    plan["keys"]
  );
  let dipped = v.state["music"].clone();
  assert_eq!(sample(&v, 650), 10.);
  let lift = json!({"op":"test_volume","tape_ms":650,"dy":-12,"hold":true});
  v.change(lift.clone());
  let held = &v.state["music"]["drag"];
  assert_eq!(held["handle"], "volume_segment");
  let level = held["gain_percent"].as_u64().unwrap();
  assert!(level > 25 && level < 100);
  assert_eq!(held["volume_keys"][1]["gain_percent"], level);
  assert_eq!(held["volume_keys"][2]["gain_percent"], level);
  assert_eq!(sample(&v, 650), 10.);
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  v.reject(json!({"op":"music","action":"volume","keys":[]}));
  v.change(click("key-escape"));
  assert_eq!(v.state["music"], dipped);
  v.change(lift);
  let drop_key = json!({"op":"test_monitor","control":"music-volume","down":false});
  v.change(drop_key.clone());
  assert_eq!(keys(&v)[2]["gain_percent"], level);
  assert_eq!(v.state["edit"]["history"]["head"], head + 2);
  assert!((sample(&v, 650) - 0.4 * level as f64).abs() < 0.001);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["music"], dipped);
  v.change(json!({"op":"test_volume","alt":true,"tape_ms":220}));
  assert_eq!(v.state["music"]["volume_key_count"], 5);
  let added = keys(&v)[0]["tape_ms"].as_i64().unwrap();
  assert!(added.abs_diff(220) < 3);
  let width = f64::from(v.capture().width() - 132);
  let dx = (width * (120 - added) as f64 / 1360.).round() as i32 + 2;
  v.change(json!({"op":"test_volume","tape_ms":added,"dx":dx,"dy":12,"hold":true}));
  let drag = &v.state["music"]["drag"];
  assert_eq!(drag["handle"], "volume_key");
  assert_eq!(drag["target"], "playhead");
  assert_eq!(drag["tape_ms"], 120);
  assert_ne!(drag["gain_percent"], 100);
  assert_eq!(v.state["tape_ms"], 120);
  v.change(drop_key);
  assert_eq!(keys(&v)[0]["tape_ms"], 120);
  assert!(sample(&v, 120) < 40.);
  v.change(json!({"op":"test_volume","tape_ms":120,"double":true}));
  assert_eq!(v.state["music"], dipped);
  v.change(click("music-key"));
  assert_eq!(keys(&v)[0]["tape_ms"], 120);
  v.change(json!({"op":"test_volume","tape_ms":120,"dy":48}));
  assert_eq!(sample(&v, 120), 0.);
  v.change(click("music-key"));
  assert_eq!(v.state["music"], dipped);
  v.change(click("music-clear-volume"));
  assert_eq!(v.state["music"], original);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["music"], dipped);
  v.change(json!({"op":"view","volume_curve":false}));
  assert_eq!(v.state["view"]["track_heights"], heights);
  assert_eq!(v.timeline(), video);
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.state["window_visible"], false);
  assert_eq!(v.state["window_active"], false);
}

#[test]
#[ignore = "uses a hidden native project viewer"]
fn music_volume_navigation_seeks_each_retained_millisecond_without_editing() {
  let (_folder, mut v) = setup();
  let forward = json!({"op":"transport","action":"next_volume_key"});
  let back = json!({"op":"transport","action":"previous_volume_key"});
  v.reject(forward.clone());
  v.change(json!({"op":"music","action":"volume","keys":[
    {"source_ms":40,"gain_percent":100},
    {"source_ms":190,"gain_percent":100},
    {"source_ms":191,"gain_percent":99},
    {"source_ms":192,"gain_percent":98},
    {"source_ms":1190,"gain_percent":50},
    {"source_ms":1191,"gain_percent":100}
  ]}));
  v.change(json!({"op":"music","action":"clip","in_ms":150,"out_ms":1191}));
  let head = v.state["edit"]["history"]["head"].clone();
  let music = v.state["music"].clone();
  let section = v.state["view"]["inspector_section"].clone();
  v.reject(back.clone());
  for ms in [121, 122, 1120] {
    v.change(forward.clone());
    assert_eq!(v.state["tape_ms"], ms);
  }
  v.reject(forward);
  v.change(back);
  assert_eq!(v.state["tape_ms"], 122);
  assert_eq!(v.state["view"]["volume_curve"], false);
  assert_eq!(v.state["view"]["inspector_section"], section);
  assert_eq!(v.state["music"], music);
  assert_eq!(v.state["edit"]["history"]["head"], head);

  #[cfg(feature = "visual-tests")]
  {
    let click = |control: &str| json!({"op":"test_monitor","control":control});
    v.change(click("music-curve"));
    v.change(click("music-key-back"));
    assert_eq!(v.state["tape_ms"], 121);
    v.change(click("music-key-back"));
    assert_eq!(v.state["tape_ms"], 120);
    v.reject(click("music-key-back"));
    v.change(click("music-key-next"));
    assert_eq!(v.state["tape_ms"], 121);
    assert_eq!(v.state["edit"]["history"]["head"], head);
    v.change(json!({"op":"test_volume","tape_ms":121,"double":true}));
    assert_eq!(keys(&v)[1]["source_ms"], 190);
    assert_eq!(keys(&v)[2]["source_ms"], 192);
    v.change(json!({"op":"undo"}));
    assert_eq!(v.state["music"], music);
  }
}
