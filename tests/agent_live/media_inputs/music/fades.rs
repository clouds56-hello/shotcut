use super::*;

#[test]
#[ignore = "uses a hidden native project viewer"]
fn fade_curves_music_patch_round_trips_trims_and_preserves_source_keys() {
  let (folder, mut v, id) = cues();
  v.change(json!({"op":"assets","action":"set_music","asset_id":id,"start_ms":-70,"level":40}));
  let sample = |v: &Viewer, t| {
    v.call(json!({"op":"music","action":"sample","tape_ms":t}))["data"]["level_percent"]
      .as_f64()
      .unwrap()
  };
  let video = v.timeline();
  v.change(json!({"op":"music","action":"volume","set":{"source_ms":270,"gain_percent":50}}));
  let original = v.state["music"].clone();
  v.reject(json!({"op":"music","action":"clip","fade_out_midpoint_pct":60}));
  for value in [json!(9), json!(91), json!(55.5), json!(null)] {
    v.reject(json!({"op":"music","action":"clip","fade_out_ms":400,"fade_out_midpoint_pct":value}));
  }
  let mut req = json!({"op":"music","action":"clip","fade_in_ms":400,"fade_out_ms":200,
    "fade_in_midpoint_pct":65,"fade_out_midpoint_pct":20,"dry_run":true});
  let plan = v.call(req.clone());
  assert_eq!(plan["state"]["revision"], v.state["revision"]);
  assert_eq!(plan["state"]["music"], original);
  req["dry_run"] = json!(false);
  assert_eq!(v.change(req), plan["data"]);
  assert!((sample(&v, 200) - 13.).abs() < 1e-10);
  assert!((sample(&v, 1260) - 4.).abs() < 1e-10);
  let shaped = v.state["music"].clone();
  v.change(json!({"op":"music","action":"clip","out_ms":370}));
  assert_eq!(v.state["music"]["region"]["fade_out_midpoint_pct"], 20);
  v.change(json!({"op":"music","action":"clip","fade_out_ms":0}));
  assert!(v.state["music"]["clip"]["fade_out_midpoint_pct"].is_null());
  assert_eq!(v.state["music"]["region"]["fade_in_midpoint_pct"], 65);
  for _ in 0..2 {
    v.change(json!({"op":"undo"}));
  }
  assert_eq!(v.state["music"], shaped);
  assert_eq!(v.timeline(), video);
  v.change(json!({"op":"edit","action":"save"}));
  drop(v);
  let root = folder.path().canonicalize().unwrap();
  fs::remove_file(root.join("s")).unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(v.state["music"]["clip"], shaped["clip"]);
  assert!((sample(&v, 200) - 13.).abs() < 1e-10);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "drags A2 controls in a hidden native project viewer"]
fn fade_curves_native_music_grips_share_peak_previews_and_leave_keyframes_reachable() {
  let (_folder, mut v, id) = cues();
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  v.change(json!({"op":"assets","action":"set_music","asset_id":id,"start_ms":-70,"level":42}));
  v.change(json!({"op":"view","mixer":true,"waveforms":true,"audio_height":64}));
  v.change(json!({"op":"seek","tape_ms":760}));
  v.change(json!({"op":"music","action":"clip","fade_in_ms":400,"fade_out_ms":900}));
  let original = v.state["music"].clone();
  let peak = v.state["mixer"]["peak_dbfs"].clone();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  let lower = json!({"op":"test_monitor","control":"music-curve-out","drag_px":10,"down":true});
  v.change(lower.clone());
  let preview = v.state["mixer"]["peak_dbfs"].clone();
  assert_eq!(preview["a1"], peak["a1"]);
  assert!(preview["a2"][0].as_f64().unwrap() < peak["a2"][0].as_f64().unwrap());
  let drag = &v.state["music"]["drag"];
  assert_eq!(drag["handle"], "curve_out");
  assert_eq!(drag["tape_ms"], 910);
  let pct = drag["midpoint_pct"].as_u64().unwrap();
  assert!((10..50).contains(&pct));
  assert_eq!(v.state["music"]["clip"], original["clip"]);
  v.change(click("key-escape"));
  assert_eq!(v.state["mixer"]["peak_dbfs"], peak);
  assert_eq!(v.state["music"], original);
  v.change(lower);
  v.change(json!({"op":"test_monitor","control":"music-curve-out","down":false}));
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  assert_eq!(v.state["mixer"]["peak_dbfs"], preview);
  assert_eq!(v.state["music"]["region"]["fade_out_midpoint_pct"], pct);
  v.change(click("reset-music-curve-out"));
  assert_eq!(v.state["music"], original);
  // A key and the fade grip share the same center. The expanded curve
  // must still accept direct drags on that diamond.
  v.change(json!({"op":"music","action":"volume","set":{"tape_ms":200,"gain_percent":85}}));
  let key_id = v.state["music"]["volume_id"].clone();
  v.change(click("music-curve"));
  v.change(json!({"op":"test_volume","tape_ms":200,"dy":-8,"hold":true}));
  assert_eq!(v.state["music"]["drag"]["handle"], "volume_key");
  v.change(click("key-escape"));
  v.change(click("music-curve"));
  v.change(json!({"op":"test_monitor","control":"music-curve-in","drag_px":-10}));
  assert!(
    v.state["music"]["clip"]["fade_in_midpoint_pct"]
      .as_u64()
      .unwrap()
      > 50
  );
  assert_eq!(v.state["music"]["volume_id"], key_id);
  assert_eq!(v.state["music"]["start_ms"], -70);
  assert_eq!(v.state["tape_ms"], 760);
  assert_eq!(v.state["window_active"], false);
  assert_eq!(v.state["window_visible"], false);
}
