use super::*;

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "clicks the shot sections and history in the smallest hidden viewer"]
fn compact_inspector_keeps_transition_and_session_changes_available_after_edits() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  let session = narrow_session(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "project.json", "--resume"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"view","media_pool":false,"inspector":true,"inspector_width":250}));
  let click = |v: &mut Viewer, control: &str, expected: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
    assert_eq!(v.state["view"]["inspector_section"], expected, "{control}");
  };
  let check_unsaved = |v: &Viewer, label: &str| {
    let shot = v.call(json!({"op":"window_frame"}));
    let file = session
      .join("ui-checks")
      .join(shot["data"]["file"].as_str().unwrap());
    let image = image::open(file).unwrap().into_rgb8();
    // The amber status extends beyond the history glyph, including after
    // rendering. A saved image does not save an edit.
    let x = image.width() - 250;
    let y = play_button_y(v, &image);
    let highlighted = (x + 32..x + 82)
      .filter(|&x| {
        (y - 7..y + 20).any(|y| {
          let [r, g, b] = image.get_pixel(x, y).0;
          r > 145 && r > g && g.saturating_sub(b) > 12
        })
      })
      .count();
    assert!(
      highlighted > 20,
      "{label}: {highlighted} highlighted columns"
    );
  };
  click(&mut v, "inspect-transition", "transition");
  click(&mut v, "inspect-transition", "overview");
  v.change(json!({"op":"trim","shots":[
    {"shot_id":"cutaway","start_ms":320},
    {"shot_id":"second-shot-id","end_ms":1780}
  ]}));
  let before = v.timeline();
  let playhead = v.state["tape_ms"].clone();
  check_unsaved(&v, "after trim");
  click(&mut v, "inspect-changes", "history");
  click(&mut v, "inspect-overview", "overview");
  for section in ["transition", "look", "filters", "color", "speed", "camera"] {
    let control = format!("inspect-{section}");
    click(&mut v, &control, section);
    click(&mut v, &control, "overview");
  }
  click(&mut v, "render-still", "overview");
  let deadline = Instant::now() + Duration::from_secs(20);
  loop {
    let status = v.call(json!({"op":"render","action":"status"}));
    let job = &status["data"];
    if job["status"] == "completed" {
      let file = job["output"].as_str().unwrap();
      assert!(file.ends_with(".png") && session.join("renders").join(file).is_file());
      break;
    }
    assert_eq!(job["status"], "running", "{job}");
    assert!(Instant::now() < deadline);
    thread::sleep(Duration::from_millis(50));
  }
  v.wait_for(v.state["revision"].as_u64().unwrap());
  check_unsaved(&v, "after render");
  click(&mut v, "inspect-changes", "history");
  click(&mut v, "inspect-overview", "overview");
  click(&mut v, "inspect-transition", "transition");
  assert_eq!(v.state["tape_ms"], playhead);
  assert_eq!(v.timeline(), before);
}

fn dissolve() -> (tempfile::TempDir, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  fixtures(&root);
  let mut viewer = Viewer::launch(&root);
  viewer.change(json!({"op":"sequence","shots":[{"segment_id":"intro"},{"segment_id":"middle"}]}));
  viewer.change(json!({
    "op":"transition","action":"set","from":"intro","to":"middle",
    "kind":"dissolve","duration_ms":233
  }));
  (dir, viewer)
}

fn keyed_dissolve() -> (tempfile::TempDir, Viewer) {
  let (dir, mut v) = dissolve();
  for (id, times) in [
    ("intro", vec![0, 343, 950, 1000]),
    ("middle", vec![1020, 1390, 1800]),
  ] {
    let keys = times
      .into_iter()
      .map(|ms| json!({"time_ms":ms,"center_x":0.5,"center_y":0.5,"zoom":1.2}))
      .collect::<Vec<_>>();
    v.change(json!({
      "op":"shot","action":"patch","shot_id":id,"patch":{"camera":{"keyframes":keys}}
    }));
  }
  v.change(json!({
    "op":"speed","action":"set_curve","shot_id":"middle",
    "speed":{"keyframes":[{"source_ms":1040},{"source_ms":1500,"hold_ms":120}]}
  }));
  (dir, v)
}

#[test]
#[ignore = "reviews shot keys on both sides of an offscreen dissolve"]
fn motion_key_seeks_preserve_the_input_and_keep_browsing_independent() {
  let (_dir, mut v) = keyed_dissolve();
  let initial = v.timeline();
  v.change(json!({"op":"seek","tape_ms":500}));
  v.change(json!({"op":"view","inspector_section":"camera","key_index":4}));
  assert_eq!(v.state["tape_ms"], 500);
  let nav = |v: &Viewer| {
    v.call(json!({"op":"effects","action":"inspect"}))["data"]["key_navigation"].clone()
  };
  let keys =
    v.call(json!({"op":"effects","action":"keys","shot_id":"middle","inspector_section":"camera"}));
  assert_eq!(keys["data"]["timeline_id"], initial["timeline_id"]);
  assert_eq!(keys["data"]["keys_ms"], json!([787, 1157, 1687]));
  assert_eq!(keys["data"]["key_navigation"]["next_ms"], 787);
  assert_eq!(keys["state"]["revision"], v.state["revision"]);
  assert_eq!(keys["state"]["shot_id"], "intro");
  assert_eq!(nav(&v)["current_index"], 2);
  assert!(nav(&v)["exact_index"].is_null());
  v.change(json!({"op":"transport","action":"next_key"}));
  check_frame(&v, 950, "source", "intro", 950, "outgoing");
  assert_eq!(nav(&v)["exact_index"], 3);
  v.change(json!({"op":"seek","key_index":4}));
  check_frame(&v, 999, "source", "intro", 999, "outgoing");
  assert_eq!(nav(&v)["exact_index"], 4);
  v.change(json!({"op":"effects","action":"view","view":"framing"}));
  v.change(
    json!({"op":"seek","shot_id":"middle","inspector_section":"camera",
    "key_index":1,"if_timeline":initial["timeline_id"]}),
  );
  check_frame(&v, 787, "framing_incoming", "middle", 1020, "incoming");
  v.change(json!({"op":"view","inspector":false}));
  v.change(json!({"op":"seek","inspector_section":"speed","key_index":1,"inspect":true}));
  check_frame(&v, 807, "framing_incoming", "middle", 1040, "incoming");
  assert_eq!(v.state["view"]["visible_panels"]["inspector"], true);
  assert_eq!(v.state["view"]["inspector_section"], "speed");
  v.change(json!({"op":"seek","key_index":2}));
  assert_eq!(v.state["tape_ms"], 1267);
  assert_eq!(v.state["source_ms"], 1500);
  assert_eq!(nav(&v)["exact_index"], 2);
  v.change(json!({"op":"seek","tape_ms":1300}));
  assert_eq!(v.state["source_ms"], 1500);
  assert!(nav(&v)["exact_index"].is_null());
  for invalid in [
    json!({"op":"seek","key_index":0}),
    json!({"op":"seek","key_index":3}),
    json!({"op":"seek","key_index":1,"shot_id":"absent"}),
    json!({"op":"seek","key_index":1,"tape_ms":900}),
    json!({"op":"seek","key_index":1,"event":1}),
    json!({"op":"seek","key_index":1,"if_timeline":"stale"}),
    json!({"op":"seek","key_index":1,"shot_id":"intro","inspector_section":"look"}),
    json!({"op":"seek","tape_ms":0,"inspector_section":"speed"}),
  ] {
    v.reject(invalid);
  }
  assert_eq!(v.call(json!({"op":"state"}))["state"]["tape_ms"], 1300);
  v.change(json!({"op":"effects","action":"view","view":"program"}));
  v.change(json!({"op":"seek","shot_id":"intro","inspector_section":"camera","key_index":2}));
  assert_eq!(v.state["tape_ms"], 343);
  assert_eq!(v.state["effects"]["view"], "program");
  v.change(json!({"op":"seek","inspector_section":"transition","key_index":2}));
  check_frame(&v, 884, "program", "middle", 1117, "incoming");
  assert_eq!(v.timeline(), initial);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "clicks and drags rendered motion diamonds in a hidden sequence"]
fn motion_key_hit_targets_pause_exactly_and_yield_to_scrubbing() {
  let (_dir, mut v) = keyed_dissolve();
  let initial = v.timeline();
  v.change(json!({"op":"seek","tape_ms":100}));
  v.change(json!({"op":"view","inspector":false,"curves":true,"inspector_section":"color"}));
  let marker = json!({"op":"test_motion_key","shot_id":"intro",
    "inspector_section":"camera","key_index":2});
  let mut hover = marker.clone();
  hover["hover_only"] = json!(true);
  let before = v.watch_cursor();
  v.change(hover);
  assert_eq!(v.state["tape_ms"], 100);
  assert_eq!(v.state["view"]["hovered_key"]["shot_id"], "intro");
  assert_eq!(v.state["view"]["hovered_key"]["key_index"], 2);
  assert_eq!(v.state["view"]["hovered_key"]["tape_ms"], 343);
  assert_eq!(
    v.state["view"]["hovered_key"]["inspector_section"],
    "camera"
  );
  let after = v.watch_cursor();
  assert_ne!(before["view"], after["view"]);
  assert_eq!(before["playback"], after["playback"]);
  assert_eq!(v.state["view"]["visible_panels"]["inspector"], false);
  assert_eq!(v.state["view"]["inspector_section"], "color");
  let step = |id| json!({"op":"test_monitor","control":id});
  v.reject(step("speed-key-next"));
  v.reject(json!({"op":"transport","action":"next_key","inspector_section":"speed"}));
  assert_eq!(
    v.call(json!({"op":"state"}))["state"]["view"]["inspector_section"],
    "color"
  );
  v.change(step("camera-key-next"));
  assert_eq!(v.state["tape_ms"], 343);
  assert_eq!(v.state["view"]["visible_panels"]["inspector"], false);
  assert_eq!(v.state["view"]["inspector_section"], "camera");
  v.change(step("camera-key-back"));
  assert_eq!(v.state["tape_ms"], 0);
  v.reject(step("camera-key-back"));
  let mut drag = marker.clone();
  drag["drag_px"] = json!(55);
  v.change(drag);
  assert!(v.state["tape_ms"].as_u64().unwrap() > 356);
  assert_eq!(v.state["view"]["visible_panels"]["inspector"], false);
  let mut tap = marker.clone();
  tap["drag_px"] = json!(2);
  v.change(tap);
  assert!(v.state["view"]["hovered_key"].is_null());
  assert_eq!(v.state["tape_ms"], 343);
  assert_eq!(v.state["view"]["visible_panels"]["inspector"], true);
  assert_eq!(v.state["view"]["inspector_section"], "camera");
  v.change(json!({"op":"test_motion_key","shot_id":"middle",
    "inspector_section":"speed","key_index":2}));
  assert_eq!(v.state["tape_ms"], 1267);
  assert_eq!(v.state["source_ms"], 1500);
  assert_eq!(v.state["view"]["inspector_section"], "speed");
  v.change(json!({"op":"transport","action":"next_key","inspector_section":"camera"}));
  assert_eq!(v.state["tape_ms"], 1687);
  assert_eq!(v.state["view"]["inspector_section"], "camera");
  v.change(step("speed-key-back"));
  assert_eq!(v.state["tape_ms"], 1267);
  assert_eq!(v.state["view"]["inspector_section"], "speed");
  let outgoing = json!({"op":"test_motion_key","shot_id":"intro",
    "inspector_section":"camera","key_index":4});
  v.reject(outgoing.clone());
  v.change(json!({"op":"effects","action":"view","view":"framing"}));
  v.change(outgoing);
  check_frame(&v, 999, "framing", "intro", 999, "outgoing");
  v.change(json!({"op":"view","curves":false}));
  v.reject(marker);
  assert_eq!(v.timeline(), initial);
}

fn check_frame(v: &Viewer, time: u64, view: &str, shot: &str, source: u64, input: &str) {
  let state = &v.state;
  assert_eq!(state["tape_ms"], time);
  assert_eq!(state["effects"]["view"], view);
  assert_eq!(state["effects"]["input"], input);
  assert_eq!(state["shot_id"], shot);
  assert_eq!(state["source_ms"], source);
  let result = v.call(json!({"op":"effects","action":"inspect"}));
  let inspector = &result["data"]["inspector"];
  let overlap = &result["data"]["overlap"];
  assert_eq!(overlap["input"], input);
  assert_eq!(overlap[input]["shot_id"], shot);
  assert_eq!(overlap[input]["source_ms"], source);
  assert_eq!(overlap["outgoing"]["source_ms"], time);
  assert_eq!(overlap["incoming"]["source_ms"], time + 233);
  assert_eq!(
    overlap["locked"],
    !view.ends_with("_follow") && view != "program"
  );
  assert_eq!(overlap["kind"], "dissolve");
  assert_eq!(inspector["shot_id"], shot);
  assert_eq!(inspector["time_ms"], time);
  assert_eq!(inspector["source_ms"], source);
}

#[test]
#[ignore = "follows each side of a dissolve in the offscreen effects monitor"]
fn temporary_original_follows_the_playhead_until_a_side_is_locked() {
  let (_dir, mut v) = dissolve();
  let initial = v.timeline();
  let index = v.call(json!({"op":"edit_index"}));
  assert_eq!(index["data"]["events"][1]["seek_ms"], 884);
  v.change(json!({"op":"seek","event":2,"inspect":true}));
  check_frame(&v, 884, "program", "middle", 1117, "incoming");
  let details = v.call(json!({"op":"effects","action":"inspect"}));
  assert_eq!(
    details["data"]["key_navigation"]["seek_ms"],
    json!([767, 884, 1000])
  );
  let caps = v.call(json!({"op":"capabilities"}));
  for view in ["source_follow", "framing_follow"] {
    assert!(
      caps["data"]["monitor_views"]
        .as_array()
        .unwrap()
        .contains(&json!(view))
    );
  }
  let hold = |down| json!({"op":"effects","action":"hold","down":down});
  v.change(json!({"op":"seek","tape_ms":883}));
  check_frame(&v, 883, "program", "intro", 883, "outgoing");
  v.change(hold(true));
  check_frame(&v, 883, "source_follow", "intro", 883, "outgoing");
  let cursor = v.watch_cursor();
  v.change(json!({"op":"seek","tape_ms":884}));
  check_frame(&v, 884, "source_follow", "middle", 1117, "incoming");
  assert_ne!(v.watch_cursor()["effects"], cursor["effects"]);
  v.change(hold(false));
  check_frame(&v, 884, "program", "middle", 1117, "incoming");
  for (view, held, shot, at, input) in [
    ("program", "source_follow", "middle", 1117, "incoming"),
    (
      "framing_follow",
      "source_follow",
      "middle",
      1117,
      "incoming",
    ),
    ("framing", "source", "intro", 884, "outgoing"),
    (
      "framing_incoming",
      "source_incoming",
      "middle",
      1117,
      "incoming",
    ),
  ] {
    v.change(json!({"op":"effects","action":"view","view":view}));
    v.change(hold(true));
    assert_eq!(v.state["effects"]["holding"], true);
    check_frame(&v, 884, held, shot, at, input);
    v.change(hold(false));
    assert_eq!(v.state["effects"]["holding"], false);
    check_frame(&v, 884, view, shot, at, input);
  }
  v.change(json!({"op":"seek","tape_ms":1000}));
  assert!(v.state["effects"]["input"].is_null());
  assert!(v.call(json!({"op":"effects","action":"inspect"}))["data"]["overlap"].is_null());
  assert_eq!(v.timeline(), initial);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "exercises rendered tabs, key events and mouse holds without activating a window"]
fn monitor_buttons_and_keys_agree_on_the_current_original() {
  let (_dir, mut v) = dissolve();
  let click = |control| json!({"op":"test_monitor","control":control});
  v.change(json!({"op":"seek","tape_ms":1100}));
  let hide = json!({"op":"view","media_pool":false,"inspector":false});
  v.change(hide.clone());
  let initial = v.timeline();
  for (button, section) in [("studio-camera", "camera"), ("studio-speed", "speed")] {
    assert_eq!(
      v.state["view"]["monitor_sections"],
      json!(["camera", "speed"])
    );
    v.change(click(button));
    assert_eq!(v.state["view"]["inspector_section"], section);
    assert_eq!(v.state["view"]["visible_panels"]["inspector"], true);
    assert_eq!(v.state["tape_ms"], 1100);
    assert_eq!(v.state["source_ms"], 1333);
    v.change(hide.clone());
  }
  let before = v.watch_cursor();
  v.change(click("studio-source"));
  assert_eq!(v.state["view"]["monitor_sections"], json!(["speed"]));
  assert_ne!(v.watch_cursor()["view"], before["view"]);
  v.reject(click("studio-camera"));
  v.change(click("studio-program"));
  assert_eq!(v.timeline(), initial);
  v.reject(click("studio-a"));
  v.reject(click("key-b"));
  v.reject(click("key-x"));
  v.change(json!({"op":"seek","tape_ms":900}));
  assert_eq!(v.state["view"]["monitor_sections"], json!(["transition"]));
  v.reject(click("studio-speed"));
  v.change(click("studio-transition"));
  assert_eq!(v.state["view"]["inspector_section"], "transition");
  assert_eq!(v.state["view"]["visible_panels"]["inspector"], true);
  for control in ["key-b", "hold-source"] {
    v.change(json!({"op":"test_monitor","control":control,"down":true}));
    check_frame(&v, 900, "source_follow", "middle", 1133, "incoming");
    v.change(json!({"op":"test_monitor","control":control,"down":false}));
    check_frame(&v, 900, "program", "middle", 1133, "incoming");
  }
  for (button, view) in [
    ("key-g", "framing_follow"),
    ("studio-a", "framing"),
    ("studio-source", "source"),
    ("studio-a", "source_follow"),
    ("studio-b", "source_incoming"),
    ("studio-framing", "framing_incoming"),
    ("studio-b", "framing_follow"),
    ("studio-program", "program"),
  ] {
    v.change(click(button));
    if matches!(view, "source" | "framing") {
      check_frame(&v, 900, view, "intro", 900, "outgoing");
    } else {
      check_frame(&v, 900, view, "middle", 1133, "incoming");
    }
  }
}
