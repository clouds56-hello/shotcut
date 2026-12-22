use super::*;

#[test]
fn select_the_visible_layer_and_keep_orbit_gestures_separate() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("scene-selection")?;
  let app = Hidden::open(&dir, &project, 1400, 850, &out)?;
  let old = app.ready()?;
  let size = json!({"width":640,"height":360});
  let duration = review_core::Time::seconds(5);
  let span = json!({"start":review_core::Time::ZERO,"duration":duration});
  let edit=app.send(json!({"op":"apply","token":old["token"],"edits":[
    {"op":"create","id":"stack","name":"Overlapping cards","object":{"kind":"scene_2d","size":size,"duration":duration,
      "layers":[
        {"id":"far","source":"sky","span":span,"transform":size},
        {"id":"near","source":"sky","span":span,"transform":size}
      ]}}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  app.send(json!({"op":"select_source","id":"stack"}))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"orbit","yaw":0.,"pitch":0.,"zoom":1.}))?;
  let start = app.ready()?;
  let files =
    || ["first-light.review", "take.changes"].map(|file| fs::read(project.join(file)).unwrap());
  let before = files();
  let pointer =
    |phase: &str, x: f64, y: f64| app.send(json!({"op":"pointer_test","phase":phase,"from":[x,y]}));
  let wait = |part: &str| {
    app.wait(|v| v["layer_pick_pending"] == false && v["expanded_layer"] == json!(["stack", part]))
  };
  app.send(json!({"op":"pointer_test","from":[680,244],"to":[681,245]}))?;
  let first = wait("near")?;
  assert_eq!(first["observer"], start["observer"]);
  assert_eq!(first["at"], start["at"]);
  app.capture("selected")?;
  app.send(json!({"op":"preview_layer","owner":"stack","layer":"near","mode":"hidden"}))?;
  app.send(json!({"op":"guides","visible":false}))?;
  app.ready()?;
  app.send(json!({"op":"pointer_test","from":[680,244]}))?;
  let second = wait("far")?;
  assert_eq!(second["hidden"], json!([["stack", "near"]]));
  app.send(json!({"op":"preview_layer","owner":"stack","layer":"near","mode":"shown"}))?;
  app.ready()?;
  pointer("down", 680., 244.)?;
  pointer("move", 740., 261.)?;
  let moving = app.view()?;
  assert_ne!(moving["observer"], second["observer"]);
  pointer("up", 680., 244.)?;
  let returned = app.ready()?;
  assert_eq!(returned["observer"], second["observer"]);
  assert_eq!(returned["layer_pick_pending"], false);
  assert_eq!(returned["expanded_layer"], second["expanded_layer"]);
  app.send(json!({"op":"play"}))?;
  let run = app.wait(|v| v["playing"] == true)?;
  app.send(json!({"op":"pointer_test","from":[680,244]}))?;
  let live = wait("near")?;
  assert_eq!(live["playing"], true);
  assert_eq!(live["clock_generation"], run["clock_generation"]);
  app.send(json!({"op":"pause"}))?;
  let last = app.ready()?;
  assert_eq!(last["token"], start["token"]);
  assert_eq!(last["dirty"], start["dirty"]);
  assert!(files() == before);
  Ok(())
}
