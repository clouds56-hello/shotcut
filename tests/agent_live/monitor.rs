use super::*;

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
