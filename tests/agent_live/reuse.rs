use super::*;

fn setup() -> (tempfile::TempDir, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  // Two different clip IDs intersect in one recording. An exact copy
  // under a different recording name must not introduce a third use.
  fs::copy(root.join("media/sample.mp4"), root.join("media/other.mp4")).unwrap();
  for (name, file, start) in [("middle", "sample.mp4", 300), ("outro", "other.mp4", 0)] {
    let path = root.join(format!("clips/{name}.json"));
    let mut clip: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    clip["source_file"] = json!(file);
    clip["start_ms"] = json!(start);
    fs::write(path, serde_json::to_vec(&clip).unwrap()).unwrap();
  }
  let shots = json!({"schema_version":1,"shots":[
    {"shot_id":"rise","clip_id":"intro","start_ms":0,"end_ms":800},
    {"shot_id":"turn","clip_id":"middle","start_ms":400,"end_ms":1200},
    {"shot_id":"other","clip_id":"outro","start_ms":0,"end_ms":800},
    {"shot_id":"return","clip_id":"middle","start_ms":1000,"end_ms":1400}
  ]});
  fs::write(root.join("first.json"), serde_json::to_vec(&shots).unwrap()).unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  v.reject(json!({"op":"view","timeline_reuse":true}));
  v.reject(json!({"op":"seek","index_reuse":1}));
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  (dir, v)
}

#[test]
#[ignore = "checks source reuse in a private viewer with retimes, holds, trims and parked edits"]
fn reused_ranges_follow_the_retained_source_and_shot_clock() {
  let (_dir, mut v) = setup();
  let read = json!({"op":"edit_index","filter":"reused"});
  let initial = v.call(read.clone())["data"].take();
  assert_eq!(initial["group_count"], 2);
  assert_eq!(initial["reuse_count"], 4);
  assert_eq!(initial["reused"][0]["timeline_start_ms"], 400);
  v.change(json!({"op":"speed","action":"set_curve","shot_id":"rise",
    "speed":{"rate":2,"keyframes":[{"source_ms":500,"hold_ms":160}]}}));
  let before = v.timeline();
  let result = v.call(read.clone());
  assert_eq!(result["state"]["revision"], v.state["revision"]);
  let data = &result["data"];
  assert_eq!(data["timeline_id"], before["timeline_id"]);
  let items = &data["reused"];
  let expected = [
    ("rise", 1, 400, 800, 200, 560),
    ("turn", 1, 400, 800, 560, 960),
    ("turn", 2, 1000, 1200, 1160, 1360),
    ("return", 2, 1000, 1200, 2160, 2360),
  ];
  for (i, (shot, group, start, end, from, to)) in expected.into_iter().enumerate() {
    let item = &items[i];
    assert_eq!(item["index_reuse"], i + 1);
    assert_eq!(item["group"], group);
    assert_eq!(item["shot_id"], shot);
    assert_eq!(item["start_ms"], start);
    assert_eq!(item["end_ms"], end);
    assert_eq!(item["timeline_start_ms"], from);
    assert_eq!(item["timeline_end_ms"], to);
    assert_eq!(item["duration_ms"], to - from);
    v.change(json!({"op":"seek","index_reuse":i+1,"if_timeline":before["timeline_id"]}));
    assert_eq!(v.state["shot_id"], shot);
    assert_eq!(v.state["tape_ms"], from);
    assert_eq!(v.state["view"]["index_reuse"], i + 1);
    assert_eq!(v.call(read.clone())["data"]["active_reuse"], i + 1);
  }
  for command in [
    json!({"op":"seek","index_reuse":0}),
    json!({"op":"seek","index_reuse":5}),
    json!({"op":"seek","index_reuse":2,"index_marker":1}),
    json!({"op":"seek","index_reuse":2,"tape_ms":0}),
    json!({"op":"seek","index_reuse":2,"if_timeline":initial["timeline_id"]}),
  ] {
    v.reject(command);
  }
  v.change(json!({"op":"seek","tape_ms":960}));
  assert!(v.state["view"]["index_reuse"].is_null());
  v.change(json!({"op":"view","library_mode":"index","index_filter":"reused","library_query":"SAMPLE turn"}));
  let filtered = v.call(json!({"op":"edit_index","pool":true,"offset":1,"limit":1}));
  assert_eq!(filtered["data"]["total"], 3);
  assert_eq!(filtered["data"]["reused"], json!([items[2]]));
  v.change(json!({"op":"seek","index_reuse":1,"inspect":true}));
  assert_eq!(v.state["view"]["library_query"], "");
  assert_eq!(v.state["view"]["index_filter"], "reused");
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"trim","shots":[{"shot_id":"turn","start_ms":800,"end_ms":1000}]}));
  assert_eq!(v.state["view"]["reuse_count"], 0);
  assert_eq!(v.call(read.clone())["data"]["total"], 0);
  v.change(json!({"op":"undo"}));
  let restored = v.call(read.clone());
  assert_eq!(restored["data"]["timeline_id"], before["timeline_id"]);
  assert_eq!(restored["data"]["reused"], *items);
  assert_eq!(restored["data"]["active_reuse"], 1);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  assert_eq!(v.call(read)["data"]["total"], 0);
  let parked = v.call(json!({"op":"edit_index","filter":"reused","target_sequence":"first"}));
  assert_eq!(parked["data"]["reused"], *items);
  assert_eq!(parked["state"]["sequence_id"], "second");
  assert_eq!(parked["state"]["tape_ms"], v.state["tape_ms"]);
}

#[test]
#[ignore = "matches source time across three intersecting trims in a hidden sequence"]
fn reuse_matches_wrap_and_skip_shots_outside_the_source_time() {
  let (_dir, mut v) = setup();
  let read = json!({"op":"edit_index","filter":"reused"});
  let jump = json!({"op":"transport","action":"match_reuse"});
  let caps = v.call(json!({"op":"capabilities"}));
  assert!(
    caps["data"]["transport_actions"]
      .as_array()
      .unwrap()
      .contains(&json!("match_reuse"))
  );
  v.change(json!({"op":"trim","shots":[{"shot_id":"return","start_ms":600,"end_ms":1000}]}));
  v.change(json!({"op":"speed","action":"set_curve","shot_id":"rise",
    "speed":{"rate":2,"keyframes":[{"source_ms":500,"hold_ms":160}]}}));
  let before = v.timeline();
  v.change(json!({"op":"seek","tape_ms":40}));
  v.reject(jump.clone());
  assert!(v.call(read.clone())["data"]["next_match"].is_null());
  v.change(json!({"op":"seek","tape_ms":320}));
  let during_hold = v.call(read.clone());
  assert_eq!(during_hold["data"]["group_count"], 1);
  assert_eq!(during_hold["data"]["reuse_count"], 3);
  assert_eq!(
    during_hold["data"]["next_match"],
    json!({
      "index_reuse":2,"source_ms":500,"tape_ms":660,"shot_id":"turn"
    })
  );
  v.reject(json!({"op":"transport","action":"match_reuse","if_timeline":"stale"}));
  v.change(jump.clone());
  assert_eq!(v.state["tape_ms"], 660);
  v.change(jump.clone());
  assert_eq!(v.state["shot_id"], "rise");
  assert_eq!(v.state["tape_ms"], 250);
  v.change(json!({"op":"seek","tape_ms":510}));
  for (shot, time) in [("turn", 860), ("return", 2260), ("rise", 510)] {
    let next = &v.call(read.clone())["data"]["next_match"];
    assert_eq!(next["source_ms"], 700);
    assert_eq!(next["tape_ms"], time);
    v.change(jump.clone());
    assert_eq!(v.state["shot_id"], shot);
    assert_eq!(v.state["tape_ms"], time);
  }
  v.change(json!({"op":"seek","tape_ms":2480}));
  v.change(jump);
  assert_eq!(v.state["shot_id"], "turn");
  assert_eq!(v.state["tape_ms"], 1080);
  assert_eq!(v.timeline(), before);
}

#[test]
#[ignore = "checks both inputs during a dissolve and the retained transition handles"]
fn reuse_seeks_choose_the_requested_side_of_a_transition() {
  let (_dir, mut v) = setup();
  v.change(json!({"op":"transition","action":"set","from":"rise","to":"turn","kind":"dissolve","duration_ms":160}));
  v.change(json!({"op":"seek","index_reuse":2}));
  assert_eq!(v.state["tape_ms"], 640);
  assert_eq!(v.state["shot_id"], "turn");
  assert_eq!(v.state["view"]["index_reuse"], 2);
  v.change(json!({"op":"transition","action":"set","from":"rise","to":"turn","kind":"dissolve","duration_ms":160,"alignment":"start"}));
  let result = v.call(json!({"op":"edit_index","filter":"reused"}));
  let items = &result["data"]["reused"];
  assert_eq!(items[0]["end_ms"], 960);
  assert_eq!(items[0]["timeline_end_ms"], 960);
  assert_eq!(items[1]["end_ms"], 960);
  v.change(json!({"op":"seek","index_reuse":2}));
  assert_eq!(v.state["view"]["index_reuse"], 2);
  assert_eq!(v.state["tape_ms"], 800);
  assert_eq!(v.state["shot_id"], "turn");
  v.change(json!({"op":"transport","action":"match_reuse"}));
  assert_eq!(v.state["tape_ms"], 400);
  assert_eq!(v.state["shot_id"], "rise");
  v.change(json!({"op":"transport","action":"match_reuse"}));
  assert_eq!(v.state["tape_ms"], 800);
  assert_eq!(v.state["shot_id"], "turn");
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks colored V1 ranges and index controls in a hidden window"]
fn reuse_index_and_v1_bars_follow_a_display_toggle_without_an_edit() {
  let (_dir, mut v) = setup();
  let before = v.timeline();
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  v.change(
    json!({"op":"view","timeline_options":true,"media_pool":true,"media_pool_width":200,
    "library_mode":"index","zoom":"fit","timeline_thumbnails":"none","inspector":false}),
  );
  v.change(click("index-reused"));
  assert_eq!(v.state["view"]["index_filter"], "reused");
  v.change(json!({"op":"view","media_pool":false,"library_mode":"grid","library_query":"missing"}));
  let parked = v.state["tape_ms"].clone();
  v.change(click("v1-reuse-index"));
  assert_eq!(v.state["view"]["library_mode"], "index");
  assert_eq!(v.state["view"]["index_filter"], "reused");
  assert_eq!(v.state["view"]["library_query"], "");
  assert_eq!(v.state["tape_ms"], parked);
  v.change(click("first-index-reuse"));
  assert_eq!(v.state["tape_ms"], 400);
  assert_eq!(v.state["view"]["index_reuse"], 1);
  let colored = |v: &Viewer| {
    let frame = v.capture();
    let count = |rgb: [u8; 3]| {
      frame
        .enumerate_pixels()
        .filter(|&(x, _, pixel)| {
          x > frame.width() / 3 && pixel.0.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) <= 2)
        })
        .count()
    };
    (count([255, 172, 69]), count([229, 131, 255]))
  };
  let shown = colored(&v);
  let cursor = v.watch_cursor();
  v.change(click("timeline-reuse"));
  assert_eq!(v.state["view"]["timeline_reuse"], false);
  v.reject(click("v1-reuse-index"));
  let hidden = colored(&v);
  assert!(
    shown.0 > hidden.0 + 40 && shown.1 > hidden.1 + 40,
    "{shown:?}, {hidden:?}"
  );
  let changed = v.call(json!({"op":"watch","since":cursor,"timeout_ms":0}));
  assert!(
    changed["data"]["changed"]
      .as_array()
      .unwrap()
      .contains(&json!("view"))
  );
  assert_eq!(
    v.call(json!({"op":"edit_index","pool":true}))["data"]["total"],
    4
  );
  v.change(json!({"op":"view","timeline_reuse":true}));
  assert_eq!(colored(&v), shown);
  v.change(json!({"op":"view","library_query":"rise"}));
  v.change(json!({"op":"seek","tape_ms":600}));
  v.change(click("match-reuse"));
  assert_eq!(v.state["shot_id"], "turn");
  assert_eq!(v.state["tape_ms"], 1000);
  assert_eq!(v.state["view"]["library_query"], "");
  v.change(click("match-reuse"));
  assert_eq!(v.state["tape_ms"], 600);
  assert_eq!(v.timeline(), before);
}
