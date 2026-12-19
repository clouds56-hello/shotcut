use super::*;

#[test]
#[ignore = "seeks the scene camera in a hidden sequence without editing its keys"]
fn scene_camera_lane_shares_the_inspector_clock_and_stays_out_of_history() {
  let (_dir, _root, mut v) = fixture();
  let click = |control| json!({"op":"test_monitor","control":control});
  let key = |n| json!({"op":"test_motion_key","inspector_section":"scene_camera","key_index":n});
  v.reject(click("scene-camera-track"));
  let end = v.timeline()["duration_ms"].as_u64().unwrap();
  let keys =
    [164, 165, 531, end].map(|time_ms| json!({"time_ms":time_ms,"camera":{"zoom":1.3,"z":1.25}}));
  v.change(
    json!({"op":"scene","action":"apply","target_sequence":"first","edits":[
      {"action":"primary","patch":{"world":true}},
      {"action":"camera","camera":{},"keys":keys}
    ]}),
  );
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"view","media_pool":false,"inspector":false,"curves":true,"zoom":"fit"}));
  v.change(json!({"op":"seek","tape_ms":33}));
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  let mut hover = key(3);
  hover["hover_only"] = json!(true);
  v.change(hover);
  assert_eq!(v.state["tape_ms"], 33);
  let state = &v.state["view"]["hovered_key"];
  assert_eq!(state["inspector_section"], "scene_camera");
  assert_eq!(state["key_index"], 3);
  assert_eq!(state["shot_id"], Value::Null);
  assert_eq!(state["tape_ms"], 531);
  assert!(state["value"].as_str().unwrap().contains("1.30"));
  v.change(key(3));
  assert_eq!(v.state["tape_ms"], 531);
  assert_eq!(v.state["view"]["scene_inspector"], "camera");
  assert_eq!(v.state["view"]["visible_panels"]["inspector"], true);
  v.change(click("scene-camera-key-back"));
  assert_eq!(v.state["tape_ms"], 165);
  v.change(click("key-previous-key"));
  assert_eq!(v.state["tape_ms"], 164);
  v.reject(click("scene-camera-key-back"));
  v.change(click("key-next-key"));
  assert_eq!(v.state["tape_ms"], 165);
  v.change(json!({"op":"transport","action":"next_key"}));
  assert_eq!(v.state["tape_ms"], 531);
  v.change(click("scene-camera-key-next"));
  assert_eq!(v.state["tape_ms"], end - 1);
  v.reject(click("scene-camera-key-next"));
  v.change(click("camera-track"));
  assert_eq!(v.state["view"]["inspector_section"], "camera");
  assert_eq!(v.state["view"]["scene_inspector"], Value::Null);
  v.change(click("scene-camera-track"));
  assert_eq!(v.state["view"]["scene_inspector"], "camera");
  let mut drag = key(3);
  drag["drag_px"] = json!(38);
  v.change(drag);
  assert!(v.state["tape_ms"].as_u64().unwrap() > 540);
  v.change(json!({"op":"view","curves":false}));
  v.reject(key(3));
  v.reject(click("scene-camera-track"));
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["edit"]["history"], history);
  assert_eq!(v.state["edit"]["draft_sequences"], json!([]));
}

#[test]
#[ignore = "zooms a motion group and filters sparse tracks in a compact offscreen viewer"]
fn scene_camera_group_and_layer_filter_leave_the_program_alone() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  let shots = (0..90)
    .map(|n| json!({"shot_id":format!("s-{n}"),"clip_id":"middle","start_ms":1000,"end_ms":1320}))
    .collect::<Vec<_>>();
  fs::write(
    root.join("first.json"),
    json!({"schema_version":1,"shots":shots}).to_string(),
  )
  .unwrap();
  documents::migrate(&root);
  narrow_session(&root);
  let mut v = Viewer::launch_with(
    &root,
    &["--project", "workspace/project.cutproj", "--resume"],
  );
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let item = |id: &str, start_ms, end_ms| json!({"id":id,"placements":[{"id":format!("input-{id}"),"start_ms":start_ms,"end_ms":end_ms,"source":{"kind":"solid","color":[0,0,1,1]}}]});
  let tracks = [
    item("floor", 5100, 5900),
    item("late", 14000, 17000),
    item("near", 5400, 5900),
    item("early", 0, 300),
  ];
  let keys = (0..8)
    .map(|n| json!({"time_ms":5500+n*12,"camera":{"z":n as f32/100.0}}))
    .collect::<Vec<_>>();
  v.change(json!({"op":"scene","action":"apply","edits":[{"action":"replace","scene":{"camera_keys":keys,"tracks":tracks}}]}));
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"seek","tape_ms":5500}));
  v.change(json!({"op":"view","zoom":"fit","curves":true,"media_pool":false,"inspector":false,"preview_visibility":{"tracks":{"near":false}}}));
  let initial = v.timeline();
  let history = v.state["edit"]["history"].clone();
  let click = |control| json!({"op":"test_monitor","control":control});
  assert_eq!(v.state["view"]["timeline_layer_rows"], json!([5, 4, 3, 2]));
  v.change(json!({"op":"test_motion_key","inspector_section":"scene_camera","key_index":1,"hover_only":true}));
  assert_eq!(
    v.state["view"]["hovered_key"]["group"],
    json!({"count":8,"start_ms":5500,"end_ms":5584})
  );
  v.change(click("scene-camera-group"));
  assert_eq!(v.state["tape_ms"], 5500);
  assert_eq!(v.state["view"]["viewport_span_ms"], 1000);
  assert_eq!(v.state["view"]["visible_panels"]["inspector"], false);
  v.change(click("timeline-options"));
  v.change(click("timeline-occupied-only"));
  assert_eq!(v.state["view"]["timeline_occupied_only"], true);
  assert_eq!(v.state["view"]["timeline_layer_rows"], json!([4, 2]));
  assert_eq!(
    v.state["view"]["preview_visibility"]["tracks"]["near"],
    false
  );
  v.change(click("timeline-options"));
  v.change(json!({"op":"seek","tape_ms":15500}));
  assert_eq!(v.state["view"]["timeline_layer_rows"], json!([3]));
  v.change(click("scene-camera-gap-prev"));
  assert_eq!(v.state["tape_ms"], 5584);
  assert_eq!(v.state["view"]["scene_inspector"], "camera");
  v.change(json!({"op":"seek","tape_ms":800}));
  v.change(click("scene-camera-gap-next"));
  assert_eq!(v.state["tape_ms"], 5500);
  v.change(json!({"op":"seek","tape_ms":23500}));
  assert_eq!(v.state["view"]["timeline_layer_rows"], json!([]));
  v.change(click("show-all-layer-tracks"));
  assert_eq!(v.state["view"]["timeline_occupied_only"], false);
  assert_eq!(v.state["view"]["timeline_layer_rows"], json!([5, 4, 3, 2]));
  v.change(json!({"op":"view","timeline_occupied_only":true,"zoom":"fit"}));
  assert_eq!(v.state["view"]["timeline_layer_rows"], json!([5, 4, 3, 2]));
  assert_eq!(
    v.state["view"]["preview_visibility"]["tracks"]["near"],
    false
  );
  assert_eq!(v.state["edit"]["history"], history);
  assert_eq!(v.timeline(), initial);
  assert_eq!(v.state["edit"]["draft_sequences"], json!([]));
}
