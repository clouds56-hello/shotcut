use super::*;

fn setup() -> (tempfile::TempDir, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  let points = |id: &str, points: Value| {
    let path = root.join("clips").join(format!("{id}.json"));
    let mut clip: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    clip["time_points"] = points;
    fs::write(path, serde_json::to_vec(&clip).unwrap()).unwrap();
  };
  points(
    "middle",
    json!([
      {"time_ms":1160,"description":"First turn"},
      {"time_ms":1160,"description":"Simultaneous lift"},
      {"time_ms":1320,"description":"At the cut"},
      {"time_ms":1200,"end_ms":1680,"description":"Long turn"},
      {"time_ms":1280,"description":"Final wave"},
      {"time_ms":1880,"description":"Outside"}
    ]),
  );
  points(
    "intro",
    json!([
      {"time_ms":220,"description":"Early arrival"},
      {"time_ms":120,"end_ms":200,"description":"Before the cut"}
    ]),
  );
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(
    json!({"op":"speed","action":"set_curve","shot_id":"first-shot-id",
    "speed":{"rate":2,"keyframes":[{"source_ms":1160,"hold_ms":160}]}}),
  );
  v.change(
    json!({"op":"transition","action":"set","from":"first-shot-id",
    "to":"cutaway","kind":"dissolve","duration_ms":80}),
  );
  (dir, v)
}

#[test]
#[ignore = "checks placed clip markers on retimed sequences in a private viewer"]
fn retained_marker_times_search_navigation_and_background_index_agree() {
  let (_dir, mut v) = setup();
  let before = v.timeline();
  let markers = json!({"op":"edit_index","filter":"markers"});
  let data = v.call(markers.clone())["data"].take();
  assert_eq!(data["timeline_id"], before["timeline_id"]);
  assert_eq!(data["marker_count"], 6);
  let items = data["markers"].as_array().unwrap();
  let expected = [(1, 80), (2, 80), (4, 260), (1, 260), (5, 300), (4, 840)];
  for (i, (point, at)) in expected.into_iter().enumerate() {
    assert_eq!(items[i]["index_marker"], i + 1);
    assert_eq!(items[i]["marker"], point);
    assert_eq!(items[i]["seek_ms"], at);
  }
  assert!(items[0]["end_ms"].is_null());
  assert_eq!(items[2]["end_ms"], 1320);
  assert_eq!(items[2]["timeline_end_ms"], 320);
  assert_eq!(items[2]["duration_ms"], 60);
  assert_eq!(items[5]["start_ms"], 1440);
  assert_eq!(items[5]["timeline_end_ms"], 1080);
  assert_eq!(items[5]["shot_id"], "second-shot-id");
  assert_eq!(
    v.call(json!({"op":"edit_index","filter":"markers","offset":5,"limit":1}))["data"]["markers"],
    json!([items[5]])
  );
  v.reject(json!({"op":"seek","index_marker":0}));
  v.reject(json!({"op":"seek","index_marker":7}));
  v.reject(json!({"op":"seek","index_marker":1,"tape_ms":10}));
  v.reject(json!({"op":"seek","index_marker":1,"if_timeline":"old"}));
  v.change(json!({"op":"seek","index_marker":1,"if_timeline":data["timeline_id"]}));
  let next = json!({"op":"marks","action":"next"});
  let previous = json!({"op":"marks","action":"previous"});
  for n in 1..=6 {
    if n > 1 {
      v.change(next.clone());
    }
    let m = &items[n - 1];
    assert_eq!(v.state["marker"], m["marker"]);
    assert_eq!(v.state["tape_ms"], m["seek_ms"]);
    assert_eq!(v.state["shot_id"], m["shot_id"]);
    assert_eq!(v.state["view"]["index_marker"], n);
    assert_eq!(v.call(markers.clone())["data"]["active_marker"], n);
  }
  v.reject(next.clone());
  v.change(json!({"op":"seek","tape_ms":900}));
  assert_eq!(v.state["view"]["index_marker"], 6);
  v.change(previous.clone());
  assert_eq!(v.state["tape_ms"], 840);
  v.change(json!({"op":"view","media_pool":true,"library_mode":"index","index_filter":"markers","library_query":"SaMPle turn"}));
  let result = v.call(json!({"op":"edit_index","pool":true}))["data"].take();
  assert_eq!(result["total"], 3);
  assert_eq!(result["markers"], json!([items[0], items[2], items[5]]));
  v.change(previous.clone());
  assert_eq!(v.state["view"]["index_marker"], 3);
  v.change(previous);
  assert_eq!(v.state["view"]["index_marker"], 1);
  v.change(json!({"op":"seek","tape_ms":200}));
  v.change(json!({"op":"marks","action":"previous"}));
  assert_eq!(v.state["tape_ms"], 80);
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  let saved = v.state.clone();
  let parked = v.call(json!({"op":"edit_index","target_sequence":"first","filter":"markers"}));
  assert_eq!(parked["data"]["markers"], data["markers"]);
  assert_eq!(parked["state"]["sequence_id"], saved["sequence_id"]);
  assert_eq!(parked["state"]["tape_ms"], saved["tape_ms"]);
  assert_eq!(v.call(markers)["data"]["total"], 0);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks marker text on output and native frames in an offscreen viewer"]
fn marker_overlay_follows_the_monitored_frame_and_stays_out_of_other_views() {
  let (_dir, mut v) = setup();
  let before = v.timeline();
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  v.change(json!({"op":"view","viewer_tools":true,"timeline_markers":false}));
  v.change(json!({"op":"seek","index_marker":2}));
  assert!(v.state["view"]["viewer_marker"].is_null());
  v.change(click("viewer-markers"));
  assert_eq!(v.state["view"]["viewer_markers"], true);
  let badge = v.state["view"]["viewer_marker"].clone();
  assert_eq!(badge["description"], "Simultaneous lift");
  assert_eq!(badge["tape_ms"], 80);
  assert_eq!(badge["source_ms"], 1160);
  assert_eq!(badge["index_marker"], 2);
  v.change(json!({"op":"seek","timecode":"00:00:00:02"}));
  assert_eq!(v.state["view"]["viewer_marker"], badge);
  v.change(json!({"op":"media_pool","action":"skim","clip_id":"intro","source_ms":400}));
  assert!(v.state["view"]["viewer_marker"].is_null());
  v.change(json!({"op":"media_pool","action":"skim"}));
  assert_eq!(v.state["view"]["viewer_marker"], badge);
  v.change(click("key-viewer-markers"));
  assert_eq!(v.state["view"]["viewer_markers"], false);
  assert!(v.state["view"]["viewer_marker"].is_null());
  v.change(json!({"op":"view","viewer_markers":true,"viewer_tools":false}));
  v.change(json!({"op":"seek","index_marker":4}));
  assert_eq!(
    v.state["view"]["viewer_marker"]["description"],
    "Early arrival"
  );
  v.change(json!({"op":"seek","tape_ms":920}));
  assert_eq!(v.state["view"]["viewer_marker"]["description"], "Long turn");
  v.change(json!({"op":"seek","tape_ms":1080}));
  assert!(v.state["view"]["viewer_marker"].is_null());
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"project","action":"library"}));
  assert_eq!(v.state["view"]["viewer_markers"], false);
  v.change(json!({"op":"view","viewer_markers":true}));
  v.change(json!({"op":"seek","clip_id":"intro","source_ms":200}));
  let source = &v.state["view"]["viewer_marker"];
  assert_eq!(source["description"], "Early arrival");
  assert_eq!(source["source_ms"], 220);
  assert!(source["index_marker"].is_null());
  v.change(json!({"op":"seek","source_ms":240}));
  assert!(v.state["view"]["viewer_marker"].is_null());
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":200}));
  assert_eq!(
    v.state["view"]["viewer_marker"]["clip_id"],
    v.state["files"]["active_clip_id"]
  );
  assert_eq!(
    v.state["view"]["viewer_marker"]["description"],
    "Early arrival"
  );
  v.change(json!({"op":"seek","source_ms":1600}));
  assert_eq!(v.state["view"]["viewer_marker"]["description"], "Long turn");
  assert_eq!(v.state["view"]["viewer_marker"]["clip_id"], "middle");
  v.change(json!({"op":"seek","source_ms":2120}));
  assert!(v.state["view"]["viewer_marker"].is_null());
  v.change(json!({"op":"view","viewer_markers":false}));
  assert_eq!(v.state["view"]["viewer_markers"], false);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "exercises V1 markers in a hidden window without altering the sequence"]
fn v1_markers_cycle_and_reveal_with_and_without_the_index() {
  let (_dir, mut v) = setup();
  let before = v.timeline();
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  v.change(json!({"op":"view","media_pool":false,"library_query":"No matches","zoom":"fit"}));
  assert_eq!(v.state["view"]["timeline_markers"], true);
  v.change(click("timeline-markers"));
  assert_eq!(v.state["view"]["timeline_markers"], false);
  v.reject(click("v1-marker-first"));
  v.change(json!({"op":"view","timeline_markers":true}));
  for (i, mode) in ["none", "head_tail", "filmstrip"].into_iter().enumerate() {
    v.change(json!({"op":"view","timeline_thumbnails":mode,"video_height":32}));
    v.change(click("v1-marker-first"));
    assert_eq!(v.state["view"]["index_marker"], i % 2 + 1);
    assert_eq!(v.state["tape_ms"], 80);
    assert_eq!(v.state["view"]["visible_panels"]["media_pool"], false);
  }
  v.change(click("shift-v1-marker-first"));
  assert_eq!(v.state["view"]["visible_panels"]["media_pool"], true);
  assert_eq!(v.state["view"]["index_filter"], "markers");
  assert_eq!(v.state["view"]["library_mode"], "index");
  assert_eq!(v.state["view"]["library_query"], "");
  v.change(json!({"op":"view","library_query":"turn","timeline_markers":false}));
  v.change(json!({"op":"seek","index_marker":6,"inspect":true}));
  assert_eq!(v.state["view"]["library_query"], "turn");
  assert_eq!(v.state["view"]["index_marker"], 6);
  assert_eq!(v.state["view"]["timeline_markers"], false);
  assert_eq!(v.timeline(), before);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "exercises native pointer and keyboard events on the offscreen marker index"]
fn native_index_tabs_and_same_frame_selection() {
  let (_dir, mut v) = setup();
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  v.change(json!({"op":"view","media_pool":true,"media_pool_width":200,"library_mode":"grid"}));
  v.change(click("pool-index"));
  v.change(click("index-markers"));
  assert_eq!(v.state["view"]["index_filter"], "markers");
  v.change(click("first-index-marker"));
  assert_eq!(v.state["view"]["index_marker"], 1);
  v.change(click("key-marker-next"));
  assert_eq!(v.state["view"]["index_marker"], 2);
  v.change(click("key-marker-back"));
  assert_eq!(v.state["view"]["index_marker"], 1);
  v.change(click("index-marker-next"));
  assert_eq!(v.state["view"]["index_marker"], 2);
  v.change(click("index-marker-back"));
  assert_eq!(v.state["view"]["index_marker"], 1);
  v.change(click("index-transitions"));
  assert_eq!(v.state["view"]["index_filter"], "transitions");
  v.change(click("index-all"));
  assert_eq!(v.state["view"]["index_filter"], "all");
  assert_eq!(v.state["tape_ms"], 80);
}
