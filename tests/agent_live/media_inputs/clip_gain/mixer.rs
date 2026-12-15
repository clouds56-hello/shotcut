use super::*;

fn tracks(patch: Value) -> Value {
  json!({"op":"effects","action":"patch","patch":{"mixer":patch}})
}

fn open_mixer(v: &mut Viewer) {
  v.change(json!({"op":"music","action":"set","level":40,"enabled":true,"solo":false}));
  v.change(json!({"op":"view","mixer":true}));
  assert_eq!(v.state["view"]["mixer"], true);
  let mixer = &v.state["mixer"];
  assert_eq!(mixer["status"], "ready", "{mixer}");
  assert_eq!(mixer["tape_ms"], 120);
  for channel in ["a1", "a2", "main"] {
    let pair = &mixer["peak_dbfs"][channel];
    assert!(pair[0].is_number() && pair[1].is_number(), "{mixer}");
  }
}

#[test]
#[ignore = "runs a native offscreen mixer with temporary media"]
fn mixer_reads_the_sequence_mix_and_round_trips_shared_settings() {
  let (_dir, root, mut v) = setup();
  let caps = &v.call(json!({"op":"capabilities"}))["data"]["mixer"];
  assert_eq!(caps["channels"], json!(["left", "right"]));
  assert_eq!(caps["sample_rate"], 48000);
  assert_eq!(v.state["mixer"]["status"], "hidden");
  open_mixer(&mut v);
  let original = v.timeline();
  let first = v.state["mixer"].clone();
  v.change(json!({"op":"transport","action":"mute","muted":true}));
  assert!(v.state["muted"] == true && v.state["mixer"]["peak_dbfs"] == first["peak_dbfs"]);
  v.change(json!({"op":"transport","action":"mute","muted":false}));
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  for invalid in [
    json!({"main":{"gain_db":12.1}}),
    json!({"a1":{"gain_db":-60.1}}),
    json!({"main":{"muted":1}}),
    json!({"a2":{"gain_db":-2}}),
  ] {
    v.reject(tracks(invalid));
  }
  let mut command = tracks(json!({"a1":{"gain_db":-6.},"main":{"gain_db":3.}}));
  command["if_timeline"] = original["timeline_id"].clone();
  command["if_effects"] = original["effects_id"].clone();
  command["dry_run"] = json!(true);
  let planned = v.call(command.clone())["data"].take();
  assert_eq!(planned["applied"], false);
  assert_eq!(v.timeline(), original);
  command["dry_run"] = json!(false);
  let applied = v.change(command.clone());
  assert_eq!(applied["effects_id"], planned["effects_id"]);
  v.reject(command);
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  let mix = &v.state["mixer"];
  assert_eq!(mix["a1"]["gain_db"], -6.);
  assert_eq!(mix["main"]["gain_db"], 3.);
  assert_eq!(mix["peak_dbfs"]["a2"], first["peak_dbfs"]["a2"]);
  for side in [0, 1] {
    let initial = first["peak_dbfs"]["a1"][side].as_f64().unwrap();
    let current = mix["peak_dbfs"]["a1"][side].as_f64().unwrap();
    assert!((initial - current - 6.).abs() < 0.11);
  }
  let expected = 10_f64.powf(-3. / 20.);
  assert!(
    (sample(&v, 120)["first"]["audio"]["mix_gain"]
      .as_f64()
      .unwrap()
      - expected)
      .abs()
      < 1e-9
  );
  let adjusted = v.timeline();
  assert_eq!(adjusted["shots"], original["shots"]);
  v.change(tracks(json!({"main":{"muted":true}})));
  assert_eq!(sample(&v, 120)["first"]["audio"]["mix_gain"], 0.);
  assert_eq!(v.state["mixer"]["peak_dbfs"]["main"], json!([null, null]));
  assert_eq!(v.state["mixer"]["main"]["gain_db"], 3.);
  assert_eq!(v.state["music"]["source_muted"], true);
  assert_eq!(v.state["music"]["output_level"], 0);
  assert_eq!(v.state["music"]["level"], 40);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), adjusted);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), original);
  v.change(json!({"op":"redo"}));
  v.change(json!({"op":"edit","action":"save"}));
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let mut v = open(&root);
  assert_eq!(v.timeline(), adjusted);
  assert_eq!(v.state["mixer"]["main"]["gain_db"], 3.);
  assert_eq!(v.state["view"]["mixer"], false);
  v.change(json!({"op":"view","mixer":true}));
  v.change(json!({"op":"project","action":"open","sequence_id":"second","background":true}));
  let mut edit = tracks(json!({"a1":{"muted":true}}));
  edit["target_sequence"] = json!("second");
  v.change(edit);
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.timeline(), adjusted);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  assert_eq!(v.state["mixer"]["a1"]["muted"], true);
  assert!(v.state["mixer"]["a2"].is_null());
  assert_eq!(v.state["mixer"]["peak_dbfs"]["main"], json!([null, null]));
  v.change(json!({"op":"view","mixer":false}));
  assert!(v.state["mixer"]["peak_dbfs"].is_null());
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "dispatches pointer gestures in a hidden native mixer"]
fn mixer_native_faders_commit_once_cancel_and_leave_the_playhead_in_place() {
  let (_dir, _root, mut v) = setup();
  open_mixer(&mut v);
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  let before = v.timeline();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  let pull = json!({"op":"test_monitor","control":"mixer-a1","drag_px":27,"down":true});
  let initial = v.state["mixer"]["peak_dbfs"]["a1"][0].as_f64().unwrap();
  v.change(pull.clone());
  let preview = &v.state["mixer"];
  assert_eq!(preview["drag"], "a1", "{preview}");
  let db = preview["a1"]["gain_db"].as_f64().unwrap();
  assert!(db < 0.);
  assert!((preview["peak_dbfs"]["a1"][0].as_f64().unwrap() - initial - db).abs() < 0.11);
  assert_eq!(v.timeline(), before);
  v.reject(tracks(json!({"main":{"gain_db":3.}})));
  v.change(click("key-escape"));
  assert_eq!(v.timeline(), before);
  assert!(v.state["mixer"]["drag"].is_null());
  assert_eq!(v.state["mixer"]["a1"]["gain_db"], 0.);
  v.change(pull);
  v.change(json!({"op":"test_monitor","control":"mixer-a1","down":false}));
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  assert_eq!(v.state["mixer"]["a1"]["gain_db"], db);
  v.change(click("mute-a1"));
  assert_eq!(v.state["mixer"]["peak_dbfs"]["a1"], json!([null, null]));
  assert_eq!(v.state["mixer"]["a1"]["gain_db"], db);
  v.change(click("mute-a1"));
  v.change(click("reset-mixer-a1"));
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"test_monitor","control":"mixer-a2","drag_px":-19}));
  let raised = v.state["music"]["level"].as_u64().unwrap();
  assert!(raised > 40);
  assert_eq!(v.state["mixer"]["a2"]["level"], raised);
  v.change(click("mute-a2"));
  assert_eq!(v.state["music"]["enabled"], false);
  assert_eq!(v.state["mixer"]["peak_dbfs"]["a2"], json!([null, null]));
  v.change(click("solo-a2"));
  assert_eq!(v.state["music"]["solo"], true);
  assert_eq!(v.state["mixer"]["peak_dbfs"]["a1"], json!([null, null]));
  assert!(v.state["mixer"]["peak_dbfs"]["a2"][0].is_number());
  v.change(click("solo-a2"));
  v.change(json!({"op":"test_monitor","control":"mixer-main","drag_px":10}));
  assert!(v.state["mixer"]["main"]["gain_db"].as_f64().unwrap() < 0.);
  v.change(click("mute-main"));
  assert_eq!(v.state["mixer"]["peak_dbfs"]["main"], json!([null, null]));
  assert!(v.state["mixer"]["peak_dbfs"]["a1"][0].is_number());
  v.change(click("reset-peaks"));
  v.change(click("close-mixer"));
  assert_eq!(v.state["view"]["mixer"], false);
  v.change(click("mixer"));
  assert_eq!(v.state["mixer"]["status"], "ready");
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.state["window_visible"], false);
  assert_eq!(v.state["window_active"], false);
}

#[test]
#[ignore = "checks meter readings during hidden playback without requesting a scene draw"]
fn mixer_tracks_the_offscreen_clock_and_stops_stale_monitor_audio() {
  let (_dir, _root, mut v) = setup();
  open_mixer(&mut v);
  v.change(tracks(json!({"main":{"gain_db":-3.}})));
  v.change(json!({"op":"transport","action":"mute","muted":true}));
  v.call(json!({"op":"transport","action":"play"}));
  let deadline = Instant::now() + Duration::from_secs(10);
  let mut times = std::collections::BTreeSet::new();
  loop {
    let state = v.call(json!({"op":"state"}))["state"].take();
    let ms = state["tape_ms"].as_u64().unwrap();
    if state["playing"] == true && ms > 120 {
      let mixer = &state["mixer"];
      assert_eq!(mixer["status"], "ready", "{mixer}");
      assert_eq!(mixer["tape_ms"], ms);
      assert!(mixer["peak_dbfs"]["main"][0].is_number());
      times.insert(ms);
      if times.len() >= 3 && ms > 350 {
        break;
      }
    }
    assert!(
      Instant::now() < deadline && ms < 1359,
      "playhead {ms}, times {times:?}"
    );
    thread::sleep(Duration::from_millis(25));
  }
  let changed = v.call(json!({"op":"music","action":"set","level":60}));
  v.wait_for(changed["state"]["revision"].as_u64().unwrap());
  assert_eq!(v.state["playing"], false);
  assert_eq!(v.state["mixer"]["a2"]["level"], 60);
  assert_eq!(v.state["mixer"]["tape_ms"], v.state["tape_ms"]);
}
