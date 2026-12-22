use super::*;
use review_core::Time;

fn ready(v: &Value) -> bool {
  let t = &v["scene_lanes"]["thumbnails"];
  v["scene_lanes"]["visible"] == true
    && t["visible"].as_u64() > Some(0)
    && t["visible"] == t["ready"]
    && v["pending"] == 0
}
fn sampled(v: &Value, id: &str) -> bool {
  v["scene_lanes"]["thumbnails"]["samples"]
    .as_array()
    .is_some_and(|samples| samples.iter().any(|s| s["id"] == id))
}

#[test]
fn pin_a_scene_across_cuts_and_visit_each_camera_in_a_dissolve() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("scene-lanes")?;
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let before = docs();
  app.send(seek(4, 1))?;
  let original = app.ready()?;
  assert!(original["scene_lanes"].is_null());
  assert!(
    app
      .send(json!({"op":"scene_lanes","scene":"summit"}))
      .is_err()
  );
  let tracks = app.send(json!({"op":"scene_tracks","sequence":"film","scene":"crossing"}))?;
  assert_eq!(tracks["routes"].as_array().unwrap().len(), 2);
  let cabin = &tracks["layers"][4];
  assert_eq!(cabin["layer"], "cabin");
  let t = Time::millis;
  for (i, when) in [(0, 4600), (1, 7150)] {
    let part = &cabin["intervals"][i];
    assert!(
      part["keys"]
        .as_array()
        .unwrap()
        .iter()
        .any(|k| k["at"] == json!(t(when)) && k["kind"] == "motion")
    );
  }
  app.click_control("scene-pin")?;
  let start = app.wait(|v| ready(v) && sampled(v, "cabin"))?;
  assert_eq!(start["scene_lanes"]["scene"], "crossing");
  assert_eq!(start["scene_lanes"]["rows"], 6);
  assert!(sampled(&start, "forest"));
  assert!(sampled(&start, "cables"));
  assert!(!sampled(&start, "sky"));
  assert_eq!(start["at"], original["at"]);
  app.capture("top")?;
  let selected = app.click_control("lane-name-1")?;
  assert_eq!(selected["expanded_layer"], json!(["crossing", "cabin"]));
  assert_eq!(selected["at"], original["at"]);
  let hidden = app.click_control("lane-eye-1")?;
  assert_eq!(hidden["hidden"], json!([["crossing", "cabin"]]));
  app.capture("hidden")?;
  assert_eq!(app.click_control("lane-eye-1")?["hidden"], json!([]));
  let point = &start["inspector_rows"]["links"]["timeline-scene"];
  assert!(point.is_array());
  let scroll = |delta: f32| app.send(json!({"op":"scroll_test","at":point,"delta":delta}));
  scroll(-1600.)?;
  let bottom = app.wait(|v| ready(v) && sampled(v, "sky") && !sampled(v, "cabin"))?;
  assert_eq!(bottom["at"], start["at"]);
  assert!(sampled(&bottom, "clouds"));
  app.capture("lower")?;
  scroll(1600.)?;
  app.wait(|v| ready(v) && sampled(v, "cabin"))?;
  app.send(json!({"op":"pointer_test","from":point}))?;
  let scrub = app.ready()?;
  assert_ne!(scrub["at"], start["at"]);
  assert!(scrub["source"].is_null());
  app.send(json!({"op":"timeline","zoom":2.,"start":0.25}))?;
  scroll(-1600.)?;
  let last = app.wait(|v| ready(v) && sampled(v, "sky") && !sampled(v, "cabin"))?;
  assert_eq!(last["timeline_start"], 0.25);
  scroll(-1600.)?;
  assert_eq!(app.view()?["timeline_start"], 0.25);
  scroll(1600.)?;
  app.wait(|v| ready(v) && sampled(v, "cabin"))?;
  app.send(json!({"op":"select_source","id":"ridge"}))?;
  let source = app.ready()?;
  assert_eq!(source["scene_lanes"]["visible"], false);
  app.send(json!({"op":"select_source","id":null}))?;
  app.wait(ready)?;
  app.send(json!({"op":"mixer_panel","open":true,"placement":"music"}))?;
  assert_eq!(app.ready()?["scene_lanes"]["visible"], false);
  app.send(json!({"op":"mixer_panel","open":false}))?;
  let resumed = app.wait(ready)?;
  assert_eq!(resumed["zoom"], 2.);
  let unpinned = app.click_control("scene-unpin")?;
  assert!(unpinned["scene_lanes"].is_null());
  assert_eq!(unpinned["at"], resumed["at"]);
  assert_eq!(unpinned["timeline_start"], resumed["timeline_start"]);
  app.click_control("scene-track-toggle")?;
  app.send(json!({"op":"timeline","zoom":1.,"start":0.}))?;
  app.send(seek(1, 1))?;
  let away = app.wait(ready)?;
  assert_eq!(away["scene_lanes"]["scene"], "crossing");
  assert_eq!(away["shot"], "opening");
  let back = app.click_control("lane-name-1")?;
  assert_eq!(back["at"], json!(t(2500)));
  assert_eq!(back["expanded_layer"], json!(["crossing", "cabin"]));
  app.send(json!({"op":"compare","revision":original["base"]}))?;
  app.wait(|v| ready(v) && v["sides"] == 2)?;
  app.capture("pair")?;
  app.send(json!({"op":"compare","revision":null}))?;
  assert_eq!(before, docs());
  let overlap=app.send(json!({"op":"apply","token":original["token"],"edits":[
    {"op":"set_audio","id":"film","audio":[]},
    {"op":"set_transition","id":"film","placement":"passengers","transition":{"from":"valley","duration":t(500)}}
  ]}))?;
  app.wait(|v| v["token"] == overlap["token"] && v["scene_lanes"]["rows"] == 12)?;
  let after = docs();
  app.send(seek(23, 4))?;
  let joint = app.wait(|v| ready(v) && v["transition"]["inspecting"] == "passengers")?;
  assert_eq!(joint["scene_lanes"]["routes"], 2);
  assert!(
    app
      .send(json!({"op":"layer_details","scene":"crossing","layer":"forest","placement":"dawn"}))
      .is_err()
  );
  assert_eq!(app.ready()?["transition"], joint["transition"]);
  let outgoing = app.click_control("lane-name-0")?;
  assert_eq!(outgoing["transition"]["inspecting"], "valley");
  assert_eq!(outgoing["at"], joint["at"]);
  assert_eq!(outgoing["presented"], joint["presented"]);
  assert_eq!(outgoing["clock_generation"], joint["clock_generation"]);
  app.capture("overlap")?;
  let incoming = app.click_control("lane-name-1")?;
  assert_eq!(incoming["transition"]["inspecting"], "passengers");
  assert_eq!(incoming["at"], joint["at"]);
  assert_eq!(incoming["presented"], joint["presented"]);
  app.capture("incoming")?;
  app.send(seek(3, 1))?;
  app.send(json!({"op":"play"}))?;
  let playing = app.wait(|v| v["playing"] == true && v["at"] != json!(t(3000)))?;
  app.send(json!({"op":"scene_lanes","scene":null}))?;
  let running = app.wait(|v| v["playing"] == true && v["scene_lanes"].is_null())?;
  assert_eq!(running["clock_generation"], playing["clock_generation"]);
  app.send(json!({"op":"scene_lanes","scene":"crossing"}))?;
  app.wait(|v| v["playing"] == true && v["scene_lanes"]["rows"] == 12)?;
  app.send(json!({"op":"pause"}))?;
  assert_eq!(docs(), after);
  let mut film = app.send(json!({"op":"object","id":"film"}))?["object"].clone();
  film["shots"].as_array_mut().unwrap().truncate(1);
  let removed = app.send(json!({"op":"apply","token":overlap["token"],"edits":[
    {"op":"replace","id":"film","object":film}
  ]}))?;
  app.wait(|v| v["token"] == removed["token"] && v["scene_lanes"].is_null())?;
  assert!(
    app
      .send(json!({"op":"scene_lanes","scene":"crossing"}))
      .is_err()
  );
  app.quit()
}

#[test]
fn read_a_held_clip_and_its_separate_motion_in_a_small_timeline() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("scene-small")?;
  let app = Hidden::open(&dir, &project, 880, 608, &out)?;
  let t = Time::millis;
  app.send(seek(4, 1))?;
  let old = app.ready()?;
  let mut scene = app.send(json!({"op":"object","id":"crossing"}))?["object"].clone();
  let layers = scene["layers"].as_array_mut().unwrap();
  let new = |name, held| {
    json!({
      "id":name,"source":"summit","offset":t(250),
      "transform":{"x":if held{260.}else{-260.},"y":-200.,"width":320.,"height":180.,"z":100.},
      "span":{"start":t(500),"duration":t(2000)},
      "time_map":if held{json!([
        {"at":t(0),"input":t(0)},{"at":t(400),"input":t(250),"speed":0.},
        {"at":t(1600),"input":t(250),"speed":0.},{"at":t(2000),"input":t(500)}
      ])}else{json!([{"at":t(0),"input":t(0)},{"at":t(2000),"input":t(1000)}])}
    })
  };
  layers.push(new("drift", false));
  layers.push(new("hold", true));
  let changed = app.send(json!({"op":"apply","token":old["token"],"edits":[
    {"op":"replace","id":"crossing","object":scene}
  ]}))?;
  app.wait(|v| v["token"] == changed["token"])?;
  let before = fs::read(project.join("take.changes"))?;
  app.click_control("scene-pin")?;
  app.wait(|v| ready(v) && sampled(v, "summit"))?;
  app.capture("overview")?;
  app.send(json!({"op":"timeline","zoom":64.,"start":0.436}))?;
  let view = app.wait(|v| ready(v) && v["scene_lanes"]["thumbnails"]["visible"] == 5)?;
  let samples = view["scene_lanes"]["thumbnails"]["samples"]
    .as_array()
    .unwrap();
  assert!(samples.iter().all(|s| s["id"] == "summit"));
  assert!(samples.iter().any(|s| s["time"] == json!(t(500))));
  for frame in 94..=97 {
    let expected = t(250).plus(Time::new(frame - 72, 48)?)?;
    assert!(samples.iter().any(|s| s["time"] == json!(expected)));
  }
  app.capture("grid")?;
  app.click_control("lane-eye-0")?;
  app.click_control("lane-name-0")?;
  assert_eq!(before, fs::read(project.join("take.changes"))?);
  let undo = app.send(json!({"op":"undo","token":changed["token"]}))?;
  let gone = app.wait(|v| {
    v["token"] == undo["token"]
      && v["scene_lanes"]["rows"] == 6
      && ready(v)
      && !sampled(v, "summit")
  })?;
  assert_eq!(gone["hidden"], json!([]));
  assert!(gone["expanded_layer"].is_null());
  app.capture("after")?;
  app.quit()
}

#[test]
fn follow_a_library_scene_through_a_held_insert_and_preserve_its_use() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("scene-uses")?;
  let app = Hidden::open(&dir, &project, 970, 704, &out)?;
  let old = app.ready()?;
  let t = Time::millis;
  let size = json!({"width":1280,"height":720});
  let added=app.send(json!({"op":"apply","token":old["token"],"edits":[
    {"op":"create","id":"filmed","name":"Window take","object":{"kind":"clip","source":"wide","span":{"start":t(500),"duration":t(1800)}}},
    {"op":"create","id":"room","name":"Reading room","object":{"kind":"scene_2d","size":size,"duration":t(3000),"layers":[
      {"id":"print","source":"peaks","span":{"start":t(0),"duration":t(3000)},"transform":{"width":1280,"height":720}},
      {"id":"insert","source":"filmed","span":{"start":t(500),"duration":t(2000)},
        "transform":{"width":725,"height":420},
        "time_map":[{"at":t(0),"input":t(0)},{"at":t(400),"input":t(250),"speed":0.},
          {"at":t(1600),"input":t(250),"speed":0.},{"at":t(2000),"input":t(500)}]}
    ]}},
    {"op":"create","id":"nested-picture","name":"Through the window","object":{"kind":"shot","source":"room","duration":t(3000),"size":size}},
    {"op":"create","id":"nested","name":"Looking outside","object":{"kind":"sequence","frame_duration":{"ticks":1,"scale":24},
      "size":size,"shots":[{"id":"parked","shot":"nested-picture"}]}}
  ]}))?;
  app.wait(|v| v["token"] == added["token"])?;
  let files =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let before = files();
  app.send(json!({"op":"select_sequence","id":"nested"}))?;
  app.send(seek(5, 4))?;
  let use_at = app.ready()?;
  app.send(json!({"op":"select_source","id":"crossing","at":t(750)}))?;
  let source = app.ready()?;
  assert_eq!(source["occurrences"], 3);
  assert_eq!(source["sequence_at"], use_at["at"]);
  assert_eq!(source["at"], json!(t(750)));
  // The outer shot is present here, but its insert is still trimmed away.
  let stale = json!({"op":"visit","sequence":"nested","at":t(250),"placement":"parked","scene_lanes":"crossing"});
  assert!(app.send(stale.clone()).is_err());
  let unchanged = app.ready()?;
  for key in [
    "source",
    "at",
    "sequence",
    "sequence_at",
    "scene_lanes",
    "token",
  ] {
    assert_eq!(
      unchanged[key], source[key],
      "rejected navigation changed {key}"
    );
  }
  app.capture("source")?;
  app.click_control("jump-uses")?;
  app.wait(|v| v["inspector_rows"]["links"]["pin-use-2"].is_array())?;
  app.capture("locations")?;
  app.click_control("pin-use-2")?;
  let pinned = app.wait(ready)?;
  assert_eq!(pinned["scene_lanes"]["scene"], "crossing");
  assert_eq!(pinned["scene_lanes"]["routes"], 1);
  assert_eq!(pinned["expanded_layer"], json!(["room", "insert"]));
  assert_eq!(pinned["at"], use_at["at"]);
  assert_eq!(pinned["sequence"], "nested");
  app.capture("pinned")?;
  let inner = app.click_control("lane-name-1")?;
  assert_eq!(inner["source"], "crossing");
  assert_eq!(inner["at"], json!(t(750)));
  assert_eq!(inner["expanded_layer"], json!(["crossing", "cabin"]));
  assert_eq!(inner["scene_lanes"]["visible"], false);
  app.capture("inner")?;
  app.send(json!({"op":"source_back"}))?;
  let returned = app.wait(ready)?;
  assert_eq!(returned["at"], pinned["at"]);
  assert_eq!(returned["sequence"], pinned["sequence"]);
  assert_eq!(returned["expanded_layer"], pinned["expanded_layer"]);
  app.send(json!({"op":"select_sequence","id":"film"}))?;
  assert!(app.ready()?["scene_lanes"].is_null());
  assert!(app.send(stale).is_err());
  assert_eq!(app.ready()?["sequence"], "film");
  app.send(json!({"op":"visit","sequence":"nested","at":t(1250),"placement":"parked","scene_lanes":"crossing"}))?;
  assert_eq!(app.wait(ready)?["at"], pinned["at"]);
  assert_eq!(files(), before);
  let mut room = app.send(json!({"op":"object","id":"room"}))?["object"].clone();
  room["layers"].as_array_mut().unwrap().truncate(1);
  let changed=app.send(json!({"op":"apply","token":added["token"],"edits":[{"op":"replace","id":"room","object":room}]}))?;
  app.wait(|v| v["token"] == changed["token"] && v["scene_lanes"].is_null())?;
  assert!(app.send(json!({"op":"visit","sequence":"nested","at":t(1250),"placement":"parked","scene_lanes":"crossing"})).is_err());
  let old_tracks = app.send(
    json!({"op":"scene_tracks","scene":"crossing","sequence":"film","revision":old["base"]}),
  )?;
  assert_eq!(old_tracks["routes"].as_array().unwrap().len(), 2);
  app.quit()
}

#[test]
fn eyes_stay_on_their_layer_when_depth_crosses_during_a_shot() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("depth-rows")?;
  let app = Hidden::open(&dir, &project, 1240, 820, &out)?;
  let old = app.ready()?;
  let d = Time::seconds(2);
  let size = json!({"width":640,"height":360});
  let span = json!({"start":Time::ZERO,"duration":d});
  let edit = app.send(json!({"op":"apply","token":old["token"],"edits":[
    {"op":"create","id":"cards","name":"Depth crossing","object":{"kind":"scene_2d","size":size,"duration":d,"layers":[
      {"id":"trees","source":"forest","span":span,"transform":size},
      {"id":"footage","source":"summit","span":span,"transform":size,
        "motion":{"kind":"inline","animation":{"duration":d,"channels":[
          {"property":"z","keys":[{"at":Time::ZERO,"value":-50.},{"at":d,"value":50.}]}
        ]}}}
    ]}},
    {"op":"create","id":"over","name":"Crossing","object":{"kind":"shot","source":"cards","size":size,"duration":d}},
    {"op":"create","id":"stack","name":"Changing depth","object":{"kind":"sequence","frame_duration":{"ticks":1,"scale":24},"shots":[{"id":"depth","shot":"over"}],"size":size}}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  app.send(json!({"op":"select_sequence","id":"stack"}))?;
  app.send(json!({"op":"scene_lanes","scene":"cards"}))?;
  app.send(seek(1, 4))?;
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let before = docs();
  let eye = "eye-cards-footage";
  let behind = app.wait(|v| ready(v) && v["inspector_rows"]["links"][eye].is_array())?;
  let pos = &behind["inspector_rows"]["links"][eye];
  assert!(pos[1].as_f64() < behind["inspector_rows"]["links"]["eye-cards-trees"][1].as_f64());
  app.capture("behind")?;
  assert_eq!(
    app.click_control(eye)?["hidden"],
    json!([["cards", "footage"]])
  );
  app.send(seek(7, 4))?;
  let front = app.ready()?;
  assert_eq!(&front["inspector_rows"]["links"][eye], pos);
  let hidden = app.capture("hidden")?;
  app.send(json!({"op":"pointer_test","from":pos}))?;
  assert_eq!(app.ready()?["hidden"], json!([]));
  let revealed = app.capture("front")?;
  assert!(monitor_distance(&hidden, &revealed) > 10.);
  assert_eq!(before, docs());
  app.quit()
}

#[test]
fn focus_a_skier_in_both_cameras_without_hiding_the_other_rider() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_motion(&project)?;
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let before = docs();
  let out = capture_directory("actor-lanes")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  app.send(seek(6, 1))?;
  let initial = app.ready()?;
  let select =
    |layer: &str| app.send(json!({"op":"layer_details","scene":"downhill","layer":layer}));
  let tracks = app
    .send(json!({"op":"scene_tracks","scene":"downhill","branch":"lead-skis","sequence":"film"}))?;
  let layers = tracks["layers"].as_array().unwrap();
  assert_eq!(layers.len(), 20);
  assert!(
    layers
      .iter()
      .all(|row| row["intervals"].as_array().unwrap().len() == 2)
  );
  let base = layers
    .iter()
    .rev()
    .position(|row| row["layer"] == "lead-helmet")
    .unwrap()
    * 2;
  select("lead-helmet")?;
  app.click_control("part-tracks")?;
  let pinned = app.wait(|v| ready(v) && sampled(v, "helmet"))?;
  assert_eq!(pinned["at"], initial["at"]);
  assert_eq!(pinned["scene_lanes"]["branch"], "lead-skis");
  assert_eq!(pinned["scene_lanes"]["layers"], 20);
  assert_eq!(pinned["scene_lanes"]["rows"], 40);
  assert_eq!(pinned["scene_lanes"]["selection_outside"], false);
  assert!(pinned["solo"].is_null() && pinned["hidden"].as_array().unwrap().is_empty());
  app.capture("both")?;
  for (index, placement) in [(base, "valley"), (base + 1, "pursuit")] {
    let active = app.click_control(&format!("lane-name-{index}"))?;
    assert_eq!(active["expanded_layer"][1], "lead-helmet");
    assert_eq!(active["transition"]["inspecting"], placement);
    assert_eq!(active["at"], initial["at"]);
  }
  for bad in [
    json!({"op":"scene_lanes","branch":"lead-skis","scene":null}),
    json!({"op":"scene_lanes","branch":"lead-helmet","scene":"downhill"}),
    json!({"op":"visit","sequence":"film","scene_branch":"lead-skis","at":seek(1,1)["at"]}),
  ] {
    assert!(app.send(bad).is_err());
    assert_eq!(app.view()?["scene_lanes"]["branch"], "lead-skis");
  }
  let artwork = app.click_control("selected-input")?;
  assert_eq!(artwork["source"], "helmet");
  assert_eq!(artwork["scene_lanes"]["visible"], false);
  app.send(json!({"op":"source_back"}))?;
  app.wait(|v| ready(v) && sampled(v, "helmet"))?;
  select("echo-helmet")?;
  let outside = app.wait(|v| {
    v["scene_lanes"]["selection_outside"] == true
      && v["inspector_rows"]["links"]["part-tracks"].is_array()
  })?;
  assert_eq!(outside["scene_lanes"]["branch"], "lead-skis");
  app.capture("outside")?;
  app.click_control("part-tracks")?;
  let switched =
    app.wait(|v| ready(v) && v["scene_lanes"]["branch"] == "echo-skis" && sampled(v, "helmet"))?;
  assert_eq!(switched["expanded_layer"][1], "echo-helmet");
  app.send(json!({"op":"preview_layer","scope":"branch","owner":"downhill","layer":"lead-skis","mode":"solo"}))?;
  let all = app.click_control("scene-unfilter")?;
  assert!(all["scene_lanes"]["branch"].is_null());
  assert_eq!(all["scene_lanes"]["layers"], 45);
  assert_eq!(all["solo"][1], "lead-skis");
  app.click_control("end-layer-solo")?;
  app.click_control("scene-unpin")?;
  app.send(
    json!({"op":"select_source","id":"downhill","at":seek(7,2)["at"],"layer":"echo-glove"}),
  )?;
  super::parts::find(&app, 1294, "jump-uses")?;
  app.wait(|v| v["inspector_rows"]["links"]["group-use-0"].is_array())?;
  app.capture("uses")?;
  app.click_control("group-use-0")?;
  let placed = app.wait(ready)?;
  assert_eq!(placed["scene_lanes"]["branch"], "echo-skis");
  assert_eq!(placed["expanded_layer"][1], "echo-glove");
  assert_eq!(placed["at"], initial["at"]);
  assert_eq!(placed["token"], initial["token"]);
  app.capture("placed")?;
  assert_eq!(before, docs());
  app.quit()
}
