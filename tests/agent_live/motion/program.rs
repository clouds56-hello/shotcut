use super::*;

fn fixture() -> (tempfile::TempDir, Viewer) {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  documents::migrate(&root);
  write_motion_study(&root, "sample.mp4");
  let path = root.join("media/scene.json");
  let mut study: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
  study["layers"][0]["keys"][29]["opacity"] = json!(0);
  study["layers"][0]["keys"][30] =
    json!({"frame":30,"x":49,"y":37,"scale":0.18,"degrees":0,"opacity":1});
  fs::write(&path, study.to_string()).unwrap();
  let mut v = Viewer::launch_with(
    &root,
    &[
      "--project",
      "workspace/project.cutproj",
      "--mesh",
      "media/mesh.json",
    ],
  );
  v.change(json!({"op":"mesh","action":"close"}));
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let pin = v.call(json!({"op":"scene","action":"pin","motion_id":"page"}));
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"camera","camera":{"zoom":1.08},"keys":[]},
    {"action":"track","id":"art"},
    {"action":"insert","track":"art","placement":{
      "id":"sheet","start_ms":100,"end_ms":1150,"source":pin["data"]["source"],
      "time":{"in_ms":160,"rate":1.5},
      "surface":{"world":true,"fit":"contain","mask":{"shape":"ellipse","rect":[0.16,0.16,0.84,0.84]},
        "pose":{"x":0.29,"y":0.71,"z":0.08,"width":0.44,"height":0.43,
        "rotation":[-11,13,6],"crop":[0.05,0.08,0.65,0.82]}}}}
  ]}));
  v.change(json!({"op":"seek","tape_ms":620}));
  (folder, v)
}

fn sample(v: &Viewer, point: Value) -> Value {
  let r = v.call(json!({"op":"scene","action":"sample","point":point}));
  assert_eq!(r["data"]["coverage"], "texture");
  assert_eq!(r["data"]["hits"][0]["id"], "sheet", "{}", r["data"]["hits"]);
  r["data"]["hits"][0]["uv"].clone()
}

fn check(v: &Viewer, uv: &Value) {
  let m = &v.state["mesh"];
  assert_eq!(m["open"], true);
  assert_eq!(m["placement"]["id"], "sheet");
  assert_eq!(m["placement"]["changed"], false);
  assert_eq!(m["frame"], 23);
  assert_eq!(m["pick"]["point"], *uv);
  assert_eq!(m["pick"]["frame"], m["frame"]);
  assert_eq!(m["pick"]["layer_id"], "paper");
  assert_eq!(m["selected_part"]["parameter_ids"], json!(["curl"]));
  assert!(m["solo"].is_null());
  assert_eq!(v.state["tape_ms"], 620);
}

fn click(v: &mut Viewer, control: &str) {
  v.change(json!({"op":"test_monitor","control":control}));
}

#[test]
#[ignore = "reprojects a short loop with an animation ending inside the shot"]
fn observer_reuses_animation_textures_without_showing_the_layer_after_its_end() {
  let (_folder, mut v) = fixture();
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"patch","id":"sheet","patch":{"start_ms":320,"end_ms":610}}
  ]}));
  let edit = v.state["edit"].clone();
  let timeline = v.timeline();
  v.change(json!({"op":"view","perspective":"scene","timeline_mode":"shot"}));
  v.call(json!({"op":"transport","action":"loop_shot","shot_id":"cutaway"}));
  let check = |early: bool| {
    let s = until(&v, |s| {
      let t = s["tape_ms"].as_u64().unwrap();
      s["view"]["observer"]["frame_matches"] == true && if early { t < 570 } else { t >= 650 }
    });
    assert_eq!(s["playing"], true);
    assert_eq!(s["view"]["shot"]["number"], 2);
    let frame = &s["view"]["observer"]["displayed"];
    assert_eq!(frame["at_ms"], s["tape_ms"]);
    let sheet = frame["layers"]
      .as_array()
      .unwrap()
      .iter()
      .any(|l| l["track"] == 2);
    assert_eq!(sheet, early);
  };
  check(true);
  for mode in ["canvas", "scene"] {
    check(false);
    v.call(json!({"op":"view","perspective":mode}));
    check(true);
  }
  let paused = v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(paused["state"]["revision"].as_u64().unwrap());
  assert_eq!(v.timeline(), timeline);
  assert_eq!(v.state["edit"]["history"], edit["history"]);
  assert_eq!(v.state["edit"]["draft_sequences"], edit["draft_sequences"]);
}

#[test]
#[ignore = "projects a paused Program hit onto a placed animated part, with no editor change"]
fn inspect_program_point_in_the_placed_pose() {
  let (_folder, mut v) = fixture();
  let initial = v.timeline();
  let history = v.state["edit"]["history"].clone();
  assert_eq!(
    v.call(json!({"op":"capabilities"}))["data"]["mesh_inspect_program_point"],
    true
  );
  let point = json!([0.25, 0.75]);
  let uv = sample(&v, point.clone());
  assert_ne!(uv, point);
  let inspect =
    |p: Value| json!({"op":"mesh","action":"inspect","placement_id":"sheet","program_point":p});
  for miss in [json!([0.25, 1.1]), json!([0.75, 0.25]), json!([0.06, 0.75])] {
    v.reject(inspect(miss));
  }
  v.change(inspect(point.clone()));
  check(&v, &uv);
  v.change(json!({"op":"mesh","action":"close"}));
  click(&mut v, "option-program-sw");
  assert_eq!(v.state["view"]["layer_pick"]["id"], "sheet");
  // An unqualified agent request must not depend on a human's last click.
  v.change(json!({"op":"mesh","action":"inspect","placement_id":"sheet"}));
  assert!(v.state["mesh"]["pick"].is_null());
  assert!(v.state["mesh"]["selected_part"].is_null());
  v.change(json!({"op":"mesh","action":"close"}));
  assert_eq!(v.timeline(), initial);
  assert_eq!(v.state["edit"]["history"], history);
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"patch","id":"sheet","patch":{"surface":{"hidden":true}}}
  ]}));
  v.reject(inspect(point.clone()));
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), initial);
  v.change(json!({"op":"seek","tape_ms":30}));
  v.reject(inspect(point));
}

#[test]
#[ignore = "follows an Option-click into motion from Layers and Shots, then returns to that shot"]
fn open_the_picked_part_from_both_animation_buttons() {
  let (_folder, mut v) = fixture();
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  for control in ["scene-animation", "shots-mesh-1"] {
    if control.starts_with("shots") {
      v.change(json!({"op":"media_pool","action":"storyboard"}));
    }
    let board = v.state["view"]["storyboard"].clone();
    click(&mut v, "option-program-sw");
    let pick = v.state["view"]["layer_pick"].clone();
    assert_eq!(pick["id"], "sheet");
    assert_eq!(pick["kind"], "animation");
    let uv = sample(&v, pick["point"].clone());
    click(&mut v, control);
    check(&v, &uv);
    click(&mut v, "mesh-escape");
    assert!(v.state["mesh"]["selected_part"].is_null());
    assert_eq!(v.state["mesh"]["open"], true);
    click(&mut v, "mesh-escape");
    assert_eq!(v.state["mesh"]["open"], false);
    assert_eq!(v.state["tape_ms"], 620);
    assert_eq!(v.state["view"]["storyboard"], board);
    assert_eq!(v.state["view"]["scene_inspector"], "sheet");
    v.change(json!({"op":"seek","tape_ms":660}));
    click(&mut v, control);
    assert!(v.state["mesh"]["pick"].is_null());
    assert!(v.state["mesh"]["selected_part"].is_null());
    assert_eq!(v.state["mesh"]["frame"], 25);
    v.change(json!({"op":"mesh","action":"close"}));
    v.change(json!({"op":"seek","tape_ms":620}));
  }
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["edit"]["history"], history);
}

#[test]
#[ignore = "frames a selected grid without isolating it, changing its pose or editing the parent"]
fn frame_part_in_both_pictures() {
  let (_folder, mut v) = fixture();
  let before = v.timeline();
  v.change(json!({"op":"mesh","action":"inspect","placement_id":"sheet"}));
  let frame = json!({"op":"mesh","action":"frame_part"});
  v.reject(frame.clone());
  v.change(json!({"op":"mesh","action":"select_part","id":"paper"}));
  let initial = v.state["mesh"].clone();
  assert_eq!(initial["zoom"], 1.);
  assert!(initial["selected_part"]["bounds"].is_array());
  v.change(frame.clone());
  let framed = v.state["mesh"].clone();
  assert!(framed["zoom"].as_f64().unwrap() > 1.3);
  assert_ne!(framed["center"], initial["center"]);
  assert_eq!(framed["selected_part"], initial["selected_part"]);
  assert_eq!(framed["placement"], initial["placement"]);
  assert_eq!(framed["solo"], initial["solo"]);
  click(&mut v, "mesh-fit");
  assert_eq!(v.state["mesh"], initial);
  click(&mut v, "mesh-frame-part-key");
  assert_eq!(v.state["mesh"], framed);
  v.change(json!({"op":"mesh","action":"fit"}));
  click(&mut v, "mesh-frame-part");
  assert_eq!(v.state["mesh"], framed);
  v.change(json!({"op":"mesh","action":"layer","id":"paper","visible":false}));
  assert!(v.state["mesh"]["selected_part"]["bounds"].is_null());
  v.reject(frame);
  v.change(json!({"op":"mesh","action":"close"}));
  assert_eq!(v.timeline(), before);
}

#[test]
#[ignore = "enlarges tiny details only on entry and preserves a later manual Fit"]
fn frame_small_part_once_on_entry_from_program() {
  let (_folder, mut v) = fixture();
  let before = v.timeline();
  v.change(json!({"op":"seek","tape_ms":800}));
  click(&mut v, "option-program-sw");
  let pick = &v.state["view"]["layer_pick"];
  assert_eq!(pick["kind"], "animation");
  // Reproject the actual pointer, including layout rounding. It must hit
  // the same source pixel as the intended quarter point.
  let uv = sample(&v, pick["point"].clone());
  let intended = sample(&v, json!([0.25, 0.75]));
  for (axis, size) in [160., 90.].into_iter().enumerate() {
    let texel = |point: &Value| (point[axis].as_f64().unwrap() * size).floor();
    assert_eq!(texel(&uv), texel(&intended));
  }
  click(&mut v, "mesh-picked-shortcut");
  let m = &v.state["mesh"];
  assert_eq!(m["frame"], 30);
  assert_eq!(m["pick"]["point"], uv);
  assert!(m["zoom"].as_f64().unwrap() > 4.);
  assert_eq!(m["placement"]["changed"], false);
  let framing = m["zoom"].clone();
  click(&mut v, "mesh-follow-key");
  assert_eq!(v.state["mesh"]["zoom"], framing);
  assert_eq!(v.state["mesh"]["following_part"], true);
  click(&mut v, "mesh-fit");
  v.change(json!({"op":"mesh","action":"pick","point":uv}));
  assert_eq!(v.state["mesh"]["selected_part"]["id"], "paper");
  assert_eq!(v.state["mesh"]["zoom"], 1.0);
  v.change(json!({"op":"mesh","action":"close"}));
  assert_eq!(v.state["tape_ms"], 800);
  assert_eq!(v.timeline(), before);
}

#[test]
#[ignore = "returns to the exact Program pixel after checking a moving input"]
fn frame_check_keeps_the_picked_part_only_at_the_same_instant() {
  let (_folder, mut v) = fixture();
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  for (open, close) in [
    ("check-picked-shortcut", "key-escape"),
    ("shots-check-1", "scene-compare-close"),
  ] {
    if open == "shots-check-1" {
      click(&mut v, "project-shots");
    }
    click(&mut v, "option-program-sw");
    let pick = v.state["view"]["layer_pick"].clone();
    assert_eq!(pick["id"], "sheet");
    let uv = sample(&v, pick["point"].clone());
    click(&mut v, open);
    assert!(v.state["view"]["layer_pick"].is_null());
    assert_eq!(v.state["view"]["layer_comparison"], "art");
    assert_eq!(v.state["view"]["layer_continuity"]["placement_id"], "sheet");
    assert_eq!(v.state["tape_ms"], 620);
    click(&mut v, close);
    assert_eq!(v.state["view"]["layer_pick"], pick);
    click(&mut v, "mesh-picked-shortcut");
    check(&v, &uv);
    v.change(json!({"op":"mesh","action":"close"}));
    // A second click on the same pick cycles to the image behind it.
    // Start a fresh pick for the next route.
    v.change(json!({"op":"seek","tape_ms":660}));
    v.change(json!({"op":"seek","tape_ms":620}));
  }
  click(&mut v, "option-program-sw");
  assert_eq!(v.state["view"]["layer_pick"]["id"], "sheet");
  click(&mut v, "check-picked-shortcut");
  v.change(json!({"op":"seek","tape_ms":800}));
  click(&mut v, "key-escape");
  assert!(v.state["view"]["layer_pick"].is_null());
  assert_eq!(v.state["tape_ms"], 800);
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["edit"]["history"], history);
}

#[test]
#[ignore = "follows a moving part in both pictures through a hidden pose without editing"]
fn following_keeps_a_visible_pose_and_holds_on_missing_frames() {
  let (_folder, mut v) = fixture();
  let before = v.timeline();
  v.change(json!({"op":"mesh","action":"inspect","placement_id":"sheet"}));
  let follow = json!({"op":"mesh","action":"follow_part","enabled":true});
  v.reject(follow.clone());
  v.change(json!({"op":"mesh","action":"select_part","id":"paper"}));
  let seek = |frame| json!({"op":"mesh","action":"seek","frame":frame});
  v.change(seek(30));
  click(&mut v, "mesh-follow-part");
  let small = v.state["mesh"].clone();
  assert_eq!(small["following_part"], true);
  assert_eq!(small["follow_visible"], true);
  assert!(small["zoom"].as_f64().unwrap() > 6.);
  let centered = |m: &Value| {
    let b = &m["selected_part"]["bounds"];
    for i in 0..2 {
      let expected = (b[i].as_f64().unwrap() + b[i + 2].as_f64().unwrap()) * 0.5;
      assert!((m["center"][i].as_f64().unwrap() - expected).abs() < 1e-5);
    }
  };
  centered(&small);
  v.change(seek(29));
  let held = &v.state["mesh"];
  assert_eq!(held["following_part"], true);
  assert_eq!(held["follow_visible"], false);
  assert_eq!(held["center"], small["center"]);
  assert_eq!(held["zoom"], small["zoom"]);
  v.change(seek(28));
  let large = v.state["mesh"].clone();
  centered(&large);
  assert_eq!(large["follow_visible"], true);
  assert_ne!(large["center"], small["center"]);
  assert!(large["zoom"].as_f64().unwrap() < 2.);
  v.change(seek(30));
  assert_eq!(v.state["mesh"]["zoom"], small["zoom"]);
  click(&mut v, "mesh-follow-key");
  assert_eq!(v.state["mesh"]["following_part"], false);
  v.change(seek(28));
  assert_eq!(v.state["mesh"]["center"], small["center"]);
  click(&mut v, "mesh-follow-key");
  centered(&v.state["mesh"]);
  click(&mut v, "mesh-fit");
  assert_eq!(v.state["mesh"]["following_part"], false);
  v.change(follow);
  v.change(json!({"op":"mesh","action":"select_part","id":null}));
  assert_eq!(v.state["mesh"]["following_part"], false);
  assert_eq!(v.state["mesh"]["placement"]["changed"], false);
  v.change(json!({"op":"mesh","action":"close"}));
  assert_eq!(v.timeline(), before);
}
