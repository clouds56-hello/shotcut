use super::*;

#[test]
fn inspect_a_solved_pose_and_retarget_a_playing_camera_without_touching_the_other_view()
-> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_motion(&project)?;
  let out = capture_directory("rig")?;
  let files = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let before = files()?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let scroll = |delta: f32| app.send(json!({"op":"scroll_test","at":[1295,618],"delta":delta}));
  let details =
    |layer: &str| app.send(json!({"op":"layer_details","scene":"downhill","layer":layer}));
  app.send(seek(7, 1))?;
  let old = app.ready()?;
  let main = app.capture("camera")?;
  let at = json!({"ticks":9,"scale":2});
  let click = |x: i32, y: i32| app.send(json!({"op":"pointer_test","from":[x,y]}));
  click(1375, 527)?;
  let curve = app.ready()?;
  assert_eq!(curve["source"], "carve");
  assert_eq!(curve["at"], at);
  key("escape")?;
  let returned = app.ready()?;
  assert_eq!(returned["at"], old["at"]);
  let pose = app.send(json!({"op":"pose","scene":"downhill","at":at}))?;
  let layer = |p: &Value, name: &str| {
    p["layers"]
      .as_array()
      .unwrap()
      .iter()
      .find(|l| l["layer"] == name)
      .unwrap()
      .clone()
  };
  let coat = layer(&pose, "lead-coat");
  assert_ne!(coat["animated"], coat["authored"]);
  assert_ne!(coat["animated"], coat["world"]);
  assert_eq!(coat["cues"][0]["at"], at);
  assert_eq!(
    layer(&pose, "echo-coat")["cues"][0]["at"],
    json!({"ticks":101,"scale":20})
  );
  let preview = |mode: &str| {
    app.send(json!({"op":"preview_layer","owner":"downhill","layer":"lead-skis","mode":mode}))
  };
  preview("hidden")?;
  let hidden = app.capture("hidden")?;
  let difference = monitor_distance(&main, &hidden);
  ensure!(
    difference > 0.25 && difference < 5.,
    "the children moved with visibility {difference:.2}"
  );
  assert_eq!(
    app.send(json!({"op":"pose","scene":"downhill","at":at}))?,
    pose
  );
  preview("shown")?;
  key("2")?;
  let gate = app.capture("canvas")?;
  key("g")?;
  assert_eq!(app.ready()?["guides"], false);
  let plain = app.capture("plain")?;
  ensure!(monitor_distance(&gate, &plain) > 8.);
  key("g")?;
  key("3")?;
  app.send(json!({"op":"orbit","yaw":22.,"pitch":11.,"zoom":1.2}))?;
  let orbit = app.capture("scene")?;
  app.send(json!({"op":"guides","visible":false}))?;
  ensure!(monitor_distance(&orbit, &app.capture("artwork")?) > 0.8);
  app.send(json!({"op":"reset_preview"}))?;
  assert_eq!(app.view()?["guides"], true);
  details("lead-glove")?;
  let full = app.capture("pose")?;
  key("f")?;
  assert_eq!(app.ready()?["frame_layer"], true);
  let inset = app.capture("glove-focus")?;
  ensure!(monitor_distance(&full, &inset) > 8.);
  click(1322, 610)?;
  let related = app.ready()?;
  assert_eq!(related["expanded_layer"], json!(["downhill", "lead-skis"]));
  app.capture("skis")?;
  details("lead-arm")?;
  app.capture("arm")?;
  key("f")?;
  assert_eq!(app.ready()?["frame_layer"], false);
  details("lead-glove")?;
  ensure!(monitor_distance(&full, &app.capture("after-focus")?) < 0.4);
  scroll(2600.)?;
  app.send(json!({"op":"inspect_input","id":"carve","at":at}))?;
  assert_eq!(app.ready()?["occurrences"], 4);
  app.capture("curves")?;
  let assembly = app.send(json!({"op":"history"}))?["checkpoints"]["assembly"].clone();
  app.send(json!({"op":"compare","revision":assembly}))?;
  let plot = app.ready()?;
  assert_eq!(plot["sides"], 2);
  app.capture("curves-ab")?;
  app.send(
    json!({"op":"visit","sequence":"film","placement":"pursuit","at":{"ticks":7,"scale":1}}),
  )?;
  key("1")?;
  app.capture("camera-ab")?;
  key("b")?;
  app.send(seek(6, 1))?;
  app.capture("join")?;
  app.send(json!({"op":"inspect_transition","placement":"valley"}))?;
  key("2")?;
  app.capture("join-outgoing")?;
  let unchanged = app.ready()?;
  assert_eq!(unchanged["transition"]["inspecting"], "valley");
  assert_eq!(unchanged["token"], old["token"]);
  ensure!(before == files()?);
  app.send(seek(4, 1))?;
  app.send(json!({"op":"play"}))?;
  let started = app.wait(|v| v["playing"] == true && v["audio_clock"] == true)?;
  let mut movement = app.send(json!({"op":"object","id":"carve"}))?["object"].clone();
  movement["channels"].as_array_mut().unwrap().reverse();
  movement["channels"][4]["keys"][5]["value"] = json!(1.);
  let edited=app.send(json!({"op":"apply","token":old["token"],"edits":[
    {"op":"replace","id":"carve","object":movement},
    {"op":"set_tracking","id":"detail","tracking":{"target":{"layer":"lead-coat"},"screen":[0.58,0.41]}}
  ]}))?;
  let changed = app.wait(|v| v["token"] == edited["token"] && v["playing"] == true)?;
  assert_eq!(changed["mode"], "canvas");
  key("3")?;
  let playing = app
    .wait(|v| v["playing"] == true && v["placement"] == "pursuit" && v["transition"].is_null())?;
  assert_eq!(playing["clock_generation"], started["clock_generation"]);
  assert_eq!(playing["mode"], "scene");
  app.send(json!({"op":"pause"}))?;
  app.send(seek(7, 1))?;
  key("1")?;
  ensure!(monitor_distance(&main, &app.capture("new-target")?) > 8.);
  let old_pose =
    app.send(json!({"op":"pose","scene":"downhill","at":at,"revision":old["base"]}))?;
  assert_eq!(old_pose, pose);
  assert_ne!(
    layer(
      &app.send(json!({"op":"pose","scene":"downhill","at":at}))?,
      "lead-coat"
    ),
    coat
  );
  let undo = app.send(json!({"op":"undo","token":edited["token"]}))?;
  app.wait(|v| v["token"] == undo["token"])?;
  ensure!(monitor_distance(&main, &app.capture("undo")?) < 0.4);
  let redo = app.send(json!({"op":"redo","token":undo["token"]}))?;
  app.wait(|v| v["token"] == redo["token"])?;
  app.send(json!({"op":"compare","revision":old["base"]}))?;
  app.send(json!({"op":"inspect_input","id":"carve","at":at}))?;
  app.capture("reordered")?;
  let saved=app.send(json!({"op":"publish","token":redo["token"],"branch":"main","message":"Change the turn and follow the jacket"}))?;
  app.wait(|v| v["token"] == saved["token"])?;
  app.quit()?;
  let small = Hidden::open(&dir, &project, 860, 580, &out)?;
  small.send(seek(7, 1))?;
  assert_eq!(small.ready()?["token"], saved["token"]);
  small.send(json!({"op":"mode","mode":"scene"}))?;
  small.capture("compact")?;
  small.quit()
}
