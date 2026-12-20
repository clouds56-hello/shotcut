use super::*;

#[test]
#[ignore = "inspects both sides of a change in drawing order in a narrow window"]
fn motion_draw_order_survives_selection_pinning_and_export() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  documents::migrate(&root);
  narrow_session(&root);
  write_motion_study(&root, "sample.mp4");
  let path = root.join("media/scene.json");
  let mut scene: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
  scene["schema_version"] = json!(3);
  let mut cover = scene["layers"][0].clone();
  cover["id"] = json!("cover");
  cover["label"] = json!("Blue cover");
  cover["file"] = json!("cover.png");
  for k in &mut cover["keys"].as_array_mut().unwrap()[8..18] {
    k["z_index"] = json!(-1);
  }
  scene["layers"].as_array_mut().unwrap().push(cover);
  image::RgbaImage::from_pixel(72, 50, image::Rgba([15u8, 35, 230, 255]))
    .save(root.join("media/cover.png"))
    .unwrap();
  fs::write(path, scene.to_string()).unwrap();
  let mut v = Viewer::launch_with(
    &root,
    &[
      "--project",
      "workspace/project.cutproj",
      "--mesh",
      "media/mesh.json",
      "--resume",
    ],
  );
  let state = |v: &Viewer| v.call(json!({"op":"mesh","action":"state"}))["data"].clone();
  let click = |v: &mut Viewer, button: &str| {
    v.change(json!({"op":"test_monitor","control":button}));
    state(v)
  };
  let pick = json!({"op":"mesh","action":"pick","point":[0.31,0.41]});
  let before = state(&v);
  assert_eq!(before["highlight_part"], false);
  assert!(before["part_highlight"].is_null());
  assert_eq!(before["order_changes"], json!([8, 18]));
  assert_eq!(before["draw_order"], json!(["paper", "cover"]));
  let inspected = click(&mut v, "mesh-top-part");
  assert_eq!(inspected["selected_part"]["id"], "cover");
  for key in ["hidden", "solo", "strengths"] {
    assert_eq!(inspected[key], before[key]);
  }
  assert_eq!(click(&mut v, "mesh-top-solo")["solo"], "cover");
  let restored = click(&mut v, "shift-mesh-top-eye");
  assert_eq!(restored["solo"], before["solo"]);
  assert_eq!(restored["hidden"], before["hidden"]);
  assert_eq!(restored["selected_part"]["id"], "cover");
  assert!(click(&mut v, "mesh-top-part")["selected_part"].is_null());
  v.change(pick.clone());
  assert_eq!(state(&v)["selected_part"]["id"], "cover");
  let lit = click(&mut v, "mesh-highlight-part");
  assert_eq!(lit["highlight_part"], true);
  assert_eq!(lit["part_highlight"]["layer_id"], "cover");
  assert_eq!(lit["part_highlight"]["overlap"], 0.0);
  v.change(json!({"op":"mesh","action":"follow_part","enabled":true}));
  let after = click(&mut v, "mesh-order");
  assert_eq!(after["frame"], 8);
  assert_eq!(after["selected_part"]["draw_rank"], 1);
  assert_eq!(after["selected_part"]["id"], "cover");
  assert_eq!(after["part_highlight"]["frame"], 8);
  assert!(after["part_highlight"]["overlap"].as_f64().unwrap() > 0.6);
  assert_eq!(after["selected_part"]["pose"]["z_index"], -1);
  assert_eq!(after["following_part"], true);
  assert_eq!(after["draw_order"], json!(["cover", "paper"]));
  assert_eq!(after["layers"][1]["id"], "cover");
  v.change(pick.clone());
  assert_eq!(state(&v)["selected_part"]["id"], "paper");
  assert_eq!(state(&v)["part_highlight"]["layer_id"], "paper");
  assert_eq!(state(&v)["part_highlight"]["overlap"], 0.0);
  let unlit = click(&mut v, "mesh-highlight-key");
  assert!(unlit["part_highlight"].is_null());
  assert_eq!(unlit["highlight_part"], false);
  assert_eq!(unlit["pick"]["layer_id"], "paper");
  assert_eq!(click(&mut v, "mesh-before-order-key")["frame"], 7);
  assert_eq!(click(&mut v, "mesh-order-key")["frame"], 8);
  assert_eq!(click(&mut v, "mesh-order-key")["frame"], 18);
  assert_eq!(click(&mut v, "mesh-order-key")["frame"], 8);
  v.change(json!({"op":"mesh","action":"close"}));
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let src = v.call(json!({"op":"scene","action":"pin","motion_id":"page"}));
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"art"},
    {"action":"insert","track":"art","placement":{
      "id":"leaf","start_ms":0,"end_ms":1000,"source":src["data"]["source"]}}
  ]}));
  let timeline = v.timeline();
  let head = v.state["edit"]["history"]["head"].clone();
  v.change(json!({"op":"seek","tape_ms":280}));
  v.change(json!({"op":"mesh","action":"inspect","placement_id":"leaf"}));
  v.change(json!({"op":"mesh","action":"order_change"}));
  // The 25 fps crossing begins at 320 ms. The first corresponding
  // frame on the 30 fps output grid is at 333 ms.
  assert_eq!(state(&v)["placement"]["frame_ms"], 333);
  v.change(json!({"op":"mesh","action":"order_change","previous":true}));
  assert_eq!(state(&v)["placement"]["frame_ms"], 300);
  assert_eq!(
    click(&mut v, "mesh-top-part")["placement"]["changed"],
    false
  );
  v.change(pick);
  assert_eq!(state(&v)["selected_part"]["id"], "cover");
  assert_eq!(state(&v)["highlight_part"], false);
  v.change(json!({"op":"mesh","action":"highlight_part","enabled":true}));
  assert!(state(&v)["part_highlight"]["area_px"].as_f64().unwrap() > 0.);
  assert_eq!(state(&v)["placement"]["changed"], false);
  v.change(json!({"op":"mesh","action":"close"}));
  for (time, blue) in [(300, true), (333, false), (733, true)] {
    let picture = scene::render(&mut v, &root, &format!("order-{time}.png"), time);
    let [red, _, b] = picture.get_pixel(98, 74).0;
    assert!(if blue {
      b > 180 && red < 60
    } else {
      red > 190 && b < 70
    });
  }
  assert_eq!(v.timeline(), timeline);
  assert_eq!(v.state["edit"]["history"]["head"], head);
}
