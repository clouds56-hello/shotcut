use super::*;

#[path = "motion/order.rs"]
mod order;
#[path = "motion/program.rs"]
mod program;
#[path = "motion/surface.rs"]
mod surface;

#[test]
#[ignore = "checks animation posters across edits and a second offscreen launch"]
fn motion_posters_survive_reopen_and_change_with_the_actual_rig() {
  use std::{collections::BTreeMap, os::unix::fs::MetadataExt};
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  documents::migrate(&root);
  write_motion_study(&root, "sample.mp4");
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
  let open = |v: &mut Viewer| {
    v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
    v.change(
      json!({"op":"view","timeline_thumbnails":"filmstrip","zoom":"fit","media_pool":false}),
    );
  };
  open(&mut v);
  let pin = v.call(json!({"op":"scene","action":"pin","motion_id":"page"}));
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"art"},
    {"action":"insert","track":"art","placement":{
      "id":"page","start_ms":600,"end_ms":640,"source":pin["data"]["source"]}}
  ]}));
  let posters = |v: &Viewer| {
    for _ in 0..12 {
      let paint = v.call(json!({"op":"window_frame"}));
      assert_eq!(paint["state"]["window_active"], false);
      assert_eq!(paint["state"]["window_visible"], false);
      if paint["data"]["previews_pending"] == false {
        return fs::read_dir(root.join("clips/.clip-review/cache/layer-posters"))
          .unwrap()
          .map(|entry| {
            let file = entry.unwrap();
            (
              file.file_name(),
              (
                file.metadata().unwrap().ino(),
                fs::read(file.path()).unwrap(),
              ),
            )
          })
          .collect::<BTreeMap<_, _>>();
      }
    }
    panic!("Posters did not settle");
  };
  let initial = posters(&v);
  assert_eq!(initial.len(), 1);
  let edit = v.timeline();
  let socket = v.socket.clone();
  drop(v);
  fs::remove_file(socket).unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  open(&mut v);
  assert_eq!(v.timeline(), edit);
  let reopened = posters(&v);
  assert!(
    reopened == initial,
    "A second launch rewrote a cached poster"
  );
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"patch","id":"page","patch":{"source":{"animation":{"strengths":{"curl":2.0}}}}}
  ]}));
  let changed = posters(&v);
  assert_eq!(changed.len(), 2);
  let mut pictures = changed.values().map(|(_, bytes)| bytes);
  assert!(
    pictures.next() != pictures.next(),
    "The rig change reused the original picture"
  );
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), edit);
  assert!(posters(&v) == changed);
}

#[test]
#[ignore = "uses a narrow offscreen window to inspect a rig with sixteen controls"]
fn mesh_review_links_parameter_curves_and_layers_without_changing_the_cut() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  narrow_session(&root);
  write_motion_study(&root, "sample.mp4");
  let media = root.join("media");
  let read =
    |name: &str| serde_json::from_slice::<Value>(&fs::read(media.join(name)).unwrap()).unwrap();
  let mut scene = read("scene.json");
  let mut book = read("mesh.json");
  let mut other = book["shots"][0].clone();
  let mut other_scene = scene.clone();
  other["id"] = json!("other");
  other["scene"] = json!("other.json");
  other_scene["id"] = json!("other");
  fs::write(media.join("other.json"), other_scene.to_string()).unwrap();
  book["shots"].as_array_mut().unwrap().push(other);
  let mut mark = scene["layers"][0].clone();
  mark["id"] = json!("stamp");
  mark["label"] = json!("Stamp");
  mark["keys"][37]["opacity"] = json!(0);
  scene["layers"].as_array_mut().unwrap().push(mark);
  let shot = &mut book["shots"][0];
  for i in 1..16 {
    let id = format!("bend-{i}");
    shot["parameters"].as_array_mut().unwrap().push(json!({
      "id":id, "label":format!("Bend {i}"), "samples":vec![0.25;75]
    }));
    shot["meshes"][0]["targets"]
      .as_array_mut()
      .unwrap()
      .push(json!({
        "parameter":id, "offsets":[[0,0],[0,0],[0,0],[1,0]]
      }));
  }
  fs::write(media.join("mesh.json"), book.to_string()).unwrap();
  fs::write(media.join("scene.json"), scene.to_string()).unwrap();
  let viewer = Viewer::launch_with(
    &root,
    &[
      "--project",
      "project.json",
      "--mesh",
      "media/mesh.json",
      "--resume",
    ],
  );
  let wait = || {
    let reply = viewer.call(json!({"op":"wait","rendered":true}));
    let state = &reply["state"];
    assert_eq!(state["window_visible"], false);
    assert_eq!(state["window_active"], false);
    assert!(state["mesh"]["error"].is_null());
    state["mesh"].clone()
  };
  let click = |control: &str| {
    viewer.call(json!({"op":"test_monitor","control":control}));
    wait()
  };
  viewer.call(json!({"op":"project","action":"focus"}));
  let before = viewer.call(json!({"op":"timeline"}))["data"].clone();
  let initial = wait();
  assert_eq!(initial["selected_parameter"], "curl");
  let state = viewer.call(json!({"op":"mesh","action":"state"}));
  let layers = &state["data"]["layers"];
  assert_eq!(layers[0]["parameter_ids"][15], "bend-15");
  assert_eq!(layers[1]["parameter_ids"], json!([]));
  let second = click("mesh-second-control");
  assert_eq!(second["selected_parameter"], "bend-1");
  assert_eq!(second["frame"], initial["frame"]);
  assert_eq!(click("mesh-key-down")["selected_parameter"], "bend-2");
  assert_eq!(click("mesh-second-curve")["frame"], 37);
  assert_eq!(wait()["selected_parameter"], "bend-1");
  viewer.call(json!({"op":"mesh","action":"parameter","id":"bend-15","strength":0.5}));
  let last = wait();
  assert_eq!(last["selected_parameter"], "bend-15");
  assert_eq!(last["strengths"]["bend-15"], 0.5);
  let filtered = click("mesh-linked");
  assert_eq!(filtered["linked_layers_only"], true);
  for field in ["hidden", "strengths", "solo", "frame", "artwork_bounds"] {
    assert_eq!(filtered[field], last[field]);
  }
  viewer.call(json!({"op":"mesh","action":"solo","id":"stamp"}));
  viewer.call(json!({"op":"mesh","action":"seek","frame":38}));
  assert!(wait()["artwork_bounds"].is_array());
  let empty = click("mesh-current-curve");
  assert_eq!(empty["frame"], 37);
  assert_eq!(empty["solo"], "stamp");
  assert!(empty["artwork_bounds"].is_null());
  assert_eq!(click("mesh-exit-solo"), filtered);
  let next = click("mesh-key-next");
  assert_eq!(next["selected_parameter"], "curl");
  assert_eq!(next["linked_layers_only"], false);
  assert_eq!(click("mesh-key-prev"), filtered);
  assert_eq!(click("reset-mesh-gain")["strengths"], initial["strengths"]);
  assert_eq!(click("mesh-key-up")["selected_parameter"], "bend-14");
  assert_eq!(click("mesh-escape")["open"], false);
  assert_eq!(viewer.call(json!({"op":"timeline"}))["data"], before);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "picks overlapping parts from the motion side without applying preview changes"]
fn motion_pick_uses_picture_coordinates_and_follows_the_part() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  narrow_session(&root);
  write_motion_study(&root, "sample.mp4");
  let file = root.join("media/scene.json");
  let mut scene: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
  for k in scene["layers"][0]["keys"].as_array_mut().unwrap() {
    k["x"] = json!(45);
    k["y"] = json!(25);
  }
  let mut cover = scene["layers"][0].clone();
  cover["id"] = json!("cover");
  cover["label"] = json!("Cover");
  cover["keys"][12]["opacity"] = json!(0);
  scene["layers"].as_array_mut().unwrap().push(cover);
  fs::write(&file, scene.to_string()).unwrap();
  let viewer = Viewer::launch_with(
    &root,
    &[
      "--project",
      "project.json",
      "--mesh",
      "media/mesh.json",
      "--resume",
    ],
  );
  let read = || {
    let result = viewer.call(json!({"op":"wait","rendered":true}));
    let state = &result["state"];
    assert_eq!(state["window_visible"], false);
    assert_eq!(state["window_active"], false);
    assert!(state["mesh"]["error"].is_null());
    if state["mesh"]["open"] == true {
      assert_eq!(state["mesh"]["pending"], false);
    }
    state["mesh"].clone()
  };
  let change = |q: Value| {
    viewer.call(q);
    read()
  };
  let click = |control: &str| change(json!({"op":"test_monitor","control":control}));
  let timeline = viewer.call(json!({"op":"timeline"}))["data"].clone();
  let initial = change(json!({"op":"mesh","action":"mode","mode":"rigid"}));
  assert_eq!(click("option-reference-picture"), initial);
  let cover = click("option-primary-picture");
  assert_eq!(cover["selected_part"]["id"], "cover");
  assert_eq!(cover["selected_part"]["parameter_ids"], json!([]));
  assert_eq!(cover["pick"]["count"], 2);
  assert_eq!(cover["pick"]["rank"], 1);
  assert_eq!(cover["pick"]["alpha"], 255);
  let picked = click("mesh-pick-next");
  assert_eq!(picked["pick"]["layer_id"], "paper");
  assert_eq!(picked["selected_part"]["parameter_ids"], json!(["curl"]));
  let all = viewer.call(json!({"op":"mesh","action":"state"}));
  assert_eq!(all["data"]["pick"]["hits"][0]["layer_id"], "cover");
  assert_eq!(click("mesh-escape"), initial);
  let active = click("mesh-pick");
  assert_eq!(active["picking"], true);
  assert_eq!(click("mesh-margin"), active);
  assert_eq!(click("reference-picture"), active);
  let hit = click("primary-picture");
  assert_eq!(hit["pick"]["layer_id"], "cover");
  let next = change(json!({"op":"mesh","action":"seek","frame":12}));
  assert!(next["pick"].is_null());
  assert_eq!(next["selected_part"]["pose"]["opacity"], 0.0);
  let hit = click("primary-picture");
  assert_eq!(hit["pick"]["layer_id"], "paper");
  assert_eq!(hit["pick"]["count"], 1);
  for key in ["solo", "hidden", "strengths", "wire", "backdrop"] {
    assert_eq!(hit[key], initial[key]);
  }
  let empty = change(json!({"op":"mesh","action":"pick","point":[0.05,0.05]}));
  assert_eq!(empty["pick"]["count"], 0);
  assert!(empty["selected_part"].is_null());
  let reject = |command: Value| {
    let prior = viewer.call(json!({"op":"mesh","action":"state"}))["state"].clone();
    let reply = Viewer::request(&viewer.socket, &command);
    assert_eq!(reply["ok"], false);
    for field in ["edit", "mesh", "revision"] {
      assert_eq!(reply["state"][field], prior[field]);
    }
  };
  reject(json!({"op":"mesh","action":"pick","point":[1.01,0]}));
  let focus = change(json!({"op":"mesh","action":"select_part","id":"paper"}));
  assert!(focus["pick"].is_null());
  assert_eq!(focus["selected_part"]["pose"]["size"], json!([72, 50]));
  reject(json!({"op":"mesh","action":"select_part","id":"missing"}));
  let zoom = change(json!({"op":"mesh","action":"frame_artwork"}));
  assert!(zoom["zoom"].as_f64().unwrap() > 1.);
  assert_eq!(click("reference-picture"), zoom);
  // Frame artwork can still leave a horizontal margin in the stacked
  // comparison. Zoom past it before dragging horizontally.
  let magnified = click("pinch-primary-picture");
  assert!(magnified["zoom"].as_f64().unwrap() > zoom["zoom"].as_f64().unwrap());
  let centered = click("primary-picture");
  assert_eq!(centered["pick"]["layer_id"], "paper");
  let shifted = change(json!({"op":"test_monitor","control":"primary-picture","drag_px":13}));
  assert_eq!(shifted["pick"], centered["pick"]);
  assert_ne!(shifted["center"], centered["center"]);
  let after_pan = click("primary-picture");
  assert_eq!(after_pan["pick"]["layer_id"], "paper");
  assert_ne!(after_pan["pick"]["point"], centered["pick"]["point"]);
  let hidden = change(json!({"op":"mesh","action":"layer","id":"paper","visible":false}));
  assert!(hidden["pick"].is_null());
  assert_eq!(click("primary-picture")["pick"]["count"], 0);
  let solo = change(json!({"op":"mesh","action":"solo","id":"paper"}));
  assert_eq!(solo["solo"], "paper");
  assert_eq!(click("primary-picture")["pick"]["layer_id"], "paper");
  viewer.call(json!({"op":"mesh","action":"play"}));
  let stopped = change(json!({"op":"mesh","action":"pick","point":[0.5,0.5]}));
  assert_eq!(stopped["playing"], false);
  assert_eq!(stopped["frame"], stopped["pick"]["frame"]);
  assert_eq!(stopped["pick"]["layer_id"], "paper");
  assert_eq!(click("mesh-escape")["open"], true);
  assert_eq!(click("mesh-escape")["open"], false);
  assert_eq!(viewer.call(json!({"op":"timeline"}))["data"], timeline);
}

#[test]
#[ignore = "maps filtered curves to their original parameters and cues rigid poses without editing"]
fn motion_curves_stay_on_the_chosen_part() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  narrow_session(&root);
  write_motion_study(&root, "sample.mp4");
  let media = root.join("media");
  let read =
    |name: &str| serde_json::from_slice::<Value>(&fs::read(media.join(name)).unwrap()).unwrap();
  let mut scene = read("scene.json");
  let mut book = read("mesh.json");
  for id in ["moving", "fixed", "other"] {
    let mut layer = scene["layers"][0].clone();
    layer["id"] = json!(id);
    if id == "moving" {
      for (i, key) in layer["keys"].as_array_mut().unwrap().iter_mut().enumerate() {
        key["x"] = json!(i);
        key["y"] = json!(12. + i as f64 / 4.);
        key["degrees"] = json!(i as f64 / 2.);
        key["opacity"] = json!(if i == 12 { 0 } else { 1 });
      }
    }
    scene["layers"].as_array_mut().unwrap().push(layer);
  }
  let shot = &mut book["shots"][0];
  for id in ["other", "fold"] {
    shot["parameters"]
      .as_array_mut()
      .unwrap()
      .push(json!({"id":id,"label":id,"samples":vec![0.25;75]}));
  }
  let mut other = shot["meshes"][0].clone();
  other["layer"] = json!("other");
  other["targets"][0]["parameter"] = json!("other");
  shot["meshes"].as_array_mut().unwrap().push(other);
  shot["meshes"][0]["targets"]
    .as_array_mut()
    .unwrap()
    .push(json!({
      "parameter":"fold","offsets":[[0,0],[0,0],[0,0],[2,1]]
    }));
  fs::write(media.join("scene.json"), scene.to_string()).unwrap();
  fs::write(media.join("mesh.json"), book.to_string()).unwrap();
  let v = Viewer::launch_with(
    &root,
    &[
      "--project",
      "project.json",
      "--mesh",
      "media/mesh.json",
      "--resume",
    ],
  );
  let change = |cmd: Value| {
    v.call(cmd);
    let r = v.call(json!({"op":"wait","rendered":true}));
    assert_eq!(r["state"]["window_active"], false);
    assert_eq!(r["state"]["window_visible"], false);
    assert!(r["state"]["mesh"]["error"].is_null());
    r["state"]["mesh"].clone()
  };
  let select = |id: &str| change(json!({"op":"mesh","action":"select_part","id":id}));
  let click = |control: &str| change(json!({"op":"test_monitor","control":control}));
  change(json!({"op":"project","action":"focus"}));
  let before = v.call(json!({"op":"timeline"}))["data"].clone();
  let start = select("paper");
  assert_eq!(
    start["selected_part"]["parameter_ids"],
    json!(["curl", "fold"])
  );
  assert_eq!(click("mesh-key-down")["selected_parameter"], "fold");
  assert_eq!(click("mesh-key-down")["selected_part"]["id"], "paper");
  assert_eq!(click("mesh-current-curve")["frame"], 37);
  assert_eq!(click("mesh-key-up")["selected_parameter"], "curl");
  assert_eq!(click("mesh-key-up")["selected_part"]["id"], "paper");
  change(json!({"op":"mesh","action":"seek","frame":50}));
  let moving = select("moving");
  assert_eq!(
    moving["pose_curves"],
    json!([
      {"axis":"x","min":0.0,"max":74.0},
      {"axis":"y","min":12.0,"max":30.5},
      {"axis":"rotation","min":0.0,"max":37.0},
      {"axis":"opacity","min":0.0,"max":1.0}
    ])
  );
  assert!(moving["selected_parameter"].is_null());
  assert_eq!(click("mesh-key-down"), moving);
  let cued = click("mesh-pose-curve-0");
  assert_eq!(cued["frame"], 37);
  assert_eq!(cued["selected_part"]["id"], "moving");
  assert_eq!(
    cued["selected_part"]["pose"]["position"],
    json!([37.0, 21.25])
  );
  assert_eq!(cued["strengths"], start["strengths"]);
  let still = select("fixed");
  assert_eq!(still["pose_curves"], json!([]));
  assert_eq!(click("mesh-key-up"), still);
  assert_eq!(click("mesh-escape")["selected_parameter"], "curl");
  assert_eq!(click("mesh-second-curve")["selected_parameter"], "other");
  assert_eq!(v.call(json!({"op":"timeline"}))["data"], before);
}

#[test]
#[ignore = "checks light and focus from rigid motion curves through a pinned edit"]
fn light_and_focus_continue_to_work_without_a_deformation_grid() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  documents::migrate(&root);
  write_motion_study(&root, "sample.mp4");
  let media = root.join("media");
  let read =
    |name: &str| serde_json::from_slice::<Value>(&fs::read(media.join(name)).unwrap()).unwrap();
  let mut book = read("mesh.json");
  let mut scene = read("scene.json");
  scene["schema_version"] = json!(2);
  scene["focus"] = json!({"parameter":"rack","sigma":4});
  scene["layers"][0]["lighting"] = json!([{"parameter":"lamp","rgb":[-0.5,0,0.25]}]);
  scene["layers"][0]["keys"][37]["x"] = json!(35);
  book["shots"][0]["meshes"] = json!([]);
  book["shots"][0]["parameters"] = json!([
    {"id":"lamp","label":"Paper light","samples":vec![1;75]},
    {"id":"rack","label":"Focus","samples":vec![0.5;75]}
  ]);
  fs::write(media.join("mesh.json"), book.to_string()).unwrap();
  fs::write(media.join("scene.json"), scene.to_string()).unwrap();
  let v = Viewer::launch_with(
    &root,
    &[
      "--project",
      "workspace/project.cutproj",
      "--mesh",
      "media/mesh.json",
    ],
  );
  let show = |command: Value| {
    v.call(command);
    let r = v.call(json!({"op":"wait","rendered":true}));
    assert_eq!(r["state"]["window_active"], false);
    assert_eq!(r["state"]["window_visible"], false);
    assert!(r["state"]["mesh"]["error"].is_null());
    r["state"]["mesh"].clone()
  };
  let select = json!({"op":"mesh","action":"select_part","id":"paper"});
  let paper = show(select.clone());
  assert_eq!(paper["focus_sigma"], 2.);
  assert_eq!(paper["focus_parameter"], "rack");
  assert_eq!(
    paper["selected_part"]["parameter_ids"],
    json!(["lamp", "rack"])
  );
  assert_eq!(paper["selected_part"]["rgb_gain"], json!([0.5, 1., 1.25]));
  assert_eq!(paper["pose_curves"][0]["axis"], "x");
  let cue = show(json!({"op":"test_monitor","control":"mesh-pose-curve-0"}));
  assert_eq!(cue["frame"], 37);
  assert_eq!(cue["selected_parameter"], "lamp");
  let rack = show(json!({"op":"test_monitor","control":"mesh-key-down"}));
  assert_eq!(rack["selected_parameter"], "rack");
  show(json!({"op":"mesh","action":"close"}));
  show(json!({"op":"project","action":"open","sequence_id":"first"}));
  let pin = v.call(json!({"op":"scene","action":"pin","motion_id":"page"}));
  show(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"art"},
    {"action":"insert","track":"art","placement":{
      "id":"leaf","start_ms":0,"end_ms":600,"source":pin["data"]["source"]}}
  ]}));
  let inspect = json!({"op":"mesh","action":"inspect","placement_id":"leaf"});
  show(inspect.clone());
  show(json!({"op":"mesh","action":"parameter","id":"rack","strength":1.5}));
  show(json!({"op":"mesh","action":"parameter","id":"lamp","strength":0.5}));
  let before = show(select.clone());
  assert_eq!(before["focus_sigma"], 3.);
  assert_eq!(
    before["selected_part"]["rgb_gain"],
    json!([0.75, 1., 1.125])
  );
  assert_eq!(before["placement"]["changed"], true);
  show(json!({"op":"mesh","action":"apply","placement_id":"leaf"}));
  show(inspect);
  let after = show(select);
  assert_eq!(after["placement"]["changed"], false);
  assert_eq!(after["selected_part"], before["selected_part"]);
  assert_eq!(after["focus_sigma"], before["focus_sigma"]);
}
