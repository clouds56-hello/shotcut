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

fn align(viewer: &str, edge: &str) -> Value {
  json!({"op":"viewer_durations","action":"match","viewer":viewer,"edge":edge})
}

#[test]
#[ignore = "compares the playable ranges of two offscreen viewers and adjusts a single edge"]
fn duration_matches_preserve_the_other_three_points_and_both_playheads() {
  let (_folder, mut v) = setup(false, 1120);
  let timeline = v.timeline();
  let cursor = (
    v.state["tape_ms"].clone(),
    v.state["source_viewer"]["source_ms"].clone(),
  );
  let caps = v.call(json!({"op":"capabilities"}));
  assert_eq!(
    caps["data"]["viewer_durations_actions"],
    json!(["state", "match"])
  );
  let state = json!({"op":"viewer_durations","action":"state"});
  let read = v.call(state.clone());
  let d = &read["data"];
  assert_eq!(d, &v.state["viewer_durations"]);
  assert_eq!(d["timeline"]["kind"], "full");
  assert_eq!(d["source"]["kind"], "full");
  assert_eq!(d["source"]["display"], "00:01.000");
  assert_eq!(d["timeline"]["duration_ms"], 1360);
  assert!(d["difference_ms"].is_null());
  v.change(tape(201, 682));
  v.change(source("in"));
  let left = &v.state["viewer_durations"]["source"];
  assert_eq!(left["kind"], "preview");
  assert_eq!(left["duration_ms"], 481);
  assert_eq!(left["end_ms"], 1601);
  assert_eq!(v.state["viewer_durations"]["can_match"], false);
  v.reject(align("source", "in"));
  v.change(json!({"op":"view","preview_marks":false}));
  let left = &v.state["viewer_durations"]["source"];
  assert_eq!(left["kind"], "partial");
  assert_eq!(left["duration_ms"], 880);
  v.change(json!({"op":"view","preview_marks":true}));
  v.change(source("mark_all"));
  let before = v.watch_cursor();
  let d = &v.state["viewer_durations"];
  assert_eq!(d["difference_ms"], 519);
  assert_eq!(d["source"]["match_in_ms"], 1519);
  assert_eq!(d["source"]["match_out_ms"], 1481);
  assert!(d["timeline"]["match_in_ms"].is_null());
  assert_eq!(d["timeline"]["match_out_ms"], 1201);
  assert_eq!(d["can_match"], true);
  v.reject(align("timeline", "in"));
  let mut stale = align("source", "out");
  stale["if_timeline"] = json!("stale");
  v.reject(stale);
  assert_eq!(v.watch_cursor(), before);
  v.change(align("source", "in"));
  let after = v.watch_cursor();
  assert_eq!(after["timeline"], before["timeline"]);
  assert_ne!(after["playback"], before["playback"]);
  assert_eq!(v.state["viewer_durations"]["difference_ms"], 0);
  assert_eq!(v.state["viewer_durations"]["can_match"], false);
  assert_eq!(v.state["source_viewer"]["in_ms"], 1519);
  assert_eq!(v.state["source_viewer"]["out_ms"], 2000);
  assert_eq!(v.state["timeline_marks"]["range"], json!(201..682));
  assert_eq!(v.call(source("reference"))["data"]["start_ms"], 1519);
  v.reject(align("timeline", "in"));
  v.change(tape(73, 1050));
  assert_eq!(v.state["viewer_durations"]["difference_ms"], -496);
  v.change(align("timeline", "in"));
  assert_eq!(v.state["timeline_marks"]["range"], json!(569..1050));
  assert_eq!(v.state["source_viewer"]["in_ms"], 1519);
  assert_eq!(
    (
      v.state["tape_ms"].clone(),
      v.state["source_viewer"]["source_ms"].clone()
    ),
    cursor
  );
  v.change(source("hide"));
  assert!(v.call(state)["data"].is_null());
  v.reject(align("source", "out"));
  assert_eq!(v.timeline(), timeline);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "uses the measured duration controls on a narrow hidden split viewer"]
fn duration_controls_apply_only_the_clicked_side_and_respect_bounds() {
  let (_folder, mut v) = setup(true, 1120);
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  let timeline = v.timeline();
  v.change(source("mark_all"));
  v.change(tape(201, 682));
  for (side, clock, length) in [
    ("source", "source-clock", "source-duration"),
    ("timeline", "program-clock", "timeline-duration"),
  ] {
    v.change(click(length));
    assert!(v.state["view"]["clock_input"].is_null());
    v.change(click(clock));
    assert_eq!(v.state["view"]["clock_input"]["clock"], side);
    v.change(click("key-escape"));
  }
  v.change(click("match-timeline-in"));
  assert_eq!(v.state["timeline_marks"]["range"], json!(201..682));
  assert_eq!(v.state["playing"], false);
  v.change(click("toggle-preview-marks"));
  v.reject(click("match-source-out"));
  v.change(click("toggle-preview-marks"));
  v.change(click("match-source-out"));
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  assert_eq!(v.state["source_viewer"]["out_ms"], 1481);
  assert_eq!(v.state["source_viewer"]["in_ms"], 1000);
  assert_eq!(v.state["timeline_marks"]["range"], json!(201..682));
  v.reject(click("match-source-out"));
  v.change(tape(130, 921));
  v.change(click("match-timeline-out"));
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  assert_eq!(v.state["timeline_marks"]["range"], json!(130..611));
  assert_eq!(v.state["viewer_durations"]["difference_ms"], 0);
  assert_eq!(v.timeline(), timeline);
}

fn source_adjust(edge: &str, at: u64) -> Value {
  json!({"op":"source_viewer","action":"adjust","edge":edge,"source_ms":at})
}

#[test]
#[ignore = "retains source sample boundaries in a hidden video viewer"]
fn adjusting_a_source_mark_uses_samples_and_keeps_timeline_time() {
  let (_folder, mut v) = setup(false, 1120);
  let timeline = v.timeline();
  let at = v.state["tape_ms"].clone();
  v.reject(source_adjust("in", 1111));
  v.change(source("mark_all"));
  v.reject(source_adjust("in", 999));
  v.reject(source_adjust("out", 2000));
  v.change(source_adjust("in", 1295));
  assert_eq!(v.state["source_viewer"]["in_ms"], 1280);
  assert_eq!(v.state["source_viewer"]["source_ms"], 1280);
  v.change(source_adjust("out", 1537));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1520);
  assert_eq!(v.state["source_viewer"]["out_ms"], 1560);
  assert_eq!(v.state["viewer_durations"]["source"]["duration_ms"], 280);
  v.change(source_adjust("in", 1940));
  assert_eq!(v.state["viewer_durations"]["source"]["duration_ms"], 40);
  assert_eq!(v.state["source_viewer"]["in_ms"], 1520);
  assert_eq!(v.state["source_viewer"]["out_ms"], 1560);
  assert_eq!(v.state["tape_ms"], at);
  assert_eq!(v.timeline(), timeline);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "drags the two mini ruler pairs with a narrow hidden viewer"]
fn mini_ruler_handles_move_one_edge_cancel_and_keep_single_frames_reachable() {
  let (_folder, mut v) = setup(true, 1120);
  let timeline = v.timeline();
  let drag = |control: &str, dx: i32| json!({"op":"test_monitor","control":control,"drag_px":dx});
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  v.change(json!({"op":"view","media_pool":false,"inspector":false,"snapping":false}));
  v.change(tape(105, 905));
  v.change(source("mark_all"));
  let tape_position = v.state["tape_ms"].clone();
  v.change(drag("cancel-source-grip-in", 58));
  assert_eq!(v.state["source_viewer"]["in_ms"], 1000);
  assert_eq!(v.state["source_viewer"]["source_ms"], 1120);
  v.change(drag("source-grip-in", 58));
  let start = v.state["source_viewer"]["in_ms"].as_u64().unwrap();
  assert!(start > 1000 && start < 1500);
  assert_eq!(start % 40, 0);
  assert_eq!(v.state["source_viewer"]["source_ms"], start);
  assert_eq!(v.state["source_viewer"]["out_ms"], 2000);
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  assert_eq!(v.state["tape_ms"], tape_position);
  v.change(drag("source-grip-out", -68));
  let end = v.state["source_viewer"]["out_ms"].as_u64().unwrap();
  assert!(end < 2000 && end > start);
  assert_eq!(v.state["source_viewer"]["in_ms"], start);
  assert_eq!(v.state["source_viewer"]["source_ms"], end - 40);
  assert_eq!(
    v.state["viewer_durations"]["source"]["duration_ms"],
    end - start
  );
  v.change(drag("cancel-source-grip-out", -39));
  assert_eq!(v.state["source_viewer"]["out_ms"], end);
  assert_eq!(v.state["source_viewer"]["source_ms"], end - 40);

  // The miniature ruler covers all 1360 ms even with only 500 ms visible on V1.
  v.change(json!({"op":"view","fixed_playhead":true,"zoom":"frames"}));
  let span = &v.state["view"]["viewport"];
  assert_eq!(
    span["end"].as_u64().unwrap() - span["start"].as_u64().unwrap(),
    500
  );
  v.change(drag("cancel-record-grip-out", -48));
  assert_eq!(v.state["tape_ms"], tape_position);
  assert_eq!(v.state["timeline_marks"]["range"], json!(105..905));
  v.change(drag("record-grip-in", 40));
  let left = v.state["timeline_marks"]["in_ms"].as_u64().unwrap();
  assert!((230..=267).contains(&left), "In moved to {left} ms");
  assert_eq!(v.state["timeline_marks"]["out_ms"], 905);
  assert_eq!(v.state["source_viewer"]["source_ms"], end - 40);
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  v.change(drag("record-grip-out", -45));
  assert_eq!(v.state["timeline_marks"]["in_ms"], left);
  assert!(v.state["timeline_marks"]["out_ms"].as_u64().unwrap() < 905);
  assert_eq!(
    v.state["tape_ms"],
    v.state["timeline_marks"]["last_frame_ms"]
  );

  v.change(source_adjust("in", 1000));
  v.change(source_adjust("out", 1000));
  v.change(tape(1320, 1360));
  v.change(click("source-grip-out"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1000);
  v.change(drag("source-grip-out", 56));
  assert!(v.state["source_viewer"]["out_ms"].as_u64().unwrap() > 1040);
  v.change(drag("source-grip-in", 22));
  assert!(v.state["source_viewer"]["in_ms"].as_u64().unwrap() > 1000);
  v.change(drag("record-grip-in", -63));
  assert!(v.state["timeline_marks"]["in_ms"].as_u64().unwrap() < 1320);
  v.change(drag("record-grip-out", -31));
  assert!(v.state["timeline_marks"]["out_ms"].as_u64().unwrap() < 1360);
  assert_eq!(v.timeline(), timeline);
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
  let length = &v.state["preview_marks"]["duration_ms"];
  for viewer in ["source", "timeline"] {
    assert_eq!(v.state["viewer_durations"][viewer]["kind"], "preview");
    assert_eq!(&v.state["viewer_durations"][viewer]["duration_ms"], length);
  }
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
