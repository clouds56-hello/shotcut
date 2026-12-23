use super::*;

fn marked(v: &Value) -> bool {
  settled(v) && v["motion_trails"]["b"]["marked"] == true && v["layer_pick_pending"] == false
}

#[test]
fn option_click_measures_the_covered_layer_and_drag_still_orbits() -> Result<()> {
  let (_tmp, project, app) = fixture("marked-layer", 1400, 850)?;
  let origin = app.ready()?;
  let size = json!({"width":640,"height":360});
  let duration = review_core::Time::seconds(5);
  let span = json!({"start":review_core::Time::ZERO,"duration":duration});
  let added=app.send(json!({"op":"apply","token":origin["token"],"edits":[
    {"op":"create","id":"paper","name":"Two sheets","object":{"kind":"scene_2d","size":size,"duration":duration,
      "layers":[
        {"id":"back","source":"sky","span":span,"transform":size},
        {"id":"top","source":"sky","span":span,"transform":size}
      ]}}
  ]}))?;
  app.wait(|v| v["token"] == added["token"])?;
  let bytes = documents(&project)?;
  app.send(json!({"op":"select_source","id":"paper","at":review_core::Time::seconds(1)}))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"orbit","yaw":0.,"pitch":0.,"zoom":1.}))?;
  app.send(json!({"op":"guides","visible":false}))?;
  let start = app.ready()?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let click = || app.send(json!({"op":"pointer_test","alt":true,"from":[743,244]}));
  click()?;
  let first = app.wait(marked)?;
  assert_eq!(first["expanded_layer"], json!(["paper", "top"]));
  assert_eq!(first["observer"], start["observer"]);
  let point = &first["motion_trails"]["point"];
  assert_eq!(point["input"], "sky");
  assert!(point["uv"][0].as_f64().unwrap() > 0.54);
  let b = &first["motion_trails"]["b"];
  assert_eq!(point["uv"], b["target"]["uv"]);
  assert!(b["exact"]["camera"].is_null());
  let sample = app.send(
    json!({"op":"anchor_point","scene":"paper","at":first["shown_at"],"target":b["target"]}),
  )?;
  assert_eq!(sample["world"], b["exact"]["point"]["world"]);
  let painted = app.capture_layout("placed")?;
  assert!(painted["inspector_rows"]["links"]["clear-motion-point"].is_array());
  app.press_control("clear-motion-point")?;
  let defaults = app.wait(|v| settled(v) && v["motion_trails"]["b"]["marked"] == false)?;
  assert_eq!(
    defaults["motion_trails"]["b"]["target"]["uv"],
    json!([0.5, 0.5])
  );
  assert!(defaults["motion_trails"]["point"].is_null());
  app.send(json!({"op":"preview_layer","owner":"paper","layer":"top","mode":"hidden"}))?;
  app.ready()?;
  click()?;
  let behind = app.wait(|v| marked(v) && v["expanded_layer"][1] == "back")?;
  assert_eq!(behind["motion_trails"]["b"]["target"]["layer"], "back");
  app.send(json!({"op":"pointer_test","alt":true,"from":[743,244],"to":[673,251]}))?;
  let moved = app.wait(marked)?;
  assert_ne!(moved["observer"], behind["observer"]);
  assert_eq!(moved["motion_trails"], behind["motion_trails"]);
  key("shift-p")?;
  app.wait(|v| settled(v) && v["motion_trails"]["point"].is_null())?;
  assert_eq!(documents(&project)?, bytes);
  app.quit()
}

#[test]
fn inspect_the_same_grid_coordinate_through_a_new_stage_and_a_focus_change() -> Result<()> {
  let (_tmp, project, app) = fixture("marked-pair", 860, 560)?;
  let origin = app.ready()?;
  let read =
    |id: &str| -> Result<Value> { Ok(app.send(json!({"op":"object","id":id}))?["object"].clone()) };
  let mut stage = read("crossing")?;
  stage["kind"] = json!("scene_3d");
  let sheet = stage["layers"]
    .as_array_mut()
    .unwrap()
    .iter_mut()
    .find(|item| item["id"] == "clouds")
    .unwrap();
  sheet["transform"]["yaw"] = json!(19.);
  let mut shot = read("wide")?;
  shot["source"] = json!("bent");
  shot["tracking"] = json!({"target":{"layer":"clouds","uv":[0.33,0.49],"space":"surface"}});
  shot["camera"]["lens"] = json!({"focus_distance":3400.,"aperture":48.});
  let edited = app.send(json!({"op":"apply","token":origin["token"],"edits":[
    {"op":"create","id":"bent","name":"Angled view","object":stage},
    {"op":"replace","id":"wide","object":shot}
  ]}))?;
  app.wait(|v| v["token"] == edited["token"])?;
  let bytes = documents(&project)?;
  app.send(seek(5, 1))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"history_panel","open":false}))?;
  app.send(json!({"op":"layer_details","scene":"bent","layer":"clouds"}))?;
  app.send(json!({"op":"motion_trails","enabled":true}))?;
  let automatic = app.wait(rebuilt::both)?;
  let mark =
    |u: f64| app.send(json!({"op":"motion_point","scene":"bent","layer":"clouds","uv":[u,0.51]}));
  assert!(mark(-0.01).is_err());
  mark(0.74)?;
  let ready =
    |v: &Value| rebuilt::both(v) && marked(v) && v["motion_trails"]["a"]["marked"] == true;
  let pair = app.wait(ready)?;
  for side in ["a", "b"] {
    let path = &pair["motion_trails"][side];
    let exact = &path["exact"];
    assert_eq!(
      path["target"],
      json!({"layer":"clouds","uv":[0.74,0.51],"space":"surface"})
    );
    let mut request = json!({"op":"motion_path","scope":path["scope"],"target":path["target"],"at":path["at"],"samples":2});
    if side == "a" {
      request["revision"] = origin["base"].clone();
    }
    assert_eq!(app.send(request)?["path"]["samples"][1], *exact);
    assert_eq!(
      exact["camera"],
      automatic["motion_trails"][side]["exact"]["camera"]
    );
    assert_eq!(
      exact["tracked"],
      automatic["motion_trails"][side]["exact"]["tracked"]
    );
    assert_eq!(path["point_depth"]["world_z"], exact["point"]["world"][2]);
  }
  let b = &pair["motion_trails"]["b"];
  assert!(b["point_depth"]["blur_radius_px"].is_number());
  assert_ne!(
    b["point_depth"]["world_z"],
    pair["shown_layer_depth"]["b"]["world_z"]
  );
  assert_eq!(pair["shown_layer_depth"], automatic["shown_layer_depth"]);
  let offset = &pair["motion_trails"]["offset"];
  assert!(automatic["motion_trails"]["offset"].is_null());
  assert_eq!(offset["size"], shot["size"]);
  for (i, axis) in ["width", "height"].into_iter().enumerate() {
    let gate = |side: &str| {
      pair["motion_trails"][side]["exact"]["point"]["gate"][i]
        .as_f64()
        .unwrap()
    };
    let change = gate("b") - gate("a");
    assert_eq!(offset["normalized"][i], change);
    assert_eq!(
      offset["pixels"][i],
      change * shot["size"][axis].as_f64().unwrap()
    );
  }
  let ui = app.capture_layout("paired")?;
  let point_row = |view: &Value| view["inspector_rows"]["links"]["pose-point"].is_array();
  assert!(point_row(&ui));
  assert!(ui["inspector_rows"]["links"]["pose-z"].is_array());
  assert!(ui["inspector_rows"]["links"]["point-offset"].is_array());
  assert!(ui["inspector_rows"]["links"]["clear-motion-point"].is_array());
  let mode = |mode: &str| app.send(json!({"op":"mode","mode":mode}));
  mode("camera")?;
  let clean = app.ready()?;
  assert!(clean["shown_motion_point"]["a"].is_null() && clean["shown_motion_point"]["b"].is_null());
  let unmarked = app.capture_layout("unmarked-camera")?;
  assert!(!point_row(&unmarked));
  let header = |v: &Value| {
    v["inspector_rows"]["links"]["selected-input"][1]
      .as_f64()
      .unwrap()
  };
  assert_eq!(
    header(&unmarked),
    header(&ui),
    "the Camera controls pushed the selected layer under the tab bar"
  );
  app.send(json!({"op":"guides","visible":true}))?;
  let camera = app.ready()?;
  for side in ["a", "b"] {
    super::monitor::check(
      &pair["motion_trails"][side],
      &camera["shown_motion_point"][side],
      false,
    );
  }
  let paired_camera = app.capture_layout("pair-camera")?;
  assert!(point_row(&paired_camera));
  assert_eq!(header(&paired_camera), header(&ui));
  super::follow::compare_while_paused(&app, &camera)?;
  mode("canvas")?;
  let canvas = app.capture_layout("pair-canvas")?;
  assert!(point_row(&canvas));
  assert_eq!(header(&canvas), header(&ui));
  for side in ["a", "b"] {
    super::monitor::check(
      &pair["motion_trails"][side],
      &canvas["shown_motion_point"][side],
      true,
    );
  }
  mode("scene")?;
  let restored = app.wait(ready)?;
  let mut with_camera = pair["motion_trails"].clone();
  with_camera["point"]["camera"] = json!(true);
  assert_eq!(restored["motion_trails"], with_camera);
  let top = |v: &Value| v["inspector_rows"]["links"]["selected-input"].is_null();
  app.send(json!({"op":"scroll_test","at":[774,214],"delta":8000.0}))?;
  app.wait(top)?;
  mode("camera")?;
  assert!(top(&app.capture_layout("manual-camera")?));
  mode("scene")?;
  assert!(top(&app.capture_layout("manual-scene")?));
  app.wait(ready)?;
  let hold = |blocked| app.send(json!({"op":"delay_video_test","blocked":blocked,"paused":true}));
  hold(true)?;
  app.send(json!({"op":"orbit","yaw":-44.,"pitch":21.,"zoom":1.2}))?;
  assert_eq!(app.view()?["motion_trails"], with_camera);
  hold(false)?;
  app.wait(ready)?;
  app.send(json!({"op":"inspect_input","id":"bent","at":review_core::Time::seconds(1)}))?;
  assert!(app.ready()?["motion_trails"]["point"].is_null());
  app.send(json!({"op":"source_back"}))?;
  let back = app.wait(ready)?;
  assert_eq!(back["motion_trails"], with_camera);
  let see = |mode: &str| {
    app.send(json!({"op":"preview_layer","owner":"bent","layer":"clouds","mode":mode}))
  };
  see("hidden")?;
  let hidden = app.wait(|v| ready(v) && v["motion_trails"]["b"]["show_part"] == false)?;
  assert!(hidden["motion_trails"]["offset"].is_null());
  assert!(hidden["motion_trails"]["b"]["point_depth"].is_null());
  assert!(!point_row(&app.capture_layout("hidden-point")?));
  see("shown")?;
  let restored = app.wait(|v| ready(v) && v["motion_trails"]["b"]["show_part"] == true)?;
  assert_eq!(&restored["motion_trails"]["offset"], offset);
  app.send(json!({"op":"clear_motion_point"}))?;
  app.wait(|v| rebuilt::both(v) && v["motion_trails"] == automatic["motion_trails"])?;
  mark(0.4)?;
  app.wait(ready)?;
  app.send(json!({"op":"layer_details","scene":"bent","layer":"cabin"}))?;
  assert!(app.ready()?["motion_trails"]["point"].is_null());
  mark(0.6)?;
  app.wait(ready)?;
  app.send(json!({"op":"reset_preview"}))?;
  assert!(app.ready()?["motion_trails"]["point"].is_null());
  assert_eq!(documents(&project)?, bytes);
  app.quit()
}
