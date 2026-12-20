use super::*;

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
  key("f")?;
  let close = app.capture("framed")?;
  ensure!(monitor_distance(&overview, &close) > 6.);
  key("f")?;
  let at = json!({"ticks":4,"scale":1});
  app.send(json!({"op":"inspect_input","id":"station","at":at}))?;
  assert_eq!(app.ready()?["observing"], true);
  app.capture("station")?;
  app.send(json!({"op":"orbit","yaw":150.,"pitch":38.,"zoom":1.15}))?;
  let back = app.capture("back")?;
  ensure!(monitor_distance(&room, &back) > 10.);
  details("station", "sign")?;
  app.send(json!({"op":"inspect_input","id":"board","at":at}))?;
  details("board", "ink")?;
  let sign = app.capture("sign")?;
  let facing = app.ready()?;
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
  app.wait(|v| v["library_size"] == 2)?;
  app.capture("geometry-results")?;
  app.send(json!({"op":"pointer_test","from":[97,217]}))?;
  let assembly = app.ready()?;
  assert_eq!(assembly["source"], "house");
  assert_eq!(assembly["expanded_layer"], json!(["house", "gable"]));
  assert_eq!(assembly["sequence_at"], old["at"]);
  app.capture("geometry-in-set")?;
  key("escape")?;
  assert!(
    app
      .send(json!({"op":"select_source","id":"station","layer":"gable"}))
      .is_err()
  );
  assert_eq!(app.ready()?["source"], "house");
  source("gable")?;
  app.capture("uses")?;
  app.send(json!({"op":"pointer_test","from":[1287,366]}))?;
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
