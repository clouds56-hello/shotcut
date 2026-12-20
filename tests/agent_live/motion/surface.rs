use super::*;

#[test]
#[ignore = "checks linked artwork and a frozen edit in two narrow offscreen sessions"]
fn follow_paint_to_its_support_without_changing_the_pinned_edit() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  documents::migrate(&root);
  narrow_session(&root);
  write_motion_study(&root, "sample.mp4");
  let media = root.join("media");
  let path = media.join("scene.json");
  let mut scene: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
  scene["schema_version"] = json!(4);
  let mark = |id: &str, label: &str, opacity: Value| {
    json!({
      "id":id,"label":label,"bounds":{"width":30,"height":20},
      "file":format!("{id}.png"),"surface":{"layer":"paper","opacity":opacity}
    })
  };
  let layers = scene["layers"].as_array_mut().unwrap();
  layers.insert(0, mark("ink", "Ink", json!(1.0)));
  let fade = (0..75)
    .map(|f| if (4..9).contains(&f) { 0.5 } else { 0. })
    .collect::<Vec<_>>();
  layers.push(mark(
    "glint",
    "Highlight on the edge of the paper",
    json!(fade),
  ));
  for (id, color) in [
    ("ink", [22u8, 35, 238, 255]),
    ("glint", [252, 239, 58, 255]),
  ] {
    image::RgbaImage::from_pixel(30, 20, image::Rgba(color))
      .save(media.join(format!("{id}.png")))
      .unwrap();
  }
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
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
    state(v)
  };
  let before = state(&v);
  assert_eq!(before["layers"][0]["id"], "ink");
  assert_eq!(before["layers"][1]["attachments"], json!(["ink", "glint"]));
  assert_eq!(before["draw_order"], json!(["paper", "ink", "glint"]));
  let mark = click(&mut v, "mesh-top-part");
  assert_eq!(mark["selected_part"]["id"], "glint");
  assert_eq!(
    mark["selected_part"]["surface"],
    json!({"layer":"paper","label":"Sheet","cells":[0,0,1,1],"grid":[1,1]})
  );
  assert_eq!(mark["selected_part"]["pose"]["opacity"], 0.);
  v.change(json!({"op":"mesh","action":"seek","frame":0}));
  let peak = click(&mut v, "mesh-find-part");
  assert_eq!(peak["frame"], 4);
  assert_eq!(peak["part_exposure"]["status"], "visible");
  assert_eq!(peak["part_exposure"]["best_frame"], 4);
  assert_eq!(peak["part_exposure"]["samples"][3]["area_px"], 0.);
  assert!(
    peak["part_exposure"]["samples"][4]["exposed_px"]
      .as_f64()
      .unwrap()
      > 100.
  );
  assert!(peak["part_exposure"]["samples"][4]["in_edit"].is_null());
  assert_eq!(peak["highlight_part"], false);
  assert_eq!(click(&mut v, "mesh-exposure-graph")["frame"], 37);
  assert_eq!(click(&mut v, "mesh-exposure-peak")["frame"], 8);
  v.change(json!({"op":"mesh","action":"seek","frame":5}));
  assert_eq!(
    click(&mut v, "mesh-highlight-part")["part_highlight"]["layer_id"],
    "glint"
  );
  let paper = click(&mut v, "mesh-surface");
  assert_eq!(paper["selected_part"]["id"], "paper");
  assert!(paper["part_exposure"].is_null());
  assert_eq!(paper["part_highlight"]["layer_id"], "paper");
  assert_eq!(
    paper["selected_part"]["attachments"],
    json!(["ink", "glint"])
  );
  let covered = click(&mut v, "mesh-find-part-key");
  assert_eq!(covered["part_exposure"]["status"], "covered");
  assert!(covered["part_exposure"]["best_frame"].is_null());
  assert_eq!(covered["frame"], 5);
  assert!(click(&mut v, "mesh-clear-exposure")["part_exposure"].is_null());
  let ink = click(&mut v, "mesh-surface");
  assert_eq!(ink["selected_part"]["id"], "ink");
  assert_eq!(ink["part_highlight"]["layer_id"], "ink");
  assert_eq!(ink["selected_part"]["parameter_ids"], json!(["curl"]));
  let glint = click(&mut v, "mesh-surface-next");
  assert_eq!(glint["selected_part"]["id"], "glint");
  assert_eq!(glint["selected_part"]["pose"]["opacity"], 0.5);
  for key in ["solo", "hidden", "strengths"] {
    assert_eq!(glint[key], before[key]);
  }
  assert_eq!(click(&mut v, "mesh-top-solo")["solo"], "glint");
  let other = click(&mut v, "mesh-surface-next");
  assert_eq!(other["selected_part"]["id"], "ink");
  assert_eq!(other["solo"], "glint");
  assert_eq!(click(&mut v, "mesh-exit-solo")["solo"], before["solo"]);
  v.change(json!({"op":"mesh","action":"close"}));
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let source =
    v.call(json!({"op":"scene","action":"pin","motion_id":"page"}))["data"]["source"].clone();
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"art"},
    {"action":"insert","track":"art","placement":{
      "id":"leaf","start_ms":0,"end_ms":1000,"source":source}}
  ]}));
  let edit = v.timeline();
  v.change(json!({"op":"undo"}));
  v.change(json!({"op":"redo"}));
  assert_eq!(v.timeline(), edit);
  let socket = v.socket.clone();
  drop(v);
  fs::remove_file(socket).unwrap();
  for f in [
    "ink.png",
    "glint.png",
    "paper.png",
    "scene.json",
    "mesh.json",
  ] {
    fs::remove_file(media.join(f)).unwrap();
  }
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(v.timeline(), edit);
  let head = v.state["edit"]["history"]["head"].clone();
  v.change(json!({"op":"seek","tape_ms":200}));
  v.change(json!({"op":"mesh","action":"inspect","placement_id":"leaf"}));
  v.change(json!({"op":"mesh","action":"select_part","id":"ink"}));
  v.change(json!({"op":"mesh","action":"seek","frame":61}));
  v.change(json!({"op":"mesh","action":"find_part"}));
  let peak = state(&v);
  assert_eq!(peak["frame"], 24);
  assert_eq!(peak["part_exposure"]["samples"][24]["in_edit"], true);
  assert_eq!(peak["part_exposure"]["samples"][25]["in_edit"], false);
  assert_eq!(peak["placement"]["changed"], false);
  let selected = click(&mut v, "mesh-surface");
  assert_eq!(selected["selected_part"]["id"], "paper");
  assert_eq!(selected["placement"]["changed"], false);
  v.change(json!({"op":"mesh","action":"close"}));
  for (t, mixed) in [(0, false), (200, true), (400, false)] {
    let picture = scene::render(&mut v, &root, &format!("mark-{t}.png"), t);
    let [r, _, b] = picture.get_pixel(98, 74).0;
    assert!(
      if mixed {
        r > 95 && b < 190
      } else {
        r < 56 && b > 185
      },
      "{t} {r} {b}"
    );
  }
  assert_eq!(v.state["edit"]["history"]["head"], head);
  assert_eq!(v.timeline(), edit);
}
