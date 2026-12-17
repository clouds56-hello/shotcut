use super::*;

fn setup(v: &mut Viewer) {
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"primary","patch":{"hidden":true}},
    {"action":"track","id":"v"},
    {"action":"insert","track":"v","placement":{
      "id":"insert","start_ms":200,"end_ms":1000,
      "source":{"kind":"solid","color":[1,0,0,1]},
      "surface":{"keys":[
        {"time_ms":0,"pose":{"width":0.25,"height":0.5,"x":0.25}},
        {"time_ms":800,"pose":{"width":0.25,"height":0.5,"x":0.75}}
      ]}
    }}
  ]}));
  v.change(json!({"op":"seek","tape_ms":600}));
}

#[test]
#[ignore = "checks grouped pose, camera and out point edits in an offscreen sequence"]
fn scene_precise_edits_share_the_sequence_clock_and_export() {
  let (_folder, root, mut v) = fixture();
  setup(&mut v);
  let caps = v.call(json!({"op":"capabilities"}));
  for action in ["adjust", "key"] {
    assert!(
      caps["data"]["scene_edits"]
        .as_array()
        .unwrap()
        .contains(&json!(action))
    );
  }
  assert!(
    caps["data"]["scene_adjust_fields"]["pose"]
      .as_array()
      .unwrap()
      .contains(&json!("rotation_z"))
  );
  let list = json!({"op":"scene","action":"list"});
  let original = v.call(list.clone())["data"].clone();
  let first = render(&mut v, &root, "center.png", 600);
  assert!(first.get_pixel(160, 90)[0] > 240);
  let cursor = v.watch_cursor();
  let head = v.state["edit"]["history"]["head"].clone();
  let mut edit = json!({"op":"scene","action":"apply","if_effects":original["effects_id"],"dry_run":true,"edits":[
    {"action":"adjust","id":"primary","time_ms":600,"values":{"exposure":0.5}},
    {"action":"adjust","id":"camera","time_ms":600,"values":{"rotation_y":1.5,"zoom":1.125},"key":true},
    {"action":"adjust","id":"insert","time_ms":600,"values":{"x":0.75,"rotation_z":-7.625}},
    {"action":"adjust","id":"insert","time_ms":1000,"values":{"crop_left":0.25,"crop_right":0.75}}
  ]});
  let dry = v.call(edit.clone());
  assert_eq!(dry["data"]["applied"], false);
  assert_eq!(dry["data"]["changed"], true);
  assert_eq!(v.call(list.clone())["data"], original);
  edit["dry_run"] = json!(false);
  let result = v.change(edit.clone());
  assert_eq!(result["effects_id"], dry["data"]["effects_id"]);
  assert_ne!(v.state["edit"]["history"]["head"], head);
  v.reject(edit);
  let watch = v.call(json!({"op":"watch","since":cursor}));
  assert!(
    watch["data"]["changed"]
      .as_array()
      .unwrap()
      .contains(&json!("effects"))
  );
  let modified = v.call(list.clone())["data"].clone();
  let keys = &modified["scene"]["tracks"][0]["placements"][0]["surface"]["keys"];
  assert_eq!(keys.as_array().unwrap().len(), 3);
  assert_eq!(keys[1]["time_ms"], 400);
  assert_eq!(keys[2]["time_ms"], 800);
  assert_eq!(keys[2]["pose"]["crop"], json!([0.25, 0.0, 0.75, 1.0]));
  let sample = v.call(json!({"op":"scene","action":"sample","time_ms":600}));
  assert_eq!(sample["data"]["camera"]["zoom"], 1.125);
  assert_eq!(sample["data"]["layers"][0]["pose"]["rotation"][2], -7.625);
  assert_eq!(sample["data"]["primary"]["pose"]["exposure"], 0.5);
  let moved = render(&mut v, &root, "moved.png", 600);
  assert!(moved.get_pixel(160, 90)[0] < 10);
  assert!(moved.get_pixel(240, 90)[0] > 240);
  for bad in [
    json!({"action":"adjust","id":"insert","time_ms":1200,"values":{"x":0.5}}),
    json!({"action":"adjust","id":"insert","time_ms":650,"values":{"zoom":2.0}}),
    json!({"action":"adjust","id":"primary","time_ms":700,"values":{"crop_left":1.0}}),
    json!({"action":"adjust","id":"primary","time_ms":700,"values":{}}),
    json!({"action":"adjust","id":"camera","time_ms":600,"values":{"typo":0.5}}),
    json!({"action":"key","id":"insert","time_ms":199,"enabled":true}),
  ] {
    v.reject(json!({"op":"scene","action":"apply","edits":[{"action":"key","id":"insert","time_ms":600,"enabled":false},bad]}));
  }
  assert_eq!(v.call(list.clone())["data"], modified);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.call(list.clone())["data"], original);
  assert_eq!(render(&mut v, &root, "again.png", 600), first);
  v.change(json!({"op":"redo"}));
  assert_eq!(v.call(list)["data"], modified);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks property entry and tab isolation through the hidden native Inspector"]
fn scene_controls_preserve_input_and_modify_only_the_selected_key() {
  let (_folder, root, mut v) = fixture();
  setup(&mut v);
  v.change(json!({"op":"project","action":"open","sequence_id":"second","background":true}));
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
  };
  let list = json!({"op":"scene","action":"list"});
  let original = v.call(list.clone())["data"].clone();
  let initial = v.state["edit"]["history"]["head"].clone();
  click(&mut v, "scene-track-first");
  click(&mut v, "scene-properties");
  assert_eq!(v.state["view"]["scene_properties"], true);
  click(&mut v, "scene-x");
  click(&mut v, "scene:0.5275");
  let input = &v.state["view"]["scene_input"];
  assert_eq!(input["id"], "insert");
  assert_eq!(input["time_ms"], 600);
  assert_eq!(input["valid"], true);
  let cmd = json!({"op":"scene","action":"apply","edits":[
      {"action":"adjust","id":"camera","time_ms":150,"values":{"zoom":2.0}}]});
  v.reject(cmd.clone());
  let mut background = cmd;
  background["target_sequence"] = json!("second");
  v.change(background);
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["view"]["scene_input"]["text"], "0.5275");
  assert_eq!(v.call(list.clone())["data"], original);
  click(&mut v, "key-escape");
  assert!(v.state["view"]["scene_input"].is_null());
  assert_eq!(v.state["edit"]["history"]["head"], initial);
  click(&mut v, "scene-next-key");
  assert_eq!(v.state["tape_ms"], 999);
  click(&mut v, "scene-x");
  assert_eq!(v.state["view"]["scene_input"]["time_ms"], 1000);
  click(&mut v, "scene:0.6875");
  click(&mut v, "key-enter");
  let modified = v.call(list.clone())["data"].clone();
  let keys = &modified["scene"]["tracks"][0]["placements"][0]["surface"]["keys"];
  assert_eq!(keys.as_array().unwrap().len(), 2);
  assert_eq!(keys[1]["time_ms"], 800);
  assert_eq!(keys[1]["pose"]["x"], 0.6875);
  click(&mut v, "scene-key");
  assert_eq!(
    v.call(list.clone())["data"]["scene"]["tracks"][0]["placements"][0]["surface"]["keys"]
      .as_array()
      .unwrap()
      .len(),
    1
  );
  v.reject(json!({"op":"undo"}));
  v.change(json!({"op":"undo","target_sequence":"first"}));
  assert_eq!(v.call(list.clone())["data"], modified);
  for _ in 0..3 {
    click(&mut v, "scene-scroll-down")
  }
  click(&mut v, "scene-crop-left");
  click(&mut v, "scene:1");
  click(&mut v, "key-enter");
  assert_eq!(v.state["view"]["scene_input"]["valid"], false);
  click(&mut v, "key-escape");
  assert_eq!(v.call(list.clone())["data"], modified);
  let saved = v.call(json!({"op":"session"}))["data"].clone();
  let socket = v.socket.clone();
  drop(v);
  fs::remove_file(socket).unwrap();
  fs::write(
    root.join("clips/.clip-review/session.json"),
    serde_json::to_vec(&saved).unwrap(),
  )
  .unwrap();
  let v = Viewer::launch_with(
    &root,
    &["--project", "workspace/project.cutproj", "--resume"],
  );
  assert_eq!(v.state["tape_ms"], 999);
  assert_eq!(v.state["view"]["scene_properties"], true);
  assert_eq!(v.state["view"]["scene_inspector"], "insert");
  assert_eq!(v.call(list)["data"], modified);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks provisional screen pixels and committed data in both monitor layouts"]
fn scene_value_preview_keeps_the_cut_and_the_input_pane_intact() {
  let (_folder, _root, mut v) = fixture();
  setup(&mut v);
  let press = |v: &mut Viewer, key: &str| {
    v.change(json!({"op":"test_monitor","control":key}));
  };
  let list = json!({"op":"scene","action":"list"});
  let original = v.call(list.clone())["data"].clone();
  let head = v.state["edit"]["history"]["head"].clone();
  let images = |v: &Viewer| {
    let monitor = v.capture();
    let widths = &v.state["view"]["panel_widths"];
    let left = widths["media_pool"].as_u64().unwrap() as u32;
    let width = widths["viewer"].as_u64().unwrap() as u32;
    let height = play_button_y(v, &monitor) - 160;
    let half = |x| image::imageops::crop_imm(&monitor, x, 120, width / 2 - 8, height).to_image();
    (half(left + 4), half(left + width / 2 + 4))
  };
  press(&mut v, "scene-track-first");
  press(&mut v, "scene-properties");
  let initial = images(&v);
  press(&mut v, "scene-x");
  press(&mut v, "scene:0.875");
  assert_eq!(v.state["view"]["scene_input"]["preview"], "ready");
  assert!(images(&v) != initial);
  assert_eq!(v.call(list.clone())["data"], original);
  assert_eq!(v.state["edit"]["history"]["head"], head);
  press(&mut v, "key-escape");
  assert!(images(&v) == initial);
  press(&mut v, "scene-compare");
  let pair = images(&v);
  press(&mut v, "scene-x");
  press(&mut v, "scene:0.75");
  let (source, proposed) = images(&v);
  assert!(source == pair.0 && proposed != pair.1);
  assert!(v.state["view"]["frame_difference"].is_null());
  press(&mut v, "key-up");
  assert_eq!(v.state["view"]["scene_input"]["preview"], "ready");
  press(&mut v, "key-down");
  press(&mut v, "key-enter");
  assert!(v.state["view"]["scene_input"].is_null());
  let (left, right) = images(&v);
  assert!(source == left && proposed == right);
  assert_eq!(v.state["view"]["layer_comparison"], "v");
  assert_eq!(v.state["tape_ms"], 600);
  v.change(json!({"op":"undo"}));
  assert!(images(&v) == pair);
  assert_eq!(v.call(list.clone())["data"], original);
  press(&mut v, "scene-next-key");
  press(&mut v, "scene-x");
  press(&mut v, "scene:0.25");
  assert_eq!(v.state["view"]["scene_input"]["time_ms"], 1000);
  assert_eq!(v.state["tape_ms"], 999);
  let trial = images(&v);
  press(&mut v, "key-enter");
  assert!(images(&v) == trial);
  v.change(json!({"op":"undo"}));
  let before = images(&v);
  press(&mut v, "scene-width");
  press(&mut v, "scene:0.51");
  assert!(images(&v) != before);
  press(&mut v, "key-backspace");
  press(&mut v, "key-backspace");
  assert_eq!(v.state["view"]["scene_input"]["valid"], false);
  assert!(v.state["view"]["scene_input"]["preview"].is_null());
  assert!(images(&v) == before);
  press(&mut v, "key-escape");
  assert_eq!(v.call(list)["data"], original);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "navigates scene keys in offscreen history and paired revisions"]
fn scene_key_changes_link_to_their_control_times_and_keep_the_parked_cut() {
  let (_folder, _root, mut v) = fixture();
  setup(&mut v);
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
  };
  let before = v.state["edit"]["history"]["head"].clone();
  let mut edits =
    vec![json!({"action":"adjust","id":"camera","time_ms":150,"key":true,"values":{"x":0.496175}})];
  for i in 1..=32 {
    edits.push(json!({"action":"adjust","id":"insert","time_ms":200+i*25,"values":{"rotation_z":-1.25*i as f32}}));
  }
  v.change(json!({"op":"scene","action":"apply","edits":edits}));
  let rev = v.state["edit"]["history"]["head"].clone();
  let history=v.call(json!({"op":"history","action":"diff","sequence_id":"first","revision":rev,"from_revision":before}))["data"].clone();
  assert_eq!(history["groups"].as_array().unwrap().len(), 33);
  assert_eq!(history["summary"], "33 keys");
  assert_eq!(history["groups"][0]["kind"], "camera");
  assert_eq!(history["groups"][0]["after_ms"], 150);
  assert!(history["groups"][0]["key"]["before_key_ms"].is_null());
  assert_eq!(history["groups"][32]["before_ms"], 999);
  assert_eq!(history["groups"][32]["key"]["after_key_ms"], 1000);
  v.change(
    json!({"op":"view","inspector":true,"inspector_width":250,"inspector_section":"history"}),
  );
  click(&mut v, "revision-details");
  let deadline = Instant::now() + Duration::from_secs(5);
  while v.call(json!({"op":"state"}))["state"]["view"]["revision_details"]["pending"] == true {
    assert!(Instant::now() < deadline);
    thread::sleep(Duration::from_millis(20));
  }
  let top = v.capture();
  click(&mut v, "history-scroll-down");
  assert!(v.capture() != top);
  click(&mut v, "history-scroll-up");
  click(&mut v, "change-before");
  assert_eq!(v.state["tape_ms"], 150);
  assert_eq!(v.state["edit"]["preview_revision"], before);
  click(&mut v, "change-after");
  assert_eq!(v.state["edit"]["preview_revision"], rev);
  click(&mut v, "changes-resume");
  assert_eq!(v.state["tape_ms"], 600);
  v.change(json!({"op":"edit","action":"compare_timeline","reference_revision":before}));
  let delta = |v: &Viewer| v.call(json!({"op":"edit","action":"changes"}))["data"].clone();
  let changes = delta(&v);
  assert_eq!(changes["groups"], history["groups"]);
  assert_eq!(changes["a"]["at_playhead"], json!([16]));
  assert_eq!(changes["b"]["at_playhead"], json!([16]));
  assert_eq!(changes["next"]["tape_ms"], 625);
  for (side, index, ms) in [("a", 0, 150), ("b", 32, 999), ("a", 1, 225)] {
    v.change(json!({"op":"edit","action":"locate_change","side":side,"index":index,"comparison_id":changes["comparison_id"]}));
    assert_eq!(v.state["tape_ms"], ms);
    assert_eq!(delta(&v)[side]["at_playhead"], json!([index]));
  }
  click(&mut v, "key-escape");
  assert_eq!(v.state["tape_ms"], 600);
  assert_eq!(v.state["edit"]["history"]["head"], rev);
}

#[test]
#[ignore = "moves pictures at visible frames through the agent and checks the output"]
fn scene_move_point_follows_the_displayed_frame_and_preserves_the_other_axes() {
  let (_folder, root, mut v) = fixture();
  let list = json!({"op":"scene","action":"list"});
  let edit = |id: &str, time_ms: u64, from: [f32; 2], to: [f32; 2]| {
    json!({
      "action":"move_point","id":id,"time_ms":time_ms,"from":from,"to":to
    })
  };
  let center = [0.5; 2];
  let command = |e: Value| json!({"op":"scene","action":"apply","edits":[e]});
  let original = v.call(list.clone())["data"].clone();
  v.change(command(edit("primary", 300, center, [0.4, 0.6])));
  let sample = v.call(json!({"op":"scene","action":"sample","time_ms":300}));
  assert!((sample["data"]["primary"]["pose"]["x"].as_f64().unwrap() - 0.4).abs() < 1e-6);
  v.change(json!({"op":"undo"}));
  assert_eq!(original, v.call(list.clone())["data"]);
  setup(&mut v);
  let orig = v.call(list.clone())["data"].clone();
  let movement = edit("insert", 600, center, [0.75, 0.25]);
  for bad in [
    edit("camera", 600, center, center),
    edit("primary", 600, center, center),
    edit("insert", 600, [0., 0.], center),
    edit("insert", 600, center, [0., 1.1]),
    edit("insert", 199, center, center),
    edit("insert", 1001, center, center),
  ] {
    v.reject(json!({"op":"scene","action":"apply","edits":[movement,bad]}));
  }
  assert_eq!(orig, v.call(list.clone())["data"]);
  let mut cmd = command(movement);
  cmd["dry_run"] = json!(true);
  let planned = v.call(cmd.clone())["data"]["effects_id"].clone();
  assert_eq!(orig, v.call(list.clone())["data"]);
  cmd["dry_run"] = json!(false);
  assert_eq!(v.change(cmd)["effects_id"], planned);
  let picture = render(&mut v, &root, "moved.png", 600);
  assert!(picture.get_pixel(160, 90)[0] < 10 && picture.get_pixel(240, 45)[0] > 240);
  let before =
    v.call(json!({"op":"scene","action":"sample","time_ms":999}))["data"]["layers"][0]["pose"]
      .clone();
  v.change(command(edit("insert", 1000, [0.75, 0.5], [0.5, 0.375])));
  let after =
    v.call(json!({"op":"scene","action":"sample","time_ms":999}))["data"]["layers"][0]["pose"]
      .clone();
  for (field, delta) in [("x", -0.25), ("y", -0.125)] {
    assert!(
      (after[field].as_f64().unwrap() - before[field].as_f64().unwrap() - delta).abs() < 1e-6
    );
  }
  for field in ["width", "height", "rotation", "z", "opacity", "crop"] {
    assert_eq!(after[field], before[field]);
  }
  let changed = v.call(list.clone())["data"].clone();
  let keys = &changed["scene"]["tracks"][0]["placements"][0]["surface"]["keys"];
  assert_eq!(keys.as_array().unwrap().len(), 3);
  assert_eq!(keys[1]["time_ms"], 400);
  assert_eq!(keys[2]["time_ms"], 800);
  v.change(json!({"op":"undo"}));
  v.change(json!({"op":"undo"}));
  assert_eq!(v.call(list)["data"], orig);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "moves the selected layer in a hidden Program viewer and checks the release"]
fn scene_move_drag_previews_once_and_respects_zoom_undo_and_cancel() {
  let (_folder, _root, mut v) = fixture();
  setup(&mut v);
  v.change(json!({"op":"project","action":"open","sequence_id":"second","background":true}));
  let press = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
  };
  let list = json!({"op":"scene","action":"list"});
  let orig = v.call(list.clone())["data"].clone();
  let head = v.state["edit"]["history"]["head"].clone();
  press(&mut v, "scene-track-first");
  press(&mut v, "scene-move");
  assert_eq!(v.state["view"]["scene_move"]["id"], "insert");
  press(&mut v, "primary-picture");
  assert_eq!(v.state["edit"]["history"]["head"], head);
  let hold = json!({"op":"test_monitor","control":"primary-picture","drag_px":40,"down":true});
  v.change(hold.clone());
  let drag = v.state["view"]["scene_move"].clone();
  assert_eq!(drag["dragging"], true);
  assert_eq!(drag["preview"], "ready");
  assert!(drag["to"][0].as_f64().unwrap() > 0.51);
  assert_eq!(v.call(list.clone())["data"], orig);
  let mut adjust = json!({"op":"scene","action":"apply","edits":[
    {"action":"adjust","id":"camera","time_ms":150,"values":{"zoom":1.2}}
  ]});
  v.reject(adjust.clone());
  adjust["target_sequence"] = json!("second");
  v.change(adjust);
  assert_eq!(v.state["view"]["scene_move"], drag);
  assert_eq!(v.state["sequence_id"], "first");
  press(&mut v, "key-escape");
  assert!(v.state["view"]["scene_move"].is_null());
  assert_eq!(v.state["edit"]["history"]["head"], head);
  assert_eq!(v.call(list.clone())["data"], orig);
  v.change(json!({"op":"view","viewer_zoom":2.0,"viewer_center":[0.5,0.5]}));
  press(&mut v, "scene-move");
  v.change(hold);
  let zoomed = v.state["view"]["scene_move"].clone();
  assert_eq!(zoomed["preview"], "ready");
  let x = zoomed["values"]["x"].as_f64().unwrap();
  assert!((2. * (x - 0.5) - (drag["values"]["x"].as_f64().unwrap() - 0.5)).abs() < 1e-5);
  v.change(json!({"op":"test_monitor","control":"primary-picture","down":false}));
  let pose = v.call(json!({"op":"scene","action":"sample"}))["data"]["layers"][0]["pose"].clone();
  assert_eq!(pose["x"], zoomed["values"]["x"]);
  assert_eq!(pose["y"], 0.5);
  assert_eq!(v.state["tape_ms"], 600);
  let changed = v.call(list.clone())["data"].clone();
  assert_ne!(changed, orig);
  v.change(json!({"op":"undo","target_sequence":"first"}));
  assert_eq!(v.call(list.clone())["data"], orig);
  v.change(json!({"op":"redo","target_sequence":"first"}));
  assert_eq!(v.call(list)["data"], changed);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "starts from a plain cut, cancels a drag and compares a zoomed pair"]
fn scene_move_can_start_on_plain_v1_and_leaves_the_reference_alone() {
  let (_folder, _root, mut v) = fixture();
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
  };
  let list = json!({"op":"scene","action":"list"});
  let original = v.call(list.clone())["data"].clone();
  click(&mut v, "scene-open");
  assert_eq!(v.state["view"]["scene_inspector"], "primary");
  click(&mut v, "scene-move");
  assert_eq!(v.state["view"]["scene_move"]["id"], "primary");
  v.change(json!({"op":"test_monitor","control":"cancel-primary-pan","drag_px":24}));
  assert_eq!(v.call(list.clone())["data"], original);
  assert!(v.state["view"]["scene_move"].is_null());
  click(&mut v, "scene-move");
  v.change(json!({"op":"test_monitor","control":"primary-picture","drag_px":1}));
  assert_eq!(v.call(list.clone())["data"], original);
  v.change(json!({"op":"test_monitor","control":"primary-picture","drag_px":40}));
  let moved = v.call(list.clone())["data"].clone();
  assert!(moved["scene"]["primary"]["pose"]["x"].as_f64().unwrap() > 0.5);
  assert_eq!(v.state["playing"], false);
  click(&mut v, "scene-compare");
  v.change(json!({"op":"view","viewer_zoom":2.0}));
  if v.state["view"]["scene_move"].is_null() {
    click(&mut v, "scene-move")
  }
  let region = v.state["view"]["viewer_region"].clone();
  v.change(json!({"op":"test_monitor","control":"reference-picture","drag_px":44}));
  assert_ne!(v.state["view"]["viewer_region"], region);
  assert_eq!(v.call(list.clone())["data"], moved);
  let region = v.state["view"]["viewer_region"].clone();
  v.change(json!({"op":"test_monitor","control":"primary-picture","drag_px":-34,"down":true}));
  assert_eq!(v.state["view"]["scene_move"]["preview"], "ready");
  let preview = v.capture();
  v.change(json!({"op":"test_monitor","control":"primary-picture","down":false}));
  assert_eq!(v.state["view"]["viewer_region"], region);
  let accepted = v.capture();
  let widths = &v.state["view"]["panel_widths"];
  let x = widths["media_pool"].as_u64().unwrap() as u32;
  let w = widths["viewer"].as_u64().unwrap() as u32;
  let h = play_button_y(&v, &accepted) - 160;
  assert!(
    image::imageops::crop_imm(&preview, x + 4, 120, w - 8, h).to_image()
      == image::imageops::crop_imm(&accepted, x + 4, 120, w - 8, h).to_image()
  );
  v.change(json!({"op":"undo"}));
  assert_eq!(v.call(list.clone())["data"], moved);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.call(list)["data"], original);
}
