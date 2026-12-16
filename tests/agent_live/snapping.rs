use super::*;

fn setup(compact: bool) -> (tempfile::TempDir, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  let file = root.join("clips/intro.json");
  let mut intro: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
  intro["time_points"] = json!([{"time_ms":420,"end_ms":603,"description":"Edge change"}]);
  fs::write(file, serde_json::to_vec(&intro).unwrap()).unwrap();
  if compact {
    narrow_session(&root);
  }
  let mut v = Viewer::launch_with(&root, &["--project", "project.json", "--resume"]);
  v.reject(json!({"op":"view","snapping":true}));
  v.reject(snap(314));
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  (dir, v)
}

fn snap(ms: u64) -> Value {
  json!({"op":"timeline_snap","tape_ms":ms})
}

#[test]
#[ignore = "checks timeline magnet queries and seeks in an isolated viewer"]
fn snapping_resolves_visible_markers_edges_marks_and_exact_seeks_independently() {
  let (_dir, mut v) = setup(true);
  let before = v.timeline();
  assert_eq!(
    v.call(json!({"op":"capabilities"}))["data"]["snapping"],
    true
  );
  assert_eq!(v.state["view"]["snapping"], true);
  let reply = v.call(snap(314));
  assert_eq!(reply["data"]["timeline_id"], before["timeline_id"]);
  assert_eq!(reply["state"]["revision"], v.state["revision"]);
  assert_eq!(reply["data"]["tolerance_ms"], 14);
  assert_eq!(
    reply["data"]["snap_target"],
    json!({"target":"cut","tape_ms":320,"number":2})
  );
  assert_eq!(v.call(snap(305))["data"]["tape_ms"], 305);
  assert_eq!(v.call(snap(543))["data"]["snap_target"]["target"], "marker");
  assert_eq!(
    v.call(snap(724))["data"]["snap_target"]["target"],
    "marker_end"
  );
  v.reject(json!({"op":"timeline_snap","tape_ms":314,"tolerance_ms":351}));
  v.reject(json!({"op":"timeline_snap","tape_ms":1370,"seek":true}));
  v.reject(json!({"op":"timeline_snap","tape_ms":314,"seek":true,"if_timeline":"stale"}));
  let resolved = v.change(
    json!({"op":"timeline_snap","tape_ms":314,"seek":true,"if_timeline":before["timeline_id"]}),
  );
  assert_eq!(resolved["tape_ms"], 320);
  assert_eq!(v.state["tape_ms"], 320);
  v.change(json!({"op":"seek","tape_ms":314}));
  assert_eq!(v.state["tape_ms"], 314);
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":444,"end_ms":837}));
  assert_eq!(v.call(snap(449))["data"]["snap_target"]["target"], "in");
  assert_eq!(v.call(snap(833))["data"]["snap_target"]["target"], "out");
  v.change(json!({"op":"view","timeline_markers":false}));
  assert!(v.call(snap(540))["data"]["snap_target"].is_null());
  v.change(json!({"op":"view","snapping":false}));
  assert!(v.call(snap(320))["data"]["snap_target"].is_null());
  v.change(json!({"op":"timeline_snap","tape_ms":318,"seek":true}));
  assert_eq!(v.state["tape_ms"], 318);
  v.change(json!({"op":"view","snapping":true,"timeline_markers":true}));
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"speed","action":"set_curve","shot_id":"cutaway","speed":{"rate":2}}));
  let marker = v.call(snap(431));
  assert_eq!(marker["data"]["snap_target"]["target"], "marker");
  assert_eq!(marker["data"]["tape_ms"], 430);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.call(snap(539))["data"]["tape_ms"], 540);
  v.change(json!({"op":"view","viewport_start_ms":327,"viewport_span_ms":1000}));
  v.reject(snap(320));
  let visible = v.call(snap(328));
  assert_eq!(visible["data"]["tolerance_ms"], 10);
  assert!(visible["data"]["snap_target"].is_null());
  v.change(json!({"op":"seek","tape_ms":1120}));
  v.change(json!({"op":"view","fixed_playhead":true}));
  assert!(v.state["view"]["viewport"]["start"].as_u64().unwrap() > 540);
  assert_eq!(
    v.call(snap(724))["data"]["snap_target"],
    json!({"target":"marker_end","number":1,"tape_ms":723})
  );
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "drags the actual ruler and timeline grips with the editor hidden"]
fn snapping_button_shortcut_option_and_turning_the_magnet_off_keep_the_cut_intact() {
  let (_dir, mut v) = setup(true);
  let before = v.timeline();
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  let drag = |control: &str| json!({"op":"test_monitor","control":control,"drag_px":-179});
  let marks = |edge: &str, delta_px: i32| json!({"op":"marks","action":"test_drag","edge":edge,"delta_px":delta_px,"cancel":false});
  let cursor = v.watch_cursor();
  v.change(click("timeline-snapping"));
  assert_eq!(v.state["view"]["snapping"], false);
  let changes = v.call(json!({"op":"watch","since":cursor,"timeout_ms":0}));
  assert!(
    changes["data"]["changed"]
      .as_array()
      .unwrap()
      .contains(&json!("view"))
  );
  v.change(drag("timeline-ruler"));
  assert_eq!(v.state["tape_ms"], 333);
  v.change(click("key-snapping"));
  assert_eq!(v.state["view"]["snapping"], true);
  v.change(drag("free-timeline-ruler"));
  assert_eq!(v.state["tape_ms"], 333);
  let mut held = drag("timeline-ruler");
  held["down"] = json!(true);
  v.change(held);
  assert_eq!(v.state["view"]["snap_target"]["target"], "cut");
  assert_eq!(v.state["view"]["snap_target"]["tape_ms"], 320);
  v.reject(json!({"op":"view","snapping":false}));
  v.change(json!({"op":"test_monitor","control":"timeline-ruler","down":false}));
  assert_eq!(v.state["tape_ms"], 320);
  assert!(v.state["view"]["snap_target"].is_null());
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":130,"end_ms":1000}));
  v.change(json!({"op":"seek","tape_ms":380}));
  v.change(marks("in", 95));
  assert_eq!(v.state["timeline_marks"]["in_ms"], 320);
  v.change(marks("out", -42));
  assert_eq!(v.state["timeline_marks"]["out_ms"], 920);
  assert_eq!(v.state["tape_ms"], 900);
  v.change(click("timeline-snapping"));
  v.change(marks("out", -98));
  assert_ne!(v.state["timeline_marks"]["out_ms"], 723);
  assert_eq!(v.timeline(), before);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks both ends of a populated timeline toolbar in hidden viewers"]
fn range_tools_and_add_music_leave_the_magnet_and_fit_button_reachable() {
  for compact in [true, false] {
    let (_dir, mut v) = setup(compact);
    let click = |control: &str| json!({"op":"test_monitor","control":control});
    v.change(json!({"op":"music","action":"remove"}));
    v.change(json!({"op":"timeline_marks","action":"set","start_ms":110,"end_ms":700}));
    v.change(json!({"op":"view","waveform_scale":"quadruple","zoom":"frames"}));
    assert_eq!(v.state["view"]["viewport_span_ms"], 1000);
    v.change(click("timeline-snapping"));
    assert_eq!(v.state["view"]["snapping"], false);
    v.change(click("fit-tape"));
    assert_eq!(v.state["view"]["viewport_span_ms"], 1360);
    v.change(click("timeline-range-zoom"));
    assert_eq!(v.state["view"]["viewport_span_ms"], 1000);
  }
}
