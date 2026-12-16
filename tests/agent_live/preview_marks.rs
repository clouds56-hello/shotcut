use super::*;

fn setup(narrow: bool, at: u64) -> (tempfile::TempDir, Viewer) {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  if narrow {
    narrow_session(&root);
  }
  let mut v = Viewer::launch_with(&root, &["--project", "project.json", "--resume"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"source_viewer","action":"load","clip_id":"middle","source_ms":at}));
  (folder, v)
}

fn source(action: &str) -> Value {
  json!({"op":"source_viewer","action":action})
}

fn preview(action: &str) -> Value {
  json!({"op":"preview_marks","action":action})
}

fn adjust(duration_ms: u64) -> Value {
  json!({"op":"preview_marks","action":"adjust","duration_ms":duration_ms})
}

fn tape(start_ms: u64, end_ms: u64) -> Value {
  json!({"op":"timeline_marks","action":"set","start_ms":start_ms,"end_ms":end_ms})
}

#[test]
#[ignore = "checks source marks, exact timing, reference and insufficient handles in a hidden viewer"]
fn implied_source_edges_use_recording_time_and_keep_explicit_marks_separate() {
  let (_folder, mut v) = setup(false, 1120);
  let timeline = v.timeline();
  let caps = v.call(json!({"op":"capabilities"}));
  assert_eq!(
    caps["data"]["preview_marks_actions"],
    json!(["state", "go", "adopt", "fit", "adjust"])
  );
  v.change(tape(201, 681));
  v.reject(preview("adopt"));
  assert!(v.state["preview_marks"].is_null());
  let before = v.watch_cursor();
  v.change(source("in"));
  let mark = v.call(preview("state"));
  assert_eq!(
    mark["data"],
    json!({"viewer":"source","edge":"out","at_ms":1600,
    "start_ms":1120,"end_ms":1600,"duration_ms":480,"required_ms":480,"shortfall_ms":0,
    "max_duration_ms":880,"visible":true,"dragging":false})
  );
  assert_eq!(v.state["preview_marks"], mark["data"]);
  assert!(v.state["source_viewer"]["out_ms"].is_null());
  assert_eq!(v.call(source("reference"))["data"]["end_ms"], 1600);
  let after = v.watch_cursor();
  assert_ne!(before["playback"], after["playback"]);
  assert_eq!(before["timeline"], after["timeline"]);
  v.reject(preview("fit"));
  v.reject(adjust(881));
  v.reject(adjust(0));
  v.reject(json!({"op":"preview_marks","action":"adopt","if_timeline":"stale"}));
  v.change(preview("go"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1560);
  v.change(json!({"op":"view","preview_marks":false}));
  assert_eq!(v.state["preview_marks"]["visible"], false);
  assert_eq!(v.call(source("reference"))["data"]["end_ms"], 2000);
  v.change(source("go_in"));
  v.change(source("go_out"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1560);
  v.change(json!({"op":"view","preview_marks":true}));
  v.change(adjust(491));
  assert_eq!(v.state["timeline_marks"]["range"], json!(201..692));
  assert_eq!(v.state["preview_marks"]["at_ms"], 1611);
  v.change(preview("adopt"));
  assert!(v.state["preview_marks"].is_null());
  assert_eq!(v.state["source_viewer"]["out_ms"], 1611);
  v.change(source("clear_in"));
  assert_eq!(v.state["preview_marks"]["edge"], "in");
  v.change(tape(0, 920));
  assert_eq!(v.state["preview_marks"]["shortfall_ms"], 309);
  assert_eq!(v.state["preview_marks"]["at_ms"], 1000);
  v.reject(preview("adopt"));
  v.change(preview("fit"));
  assert_eq!(v.state["timeline_marks"]["range"], json!(309..920));
  v.change(adjust(412));
  assert_eq!(v.state["timeline_marks"]["range"], json!(508..920));
  v.change(preview("go"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1199);
  v.change(source("hide"));
  assert!(v.state["preview_marks"].is_null());
  v.reject(preview("go"));
  v.change(source("show"));
  v.change(preview("adopt"));
  assert_eq!(v.state["source_viewer"]["in_ms"], 1199);
  assert_eq!(v.timeline(), timeline);
}

#[test]
#[ignore = "checks implied timeline marks and the last output frame without modifying the cut"]
fn implied_output_edges_anchor_the_other_end_of_the_source() {
  let (_folder, mut v) = setup(false, 1120);
  let timeline = v.timeline();
  v.change(source("mark_all"));
  v.change(tape(701, 1020));
  v.change(json!({"op":"timeline_marks","action":"clear_out"}));
  assert_eq!(v.state["preview_marks"]["viewer"], "timeline");
  assert_eq!(v.state["preview_marks"]["shortfall_ms"], 341);
  v.change(preview("fit"));
  assert_eq!(v.state["source_viewer"]["out_ms"], 1659);
  v.change(adjust(299));
  assert_eq!(v.state["source_viewer"]["out_ms"], 1299);
  let hit = v.call(json!({"op":"timeline_snap","tape_ms":1003,"tolerance_ms":4}));
  assert_eq!(hit["data"]["snap_target"]["target"], "out");
  assert_eq!(hit["data"]["snap_target"]["tape_ms"], 1000);
  v.change(json!({"op":"timeline_marks","action":"go_out"}));
  assert_eq!(v.state["tape_ms"], 966);
  v.change(preview("adopt"));
  assert_eq!(v.state["timeline_marks"]["range"], json!(701..1000));
  v.change(json!({"op":"timeline_marks","action":"clear_in"}));
  assert_eq!(v.state["preview_marks"]["edge"], "in");
  v.reject(adjust(300));
  v.change(adjust(121));
  assert_eq!(v.state["source_viewer"]["in_ms"], 1178);
  v.change(preview("go"));
  assert_eq!(v.state["tape_ms"], 879);
  assert_eq!(v.state["source_viewer"]["source_ms"], 1120);
  v.change(preview("adopt"));
  assert_eq!(v.state["timeline_marks"]["range"], json!(879..1000));
  assert_eq!(v.timeline(), timeline);
}

#[test]
#[ignore = "previews both sides of a three-point edit and stops stale loops in a hidden window"]
fn play_and_loop_follow_the_visible_span_without_writing_the_fourth_mark() {
  let (_folder, mut v) = setup(false, 1120);
  v.change(tape(200, 680));
  v.change(source("in"));
  v.change(source("play_range"));
  let stopped = until(&v, |s| {
    s["source_viewer"]["playing_range"] == false && s["source_viewer"]["ready"] == true
  });
  assert_eq!(stopped["source_viewer"]["source_ms"], 1600);
  assert!(stopped["source_viewer"]["out_ms"].is_null());
  v.change(source("loop"));
  until(&v, |s| s["source_viewer"]["looping"] == true);
  v.change(tape(200, 717));
  assert_eq!(v.state["source_viewer"]["looping"], false);
  v.change(preview("adopt"));
  v.change(json!({"op":"timeline_marks","action":"clear_out"}));
  v.call(json!({"op":"timeline_marks","action":"play"}));
  finished(&mut v);
  assert_eq!(v.state["tape_ms"], 700);
  assert!(v.state["timeline_marks"]["out_ms"].is_null());
  v.call(json!({"op":"timeline_marks","action":"loop"}));
  until(&v, |s| s["timeline_marks"]["playback"] == "loop");
  let change = v.call(source("clear_out"));
  v.wait_for(change["state"]["revision"].as_u64().unwrap());
  assert!(v.state["timeline_marks"]["playback"].is_null());
  assert!(v.state["preview_marks"].is_null());
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "uses actual offscreen preview grips, badge, shortcut and timeline ruler"]
fn preview_grips_change_only_the_opposite_mark_on_release() {
  let (_folder, mut v) = setup(true, 1120);
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  let hold = |control: &str, dx: i32| json!({"op":"test_monitor","control":control,"drag_px":dx,"down":true});
  let release = |control: &str| json!({"op":"test_monitor","control":control,"down":false});
  let timeline = v.timeline();
  v.change(tape(210, 690));
  v.change(source("in"));
  v.change(click("preview-source"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1560);
  v.change(click("toggle-preview-marks"));
  assert_eq!(v.state["preview_marks"]["visible"], false);
  v.change(click("toggle-preview-marks"));
  v.change(hold("preview-source", 19));
  assert_eq!(v.state["preview_marks"]["dragging"], true);
  assert!(v.state["preview_marks"]["duration_ms"].as_u64().unwrap() > 480);
  assert_eq!(v.state["timeline_marks"]["out_ms"], 690);
  v.reject(preview("adopt"));
  v.change(click("key-escape"));
  assert_eq!(v.state["preview_marks"]["duration_ms"], 480);
  v.change(hold("preview-source", -20));
  let length = v.state["preview_marks"]["duration_ms"].as_u64().unwrap();
  assert!(length < 480);
  v.change(release("preview-source"));
  assert_eq!(v.state["timeline_marks"]["out_ms"], 210 + length);
  assert!(v.state["source_viewer"]["out_ms"].is_null());
  v.change(click("preview-mark-action"));
  assert_eq!(v.state["source_viewer"]["out_ms"], 1120 + length);
  v.change(json!({"op":"timeline_marks","action":"clear_in"}));
  v.change(click("preview-timeline"));
  assert_eq!(v.state["tape_ms"], 210);
  v.change(hold("preview-ruler", 22));
  v.change(release("preview-ruler"));
  assert!(v.state["source_viewer"]["in_ms"].as_u64().unwrap() > 1120);
  assert_eq!(v.state["source_viewer"]["out_ms"], 1120 + length);
  assert!(v.state["timeline_marks"]["in_ms"].is_null());
  v.change(click("key-go-in"));
  assert_eq!(v.state["tape_ms"], v.state["preview_marks"]["start_ms"]);
  v.change(source("mark_all"));
  v.change(click("preview-mark-action"));
  assert_eq!(v.state["preview_marks"]["shortfall_ms"], 0);
  v.change(click("preview-mark-action"));
  assert_eq!(v.state["timeline_marks"]["in_ms"], 0);
  assert_eq!(v.timeline(), timeline);
}
