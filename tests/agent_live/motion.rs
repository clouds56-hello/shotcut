use super::*;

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
