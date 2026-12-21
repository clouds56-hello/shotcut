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
  let curve = app.click_control("cue-lead-turns")?;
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
  let related = app.click_control("related-Parent-lead-skis")?;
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
  assert_eq!(plot["view_modes"], json!([]));
  assert!(plot["mode"].is_null());
  assert!(app.send(json!({"op":"mode","mode":"camera"})).is_err());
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

#[test]
fn follow_a_point_on_the_clouds_and_restore_the_old_rigid_view() -> Result<()> {
  use review_core::Time;
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("surface")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let app = Hidden::open(&dir, &project, 1460, 956, &out)?;
  app.send(seek(5, 1))?;
  let original = app.ready()?;
  let time = Time::millis(2500);
  let uv = [1. / 3., 0.5];
  let surface = json!({"layer":"clouds","uv":uv,"space":"surface"});
  let rigid = json!({"layer":"clouds","uv":uv});
  let point =
    |a: &Value| app.send(json!({"op":"anchor_point","scene":"crossing","at":time,"target":a}));
  let flat = point(&rigid)?;
  let fold = point(&surface)?;
  assert_ne!(flat["world"], fold["world"]);
  let later =
    app.send(json!({"op":"anchor_point","scene":"crossing","at":Time::ZERO,"target":surface}))?;
  let start =
    app.send(json!({"op":"anchor_point","scene":"crossing","at":Time::ZERO,"target":rigid}))?;
  assert_eq!(later["world"], start["world"]);
  let moving = app.send(json!({"op":"apply","token":original["token"],"edits":[
    {"op":"set_tracking","id":"wide","tracking":{"target":surface,"screen":[0.4,0.32]}},
    {"op":"set_lens","id":"wide","lens":{"aperture":20,"focus_distance":3600},"target":surface}
  ]}))?;
  app.wait(|v| v["token"] == moving["token"] && v["ready"] == true)?;
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let after = docs();
  let picture =
    |rev: &Value| app.send(json!({"op":"picture","shot":"wide","at":time,"revision":rev}));
  let sample = picture(&Value::Null)?;
  assert_eq!(sample["target"], fold["world"]);
  assert!(picture(&original["base"])?["target"].is_null());
  app.capture("camera")?;
  app.send(json!({"op":"scene_lanes","scene":"crossing"}))?;
  app.send(json!({"op":"layer_details","scene":"crossing","layer":"clouds"}))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.wait(|v| v["inspector_rows"]["links"]["lane-name-4"].is_array())?;
  let mesh = app.capture("observe")?;
  let cyan = |img: &image::RgbImage| {
    img
      .enumerate_pixels()
      .filter(|(x, y, c)| {
        (268..1146).contains(x)
          && (109..418).contains(y)
          // The antialiased strokes blend with the sky and the
          // dark outline. Compare hue separation against the same
          // picture without guides, rather than one exact RGB triplet.
          && c[1].saturating_sub(c[0])>51
          && (14..70).contains(&c[2].saturating_sub(c[1]))
          && c[2]>158
      })
      .count()
  };
  let mesh_pixels = cyan(&mesh);
  app.send(json!({"op":"guides","visible":false}))?;
  let plain = app.capture("no-guides")?;
  ensure!(
    mesh_pixels > cyan(&plain) + 90,
    "grid was not painted: {mesh_pixels} vs {}",
    cyan(&plain)
  );
  app.send(json!({"op":"guides","visible":true}))?;
  app.send(json!({"op":"layer_details","scene":"crossing","layer":"forest"}))?;
  let box_only = app.capture("tree")?;
  ensure!(
    mesh_pixels > cyan(&box_only) + 90,
    "grid remained on unrelated layer"
  );
  app.send(json!({"op":"layer_details","scene":"crossing","layer":"clouds"}))?;
  app.send(json!({"op":"frame_layer","enabled":true}))?;
  app.send(json!({"op":"orbit","yaw":22.,"pitch":31.,"zoom":1.6}))?;
  app.capture("detail")?;
  app.send(json!({"op":"frame_layer","enabled":false}))?;
  app.send(json!({"op":"compare","revision":original["base"]}))?;
  app.wait(|v| v["ready"] == true && v["sides"] == 2)?;
  app.capture("both")?;
  app.send(json!({"op":"compare","revision":null}))?;
  app.send(json!({"op":"preview_layer","owner":"crossing","layer":"clouds","mode":"hidden"}))?;
  assert_eq!(point(&surface)?["world"], fold["world"]);
  app.send(json!({"op":"compare","revision":original["base"]}))?;
  let compare = app.wait(|v| v["ready"] == true && v["sides"] == 2)?;
  assert_eq!(compare["at"], original["at"]);
  let invisible = app.capture("hidden")?;
  ensure!(
    cyan(&invisible) < mesh_pixels,
    "hidden layer retained its grid"
  );
  assert_eq!(after, docs());
  app.send(json!({"op":"reset_preview"}))?;
  let undo = app.send(json!({"op":"undo","token":moving["token"]}))?;
  app.wait(|v| v["token"] == undo["token"] && v["ready"] == true)?;
  assert!(picture(&Value::Null)?["target"].is_null());
  let redo = app.send(json!({"op":"redo","token":undo["token"]}))?;
  app.wait(|v| v["token"] == redo["token"] && v["ready"] == true)?;
  assert_eq!(picture(&Value::Null)?["target"], fold["world"]);
  app.quit()
}
