use super::*;

#[test]
fn compare_a_held_instance_with_its_default_angle_and_return_to_the_cut() -> Result<()> {
  use review_core::Time;
  let (_tmp, project, app) = fixture("pose-travel", 1400, 860)?;
  let initial = app.ready()?;
  let t = Time::seconds;
  let size = json!({"width":640,"height":360});
  let span = json!({"start":t(0),"duration":t(3)});
  let result = app.send(json!({"op":"apply","token":initial["token"],"edits":[
    {"op":"create","id":"bar","name":"Bar","object":{"kind":"geometry","shape":"box"}},
    {"op":"create","id":"arm","name":"Arm","object":{
      "kind":"scene_3d","size":size,"duration":t(3),
      "layers":[{"id":"lever","source":"bar","span":span,
        "transform":{"width":460,"height":154,"depth":48},
        "material":{"unlit":true,"albedo":[0.84,0.41,0.14]}}],
      "rig":{"morphs":[{"id":"turn","name":"Angle","keys":[{"at":t(0),"value":0}],
        "control":{"min":-1,"max":1},"pose_targets":{"lever":{"yaw":90}}}]}}},
    {"op":"create","id":"machine","name":"Machine","object":{
      "kind":"scene_3d","size":size,"duration":t(3),"layers":[
        {"id":"wheel","source":"arm","transform":size,"span":span,"offset":t(1),
         "time_map":[{"at":t(0),"input":t(0)},{"at":t(3),"input":t(0)}]}]}},
    {"op":"set_layer_control","id":"machine","scene":"arm","layer":"wheel","control":"turn",
      "value":{"keys":[{"at":t(0),"value":0},{"at":t(1),"value":1}]}},
    {"op":"create","id":"take","name":"Take","object":{
      "kind":"shot","source":"machine","size":size,"duration":t(3)}},
    {"op":"create","id":"display","name":"Machine detail","object":{
      "kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},
      "shots":[{"id":"detail","shot":"take"}]}}
  ]}))?;
  app.wait(|v| v["token"] == result["token"])?;
  let saved = documents(&project)?;
  app.send(json!({"op":"select_sequence","id":"display"}))?;
  app.send(seek(0, 1))?;
  let face = app.capture("front")?;
  app.send(seek(1, 1))?;
  let side = app.capture("side")?;
  ensure!(monitor_distance(&face, &side) > 10.);
  let details =
    app.send(json!({"op":"layer_controls","id":"machine","layer":"wheel","at":t(1)}))?;
  let c = &details["instance"]["controls"][0];
  assert_eq!(c["pose_targets"]["lever"]["yaw"], 90.);
  assert_eq!(c["weight"], 1.);
  assert_eq!(c["authored"], 0.);
  let placed = app.click_control("portrait-wheel")?;
  assert_eq!(placed["source"], "arm");
  assert_eq!(placed["performance"]["link"]["layer"], "wheel");
  let posed = app.capture("placed")?;
  app.click_control("use-performance")?;
  let original = app.capture("shared")?;
  ensure!(monitor_distance(&posed, &original) > 10.);
  app.click_control("use-performance")?;
  ensure!(monitor_distance(&posed, &app.capture("placed-again")?) < 0.4);
  app.send(json!({"op":"source_back"}))?;
  let back = app.ready()?;
  assert_eq!(back["at"], json!(t(1)));
  assert_eq!(back["token"], result["token"]);
  ensure!(monitor_distance(&side, &app.capture("restored")?) < 0.4);
  assert_eq!(documents(&project)?, saved);
  app.quit()
}

#[test]
fn inspect_a_posed_model_and_relight_the_same_frame_without_editing_the_asset() -> Result<()> {
  use review_core::Time;
  let (_tmp, project, app) = fixture("bend", 1400, 860)?;
  let before = app.ready()?;
  let d = Time::seconds(3);
  let span = json!({"start":Time::ZERO,"duration":d});
  let size = json!({"width":640,"height":360});
  let curve = json!([{"at":Time::ZERO,"value":0},{"at":Time::seconds(1),"value":1},{"at":Time::seconds(2),"value":0}]);
  let added = app.send(json!({"op":"apply","token":before["token"],"edits":[
    {"op":"create","id":"sheet","name":"Folded sheet","object":{"kind":"geometry","shape":"indexed",
      "vertices":[{"position":[-0.5,-0.5,0]},{"position":[0.5,-0.5,0]},{"position":[0.5,0.5,0]},{"position":[-0.5,0.5,0]}],
      "triangles":[[0,1,2],[2,3,0]]}},
    {"op":"create","id":"set","name":"Set","object":{"kind":"scene_3d","duration":d,"size":size,
      "layers":[{"id":"card","source":"sheet","span":span,"transform":{"width":466,"height":240,"depth":180}}]}},
    {"op":"set_material","id":"set","layer":"card","material":{"albedo":[0.25,0.36,0.5],"specular":{"color":[1,0.75,0.5],"exponent":24}}},
    {"op":"set_lighting","id":"set","lighting":{"ambient":[0.5,0.5,0.5],"lights":[
      {"id":"flash","source":{"kind":"directional","toward":[0,0,1]},"color":[1,1,1],"intensity":{"keys":curve},"contribution":"specular"}]}},
    {"op":"set_rig","id":"set","rig":{"morphs":[
      {"id":"fold","control":{"min":-1,"max":1},"keys":curve,
      "vertex_targets":{"card":{"offsets":[[0,0,0],[-0.52,0.08,0.4],[0,0,0],[0,0,0]]}}}]}},
    {"op":"create","id":"shot","name":"Flash","object":{"kind":"shot","duration":d,"size":size,"source":"set"}},
    {"op":"create","id":"display","name":"Bend","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},
      "shots":[{"id":"opening","shot":"shot"}]}}
  ]}))?;
  app.wait(|v| v["token"] == added["token"])?;
  let saved = documents(&project)?;
  app.send(json!({"op":"select_sequence","id":"display"}))?;
  app.send(seek(0, 1))?;
  let flat = app.capture("flat")?;
  app.send(seek(1, 1))?;
  let folded = app.capture("folded")?;
  ensure!(monitor_distance(&flat, &folded) > 10.);
  app.send(json!({"op":"layer_details","scene":"set","layer":"card"}))?;
  app.capture("model")?;
  // An expanded material is taller than the available sidebar. Section
  // jumps leave it expanded and return to the same rendered frame.
  let top = app.click_inspector("jump-scene-layers-scene-lighting")?;
  let motion = app.click_control("jump-scene-lighting-scene-layers")?;
  assert_eq!(motion["expanded_layer"], json!(["set", "card"]));
  app.click_control("jump-scene-layers-scene-motion")?;
  let back = app.click_control("jump-scene-motion-scene-layers")?;
  assert_eq!(back["expanded_layer"], top["expanded_layer"]);
  assert_eq!(back["at"], top["at"]);
  assert_eq!(back["token"], added["token"]);
  let light = |enabled| {
    app.send(json!({"op":"preview_light","scene":"set","light":"flash","enabled":enabled}))
  };
  light(false)?;
  let unlit = app.capture("muted")?;
  ensure!(monitor_distance(&folded, &unlit) > 5.);
  ensure!(monitor_distance(&flat, &unlit) > 3.);
  light(true)?;
  app.send(seek(2, 1))?;
  ensure!(monitor_distance(&flat, &app.capture("after")?) < 0.5);
  app.send(seek(1, 1))?;
  ensure!(monitor_distance(&folded, &app.capture("again")?) < 0.5);
  assert_eq!(saved, documents(&project)?);
  let edit = app.send(json!({"op":"apply","token":added["token"],"edits":[
    {"op":"set_morph_strength","id":"set","morph":"fold","strength":0}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"] && v["ready"] == true)?;
  ensure!(monitor_distance(&folded, &app.capture("disabled")?) > 5.);
  let undo = app.send(json!({"op":"undo","token":edit["token"]}))?;
  app.wait(|v| v["token"] == undo["token"] && v["ready"] == true)?;
  ensure!(monitor_distance(&folded, &app.capture("restored")?) < 0.5);
  app.quit()
}

#[test]
fn inspect_the_set_then_relight_the_lift_while_crossing_a_cut() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_spatial(&project)?;
  let out = capture_directory("spatial")?;
  let files = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let before = files()?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let light = |enabled: bool| {
    app.send(json!({"op":"preview_light","scene":"station","light":"moon","enabled":enabled}))
  };
  let source = |id: &str| app.send(json!({"op":"select_source","id":id}));
  let details =
    |scene: &str, layer: &str| app.send(json!({"op":"layer_details","scene":scene,"layer":layer}));
  app.send(seek(4, 1))?;
  let old = app.ready()?;
  assert_eq!(old["placement"], "follow");
  let camera = app.capture("camera")?;
  light(false)?;
  let dim = app.capture("moon-off")?;
  ensure!(monitor_distance(&camera, &dim) > 3.);
  assert_eq!(app.view()?["disabled_lights"], json!([["station", "moon"]]));
  ensure!(
    app
      .send(json!({"op":"preview_light","scene":"station","light":"missing","enabled":false}))
      .is_err()
  );
  light(true)?;
  app.send(json!({"op":"preview_layer","owner":"station","layer":"lift","mode":"hidden"}))?;
  let empty = app.capture("hidden")?;
  ensure!(monitor_distance(&camera, &empty) > 6.);
  app.send(json!({"op":"reset_preview"}))?;
  ensure!(monitor_distance(&camera, &app.capture("recovered")?) < 0.5);
  let log = app.send(json!({"op":"history"}))?;
  app.send(json!({"op":"compare","revision":log["checkpoints"]["assembly"]}))?;
  assert_eq!(app.ready()?["sides"], 2);
  app.capture("compare")?;
  key("2")?;
  app.capture("canvas")?;
  key("3")?;
  app.capture("observers")?;
  key("b")?;
  app.send(json!({"op":"orbit","yaw":-46.,"pitch":21.,"zoom":1.15}))?;
  let room = app.capture("room")?;
  let orbit = app.ready()?["observer"].clone();
  key("g")?;
  ensure!(monitor_distance(&room, &app.capture("plain")?) > 0.4);
  key("g")?;
  details("station", "lift")?;
  let overview = app.capture("selection")?;
  let scale = |v: &Value| v["inspector_rows"]["links"]["pose-z-scale"].is_array();
  assert!(scale(&app.view()?), "a child scene needs a local Z scale");
  key("f")?;
  let close = app.capture("framed")?;
  ensure!(monitor_distance(&overview, &close) > 6.);
  key("f")?;
  let at = json!({"ticks":4,"scale":1});
  app.send(json!({"op":"inspect_input","id":"station","at":at}))?;
  assert_eq!(app.ready()?["observing"], true);
  app.capture("station")?;
  let room_view = app.view()?;
  let turning = app.send(json!({"op":"orbit","yaw":150.,"pitch":38.,"zoom":1.15}))?;
  assert_eq!(turning["ready"], false);
  assert_eq!(turning["shown_observer"], room_view["observer"]);
  assert_eq!(turning["monitor_size"], room_view["monitor_size"]);
  assert_eq!(app.ready()?["shown_observer"], turning["observer"]);
  let back = app.capture("back")?;
  ensure!(monitor_distance(&room, &back) > 10.);
  details("station", "sign")?;
  app.send(json!({"op":"inspect_input","id":"board","at":at}))?;
  details("board", "ink")?;
  let sign = app.capture("sign")?;
  let facing = app.ready()?;
  assert!(facing["inspector_rows"]["links"]["pose-z"].is_array());
  assert!(!scale(&facing), "a textured panel has no thickness");
  assert!(facing["observer"]["yaw"].as_f64().unwrap().abs() < 45.);
  let center=app.wait(|v|v["inspector_rows"]["links"]["instance-map"].is_array())?["inspector_rows"]["links"]["instance-map"].clone();
  app.send(json!({"op":"pointer_test","from":center}))?;
  assert_eq!(
    app.ready()?["source_path"],
    json!(["station", "board", "letters"])
  );
  app.capture("title")?;
  key("escape")?;
  let parent = app.ready()?;
  assert_eq!(parent["source"], "board");
  assert_eq!(parent["expanded_layer"], json!(["board", "ink"]));
  assert_eq!(parent["at"], at);
  ensure!(monitor_distance(&sign, &app.capture("sign-restored")?) < 0.5);
  app.send(json!({"op":"source_back"}))?;
  let root = app.ready()?;
  assert_eq!(root["source_path"], json!(["station"]));
  assert_eq!(root["observer"]["yaw"], 150.);
  assert_eq!(root["expanded_layer"], json!(["station", "sign"]));
  app.capture("station-restored")?;
  source("gable")?;
  let raw = app.capture("mesh")?;
  app.send(json!({"op":"orbit","yaw":-22.,"pitch":-16.,"zoom":1.4}))?;
  ensure!(monitor_distance(&raw, &app.capture("mesh-rotated")?) > 3.);
  key("escape")?;
  let returned = app.ready()?;
  assert_eq!(returned["source"], Value::Null);
  assert_eq!(returned["at"], old["at"]);
  assert_eq!(returned["observer"], orbit);
  assert_eq!(returned["expanded_layer"], json!(["station", "lift"]));
  assert_eq!(returned["token"], old["token"]);
  let query = "3d gable";
  let hits = app.send(json!({"op":"find_sources","query":query}))?;
  assert_eq!(hits["items"][0]["id"], "gable");
  assert_eq!(hits["items"][1]["matched"]["layer"], "gable");
  key("cmd-f")?;
  app.send(json!({"op":"text_test","text":query}))?;
  app.wait(|v| v["library_counts"]["assets"] == 1 && v["library_counts"]["scenes"] == 1)?;
  app.capture("geometry-results")?;
  let scenes = app.click_control("scope-scenes")?;
  assert_eq!(scenes["library_size"], 1);
  assert_eq!(scenes["library_first"], "house");
  app.click_control("source-row-house")?;
  let assembly = app.ready()?;
  assert_eq!(assembly["source"], "house");
  assert_eq!(assembly["expanded_layer"], json!(["house", "gable"]));
  assert_eq!(assembly["sequence_at"], old["at"]);
  assert!(
    scale(&app.capture_layout("geometry-in-set")?),
    "the model scale must remain readable"
  );
  key("escape")?;
  assert!(
    app
      .send(json!({"op":"select_source","id":"station","layer":"gable"}))
      .is_err()
  );
  assert_eq!(app.ready()?["source"], "house");
  source("gable")?;
  app.capture("uses")?;
  app.click_control("first-use")?;
  let visit = app.ready()?;
  assert_eq!(visit["source"], Value::Null);
  assert_eq!(visit["placement"], "wide");
  assert_eq!(visit["expanded_layer"], json!(["station", "lodge"]));
  app.capture("instance")?;
  ensure!(before == files()?);

  let mut lights = app.send(json!({"op":"object","id":"station"}))?["object"]["lighting"].clone();
  lights["lights"][2]["source"]["position"] = json!([-200., 5., 240.]);
  lights["lights"][0]["intensity"] = json!(0.1);
  let mut camera_edit =
    app.send(json!({"op":"object","id":"passing"}))?["object"]["camera"].clone();
  camera_edit["roll"] = json!(5.);
  key("1")?;
  app.send(seek(7, 4))?;
  app.send(json!({"op":"play"}))?;
  let clock = app.wait(|v| v["playing"] == true && v["audio_clock"] == true)?;
  let edit = app.send(json!({"op":"apply","token":old["token"],"edits":[
    {"op":"set_lighting","id":"station","lighting":lights},
    {"op":"set_camera","id":"passing","camera":camera_edit}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"] && v["playing"] == true)?;
  key("3")?;
  let changed = app.wait(|v| v["placement"] == "follow" && v["playing"] == true)?;
  assert_eq!(changed["mode"], "scene");
  assert_eq!(changed["clock_generation"], clock["clock_generation"]);
  app.send(json!({"op":"pause"}))?;
  app.send(seek(4, 1))?;
  key("1")?;
  let edited = app.capture("relit")?;
  ensure!(monitor_distance(&camera, &edited) > 6.);
  let undo = app.send(json!({"op":"undo","token":edit["token"]}))?;
  app.wait(|v| v["token"] == undo["token"])?;
  ensure!(monitor_distance(&camera, &app.capture("undo")?) < 0.5);
  let redo = app.send(json!({"op":"redo","token":undo["token"]}))?;
  app.wait(|v| v["token"] == redo["token"])?;
  ensure!(monitor_distance(&edited, &app.capture("redo")?) < 0.5);
  let saved=app.send(json!({"op":"publish","token":redo["token"],"branch":"main","message":"Turn the camera and move the light"}))?;
  app.wait(|v| v["token"] == saved["token"])?;
  app.quit()?;

  let small = Hidden::open(&dir, &project, 860, 580, &out)?;
  small.send(seek(4, 1))?;
  assert_eq!(small.ready()?["base"], saved["base"]);
  small.send(json!({"op":"mode","mode":"scene"}))?;
  small.capture("compact")?;
  small.send(json!({"op":"select_source","id":"car"}))?;
  small.capture("cabin")?;
  small.quit()
}

#[test]
fn inspect_crossing_glass_under_live_opacity_edits_and_camera_changes() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("glass")?;
  let app = Hidden::open(&dir, &project, 1400, 860, &out)?;
  let old = app.ready()?;
  let d = review_core::Time::seconds(4);
  let span = json!({"start":review_core::Time::ZERO,"duration":d});
  let size = json!({"width":640,"height":360});
  let layer = |name: &str, yaw: f64, rgb: [f32; 3]| {
    json!({
      "id":name,"source":"pane","span":span,"opacity":0.5,
      "material":{"unlit":true,"albedo":rgb},
      "transform":{"width":484,"height":236,"yaw":yaw}
    })
  };
  let added=app.send(json!({"op":"apply","token":old["token"],"edits":[
    {"op":"create","id":"pane","name":"Glass","object":{"kind":"geometry","shape":"panel"}},
    {"op":"create","id":"glass","name":"Red and blue","object":{"kind":"scene_3d","duration":d,"size":size,
      "layers":[layer("warm",42.,[1.,0.,0.]),layer("cool",-42.,[0.,0.,1.])]}},
    {"op":"create","id":"glow","name":"Through glass","object":{"kind":"shot","duration":d,"size":size,"source":"glass",
      "camera":{"projection":{"kind":"perspective","distance":800}}}},
    {"op":"create","id":"display","name":"Intersection","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},
      "shots":[{"id":"opening","shot":"glow"}]}}
  ]}))?;
  app.wait(|v| v["token"] == added["token"])?;
  app.send(json!({"op":"select_sequence","id":"display"}))?;
  app.send(seek(3, 2))?;
  let at = app.ready()?["at"].clone();
  let live = app.capture("both")?;
  let pixel = |image: &image::RgbImage, x| image.get_pixel(x, 321).0;
  let [red, _, behind] = pixel(&live, 595);
  let [far, _, blue] = pixel(&live, 785);
  assert!(
    red > behind + 20 && blue > far + 20 && far > 60 && behind > 60,
    "{red} {behind} {far} {blue}"
  );
  let invalid = |op: Value| app.send(json!({"op":"apply","token":added["token"],"edits":[op]}));
  assert!(invalid(json!({"op":"set_opacity","id":"glass","layer":"warm","opacity":-0.2})).is_err());
  assert!(invalid(json!({"op":"set_mesh","id":"glass","layer":"warm","mesh":{"columns":3,"rows":2,"offsets":[]}})).is_err());
  let changed = invalid(json!({"op":"set_opacity","id":"glass","layer":"warm","opacity":0.1}))?;
  app.wait(|v| v["token"] == changed["token"] && v["ready"] == true)?;
  let faded = app.capture("faded")?;
  assert!(pixel(&faded, 595)[0] + 40 < red);
  assert_eq!(app.ready()?["at"], at);
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let before = docs();
  app.send(json!({"op":"layer_details","scene":"glass","layer":"warm"}))?;
  app.send(json!({"op":"preview_layer","owner":"glass","layer":"cool","mode":"hidden"}))?;
  let solo = app.capture("warm")?;
  assert!(pixel(&solo, 595)[2] < 30);
  app.send(json!({"op":"reset_preview"}))?;
  assert!(monitor_distance(&faded, &app.capture("reset")?) < 0.6);
  app.send(json!({"op":"scene_lanes","scene":"glass"}))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"orbit","yaw":16.,"pitch":-10.,"zoom":1.2}))?;
  let settled = |v: &Value| {
    let t = &v["scene_lanes"]["thumbnails"];
    t["visible"] == 2 && t["ready"] == 2 && v["pending"] == 0
  };
  let view = app.wait(settled)?;
  let samples = view["scene_lanes"]["thumbnails"]["samples"]
    .as_array()
    .unwrap();
  for layer in ["warm", "cool"] {
    assert!(
      samples
        .iter()
        .any(|s| s["id"] == "glass" && s["layer"] == layer)
    );
  }
  let previous = app.capture("orbit")?;
  assert_eq!(docs(), before);
  let amended = app.send(json!({"op":"apply","token":changed["token"],"edits":[
    {"op":"set_opacity","id":"glass","layer":"warm","opacity":0.5},
    {"op":"set_mesh","id":"glass","layer":"warm","mesh":{"columns":3,"rows":2,"amount":1.,
      "offsets":[[0,0],[0.02,0.17],[0,0],[0,0],[-0.03,-0.08],[0,0]]}}
  ]}))?;
  let last = app.wait(|v| v["token"] == amended["token"] && v["ready"] == true)?;
  assert_eq!(last["expanded_layer"], json!(["glass", "warm"]));
  assert_eq!(last["mode"], "scene");
  assert_eq!(last["at"], at);
  let shown = app.wait(settled)?;
  let links = &shown["inspector_rows"]["links"];
  assert!(links["layer-surface"].is_array(), "{links}");
  let deformed = app.capture("mesh")?;
  let preview = |image: &image::RgbImage, key: &str| {
    let pos = &links[key];
    let x = if key == "selected-input" {
      pos[0].as_f64().unwrap() as u32
    } else {
      151
    };
    let y = pos[1].as_f64().unwrap() as u32;
    image.get_pixel(x, y).0
  };
  let blue = preview(&deformed, "lane-name-0");
  assert!(blue[2] > blue[0].saturating_add(70), "{blue:?}");
  assert_eq!(blue, preview(&previous, "lane-name-0"));
  for key in ["lane-name-1", "selected-input"] {
    let red = preview(&deformed, key);
    let faint = preview(&previous, key);
    assert!(
      red[0] > red[2].saturating_add(70) && red[0] > faint[0].saturating_add(32),
      "{key} {faint:?} -> {red:?}"
    );
  }
  let undo = app.send(json!({"op":"undo","token":amended["token"]}))?;
  app.wait(|v| v["token"] == undo["token"])?;
  app.send(json!({"op":"mode","mode":"camera"}))?;
  app.send(json!({"op":"scene_lanes","scene":null}))?;
  assert!(monitor_distance(&faded, &app.capture("undo")?) < 0.6);
  // Reuse the same typed edit to hold the movie texture while a
  // separately bound rotation keeps moving on the scene clock.
  let turning = app.send(json!({"op":"apply","token":undo["token"],"edits":[
    {"op":"set_material","id":"glass","layer":"warm","material":{"unlit":true,"texture":"summit"}},
    {"op":"set_opacity","id":"glass","layer":"warm","opacity":1.0},
    {"op":"set_time_map","id":"glass","layer":"warm","time_map":[
      {"at":review_core::Time::ZERO,"input":review_core::Time::ZERO},
      {"at":d,"input":review_core::Time::ZERO}
    ]},
    {"op":"set_rig","id":"glass","rig":{"bindings":[{"id":"turn","mode":"absolute","span":span,
      "targets":{"card":"warm"},"motion":{"kind":"inline","animation":{"duration":d,"channels":[
        {"target":"card","property":"yaw","keys":[{"at":review_core::Time::ZERO,"value":0},{"at":d,"value":85}]}
      ]}}
    }]}}
  ]}))?;
  app.wait(|v| v["token"] == turning["token"])?;
  app.send(json!({"op":"scene_lanes","scene":"glass"}))?;
  let moving = app.wait(|v| {
    let t = &v["scene_lanes"]["thumbnails"];
    t["visible"].as_u64() > Some(6) && t["ready"] == t["visible"] && v["pending"] == 0
  })?;
  let samples = moving["scene_lanes"]["thumbnails"]["samples"]
    .as_array()
    .unwrap();
  assert_eq!(samples.iter().filter(|s| s["layer"] == "cool").count(), 1);
  assert!(samples.iter().filter(|s| s["layer"] == "warm").count() >= 6);
  let strip = app.capture("turning")?;
  let y = moving["inspector_rows"]["links"]["lane-name-1"][1]
    .as_f64()
    .unwrap() as u32;
  let width = |xs: std::ops::Range<u32>| {
    xs.filter(|x| {
      let c = strip.get_pixel(*x, y).0;
      c[0].max(c[1]).max(c[2]) > 110
    })
    .count()
  };
  assert!(width(126..181) > width(1324..1379) + 12);
  let docs_before = docs();
  app.click_control("selected-input")?;
  assert_eq!(app.ready()?["source"], "pane");
  app.capture("neutral")?;
  app.send(json!({"op":"select_source","id":null}))?;
  assert_eq!(docs_before, docs());
  let restored = app.send(json!({"op":"undo","token":turning["token"]}))?;
  app.wait(|v| v["token"] == restored["token"] && settled(v))?;
  let restored_strip = app.capture("restored")?;
  assert_eq!(
    preview(&previous, "lane-name-1"),
    preview(&restored_strip, "lane-name-1")
  );
  app.quit()
}
