use super::*;

fn setup(narrow: bool) -> (tempfile::TempDir, Viewer) {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  if narrow {
    narrow_session(&root);
  }
  let mut v = Viewer::launch_with(&root, &["--project", "project.json", "--resume"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  (folder, v)
}

fn jog(steps: i32) -> Value {
  json!({"op":"transport","action":"jog","frames":steps})
}

fn seek(at: u64) -> Value {
  json!({"op":"seek","tape_ms":at})
}

fn load_source() -> Value {
  json!({"op":"source_viewer","action":"load","clip_id":"middle","source_ms":1480})
}

#[test]
#[ignore = "moves by output frames and independent recording samples in a hidden viewer"]
fn jog_actions_obey_both_clocks_and_keep_the_other_pane_untouched() {
  let (_folder, mut v) = setup(false);
  let caps = v.call(json!({"op":"capabilities"}));
  for list in ["transport_actions", "source_viewer_actions"] {
    assert!(
      caps["data"][list]
        .as_array()
        .unwrap()
        .contains(&json!("jog"))
    );
  }
  v.reject(jog(0));
  v.reject(jog(32768));
  v.reject(json!({"op":"transport","action":"jog","frames":1.5}));
  v.reject(json!({"op":"transport","action":"jog","frames":1,"if_timeline":"stale"}));
  v.reject(json!({"op":"source_viewer","action":"jog","frames":2}));
  v.change(seek(313));
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":196,"end_ms":1110}));
  v.change(load_source());
  v.change(json!({"op":"source_viewer","action":"in"}));
  let source = v.state["source_viewer"].clone();
  let timeline = v.timeline();
  let before = v.watch_cursor();
  for (frames, at) in [(2, 366), (-2, 300), (-20, 0), (100, 1360), (-2, 1300)] {
    v.change(jog(frames));
    assert_eq!(v.state["tape_ms"], at);
    assert_eq!(v.state["playing"], false);
    assert_eq!(v.state["source_viewer"], source);
    assert_eq!(v.state["timeline_marks"]["range"], json!(196..1110));
  }
  let after = v.watch_cursor();
  assert_eq!(before["timeline"], after["timeline"]);
  assert_ne!(before["playback"], after["playback"]);
  let move_source = |frames| json!({"op":"source_viewer","action":"jog","frames":frames});
  v.reject(move_source(0));
  for (frames, at) in [(2, 1560), (-3, 1440), (-50, 1000), (35, 2000), (-2, 1920)] {
    v.change(move_source(frames));
    assert_eq!(v.state["source_viewer"]["source_ms"], at);
    assert_eq!(v.state["source_viewer"]["range"], source["range"]);
    assert_eq!(v.state["tape_ms"], 1300);
    assert!(v.state["jog"].is_null());
  }
  assert_eq!(v.timeline(), timeline);
}

#[test]
#[ignore = "checks the current file and clip sample boundaries in a private media library"]
fn jog_in_files_and_clips_uses_recorded_samples_without_opening_a_sequence() {
  let (_folder, mut v) = setup(true);
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":1480}));
  v.change(jog(4));
  assert_eq!(v.state["source_ms"], 1640);
  assert_eq!(v.state["view"]["page"], "files");
  v.change(json!({"op":"files","action":"clips","clip_id":"middle"}));
  v.change(json!({"op":"seek","clip_id":"middle","source_ms":1480}));
  v.change(jog(-4));
  assert_eq!(v.state["source_ms"], 1320);
  assert_eq!(v.state["view"]["page"], "clips");
  v.change(jog(-20));
  assert_eq!(v.state["source_ms"], 1000);
  #[cfg(feature = "visual-tests")]
  {
    v.change(drag("jog", 20));
    assert_eq!(v.state["source_ms"], 1200);
    v.change(drag("cancel-jog", 60));
    assert_eq!(v.state["source_ms"], 1200);
    v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":1480}));
    v.change(drag("jog", -12));
    assert_eq!(v.state["source_ms"], 1360);
  }
}

#[cfg(feature = "visual-tests")]
fn drag(control: &str, dx: i32) -> Value {
  json!({"op":"test_monitor","control":control,"drag_px":dx})
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "drags actual grips at minimum width with only the intended viewer changing"]
fn jog_grips_report_an_anchor_until_release_or_escape_and_keep_marks() {
  let (_folder, mut v) = setup(true);
  v.change(json!({"op":"view","media_pool":true,"inspector":true,"snapping":true}));
  v.change(
    json!({"op":"transition","action":"set","from":"first-shot-id","to":"cutaway",
    "kind":"dissolve","duration_ms":200,"alignment":"start"}),
  );
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":196,"end_ms":1110}));
  v.change(seek(311));
  let timeline = v.timeline();
  v.change(drag("jog", 3));
  assert_eq!(v.state["tape_ms"], 311);
  // Reverse through the exact off-grid anchor in one continuous
  // gesture. Each move starts at the previous pointer location.
  for (dx, at) in [(24, 500), (-24, 311), (-12, 233), (12, 311)] {
    v.change(json!({"op":"test_monitor","control":"jog","drag_px":dx,"down":true}));
    assert_eq!(v.state["jog"]["origin_ms"], 311);
    assert_eq!(v.state["tape_ms"], at);
  }
  v.change(json!({"op":"test_monitor","control":"jog","down":false}));
  v.change(drag("cancel-jog", 36));
  assert_eq!(v.state["tape_ms"], 311);
  assert!(v.state["jog"].is_null());
  v.change(drag("jog", 8));
  assert_eq!(v.state["tape_ms"], 366);
  v.change(load_source());
  v.change(json!({"op":"source_viewer","action":"mark_all"}));
  let marks = v.state["source_viewer"]["range"].clone();
  let mut hold = drag("source-jog", 20);
  hold["down"] = true.into();
  v.change(hold);
  assert_eq!(v.state["source_viewer"]["source_ms"], 1680);
  assert_eq!(
    v.state["jog"],
    json!({
      "viewer":"source","clock":"source","origin_ms":1480,"target_ms":1680,"requested_frames":5
    })
  );
  v.reject(jog(-1));
  v.reject(json!({"op":"test_monitor","control":"jog","down":false}));
  v.change(json!({"op":"test_monitor","control":"key-escape"}));
  assert!(v.state["jog"].is_null());
  assert_eq!(v.state["source_viewer"]["source_ms"], 1480);
  v.change(drag("source-jog", -16));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1320);
  assert_eq!(v.state["tape_ms"], 366);
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  let mut hold = drag("jog", -24);
  hold["down"] = true.into();
  v.change(hold);
  assert_eq!(v.state["jog"]["origin_ms"], 366);
  assert_eq!(v.state["jog"]["target_ms"], 166);
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  v.change(json!({"op":"test_monitor","control":"jog","down":false}));
  assert!(v.state["jog"].is_null());
  assert_eq!(v.state["tape_ms"], 166);
  assert_eq!(v.state["source_viewer"]["source_ms"], 1320);
  assert_eq!(v.state["source_viewer"]["range"], marks);
  assert_eq!(v.state["timeline_marks"]["range"], json!(196..1110));
  assert_eq!(v.timeline(), timeline);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks separate marked playback and loop buttons in both Source layouts"]
fn source_range_buttons_stop_the_loop_and_preserve_marked_frames() {
  let (_folder, mut v) = setup(true);
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  v.change(seek(250));
  v.change(load_source());
  for compact in [true, false] {
    v.change(json!({"op":"view","media_pool":compact,"inspector":compact}));
    v.change(json!({"op":"source_viewer","action":"seek","source_ms":1120}));
    v.change(click("source-in"));
    v.change(json!({"op":"source_viewer","action":"seek","source_ms":1880}));
    v.change(click("source-out"));
    let marks = json!({"start_ms":1120,"end_ms":1920});
    assert_eq!(v.state["source_viewer"]["range"], marks);
    v.change(click("source-loop"));
    until(&v, |s| s["source_viewer"]["looping"] == true);
    v.change(click("source-loop"));
    assert_eq!(v.state["source_viewer"]["playing"], false);
    assert_eq!(v.state["source_viewer"]["looping"], false);
    assert_eq!(v.state["source_viewer"]["range"], marks);
    v.change(click("source-play-range"));
    let once = until(&v, |s| s["source_viewer"]["playing_range"] == true);
    assert_eq!(once["source_viewer"]["looping"], false);
    until(&v, |s| s["source_viewer"]["playing"] == false);
    v.change(click("source-clear"));
    assert!(v.state["source_viewer"]["range"].is_null());
    assert_eq!(v.state["tape_ms"], 250);
  }
}
