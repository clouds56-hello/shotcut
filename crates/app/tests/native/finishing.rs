use super::*;

#[test]
fn follow_type_from_a_shot_to_an_animated_scene_and_an_overlay_across_the_join() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_composition(&project)?;
  let out = capture_directory("finishing")?;
  let documents = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let snapshot = documents()?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let preview = |owner: &str, layer: &str, mode: &str| {
    app.send(json!({"op":"preview_layer","owner":owner,"layer":layer,"mode":mode}))
  };
  app.send(seek(1, 1))?;
  let old = app.ready()?;
  let before = app.capture("opening")?;
  preview("opening", "letters", "hidden")?;
  ensure!(monitor_distance(&before, &app.capture("hidden")?) > 3.);
  preview("opening", "letters", "shown")?;
  ensure!(monitor_distance(&before, &app.capture("back")?) < 0.4);
  preview("opening", "letters", "solo")?;
  assert_eq!(app.ready()?["solo_frame"]["b"], "applied");
  for mode in ["2", "3"] {
    key(mode)?;
    assert_eq!(app.ready()?["solo_frame"]["b"], "outside");
  }
  key("1")?;
  assert_eq!(app.ready()?["solo_frame"]["b"], "applied");
  preview("opening", "letters", "clear_solo")?;
  preview("windows", "nw", "solo")?;
  app.send(seek(2, 1))?;
  let first = app.ready()?;
  assert_eq!(first["transition"]["progress"], 0.);
  assert_eq!(first["solo_frame"]["b"], "outside");
  app.send(seek(9, 4))?;
  assert_eq!(app.ready()?["solo_frame"]["b"], "applied");
  preview("windows", "nw", "clear_solo")?;
  app.send(seek(1, 1))?;
  let found = app.send(json!({"op":"find_sources","query":"First Light"}))?;
  assert!(
    found["items"]
      .as_array()
      .unwrap()
      .iter()
      .any(|x| x["id"] == "heading" && x["kind"] == "title")
  );
  app.send(json!({"op":"select_source","id":"heading"}))?;
  assert_eq!(app.ready()?["occurrences"], 2);
  app.capture("title")?;
  app
    .send(json!({"op":"visit","sequence":"film","placement":"dawn","at":{"ticks":9,"scale":4}}))?;
  assert_eq!(app.ready()?["transition"]["inspecting"], "dawn");
  app.capture("title-fade")?;
  app.send(seek(3, 1))?;
  let grid = app.capture("four")?;
  let at = app.send(json!({"op":"frame","sequence":"film","at":{"ticks":3,"scale":1}}))?;
  let layers = at["picture"]["content"]["layers"].as_array().unwrap();
  assert_eq!(layers.len(), 4);
  assert_eq!(
    layers[1]["content"]["picture"]["at"],
    json!({"ticks":5,"scale":4})
  );
  assert_eq!(
    layers[2]["content"]["picture"]["at"],
    json!({"ticks":3,"scale":2})
  );
  key("2")?;
  app.capture("canvas")?;
  key("3")?;
  app.send(json!({"op":"orbit","yaw":32.,"pitch":14.,"zoom":1.1}))?;
  app.capture("scene")?;
  key("1")?;
  app.send(seek(4, 1))?;
  let join = app.capture("wipe")?;
  preview("film", "stamp", "hidden")?;
  preview("film", "plate", "hidden")?;
  ensure!(monitor_distance(&join, &app.capture("clean")?) > 0.15);
  app.send(json!({"op":"reset_preview"}))?;
  ensure!(monitor_distance(&join, &app.capture("reset")?) < 0.4);
  app.send(json!({"op":"select_source","id":"stamp"}))?;
  assert_eq!(app.ready()?["occurrences"], 1);
  app.capture("uses")?;
  app.click_control("first-use")?;
  let linked = app.ready()?;
  assert!(linked["source"].is_null());
  assert_eq!(linked["at"], json!({"ticks":4,"scale":1}));
  app.send(seek(1, 1))?;
  ensure!(documents()? == snapshot);
  app.send(json!({"op":"compare","revision":old["base"]}))?;
  let saved = app.capture("original")?;
  let changed = app.send(json!({"op":"apply","token":old["token"],"edits":[
    {"op":"set_text","id":"heading","text":"Last run"}
  ]}))?;
  app.wait(|v| v["token"] == changed["token"])?;
  let changed_view = app.ready()?;
  assert_eq!(changed_view["sides"], 2);
  assert_eq!(changed_view["at"], old["at"]);
  assert_eq!(changed_view["mode"], "camera");
  let pair = app.capture("wording")?;
  ensure!(monitor_distance(&saved, &pair) > 0.4);
  for y in (222..440).step_by(4) {
    for x in (274..661).step_by(4) {
      assert_eq!(
        pair.get_pixel(x, y),
        saved.get_pixel(x, y),
        "a working title leaked into A"
      );
    }
  }
  key("b")?;
  let current = app.capture("edited")?;
  ensure!(monitor_distance(&before, &current) > 2.);
  app.send(seek(3, 1))?;
  ensure!(monitor_distance(&grid, &app.capture("edited-four")?) > 0.2);
  let undo = app.send(json!({"op":"undo","token":changed["token"]}))?;
  app.wait(|v| v["token"] == undo["token"])?;
  ensure!(monitor_distance(&grid, &app.capture("undo")?) < 0.4);
  let redo = app.send(json!({"op":"redo","token":undo["token"]}))?;
  app.wait(|v| v["token"] == redo["token"])?;
  app.send(seek(3, 1))?;
  app.send(json!({"op":"play"}))?;
  let was = app.wait(|v| v["playing"] == true && v["audio_clock"] == true)?;
  let replace = app.send(json!({"op":"apply","token":redo["token"],"edits":[
    {"op":"set_text","id":"stamp","text":"07:18    /    WEST RIDGE"}
  ]}))?;
  app.wait(|v| v["token"] == replace["token"] && v["playing"] == true)?;
  let playing = app
    .wait(|v| v["playing"] == true && v["placement"] == "valley" && v["transition"].is_null())?;
  assert_eq!(playing["clock_generation"], was["clock_generation"]);
  app.send(json!({"op":"pause"}))?;
  app.send(seek(5, 1))?;
  app.capture("updated-badge")?;
  let published=app.send(json!({"op":"publish","token":replace["token"],"branch":"main","message":"Change the shared title and arrival time"}))?;
  app.wait(|v| v["token"] == published["token"])?;
  app.quit()?;
  let small = Hidden::open(&dir, &project, 860, 580, &out)?;
  small.send(seek(1, 1))?;
  small.capture("compact")?;
  small.send(seek(4, 1))?;
  small.send(json!({"op":"timeline","zoom":6.,"start":0.355}))?;
  small.capture("compact-wipe")?;
  small.send(json!({"op":"select_source","id":"heading"}))?;
  let reopened = small.ready()?;
  assert_eq!(reopened["token"], published["token"]);
  let word = small.send(json!({"op":"object","id":"heading"}))?;
  assert_eq!(word["object"]["text"], "Last run");
  small.capture("compact-title")?;
  small.quit()
}

#[test]
fn only_visible_overlay_lanes_request_their_own_retimed_inputs() -> Result<()> {
  use review_core::Time;
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_composition(&project)?;
  let out = capture_directory("overlays")?;
  let docs = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let t = Time::millis;
  let initial = app.ready()?;
  app.send(seek(4, 1))?;
  let viewport =
    |zoom: f32, start: f32| app.send(json!({"op":"timeline","zoom":zoom,"start":start}));
  viewport(4., 0.333)?;
  let mut post = vec![];
  for i in 0..24 {
    let (source, offset) = match i {
      0 => ("summit", 250),
      1 => ("summit", 1500),
      2 => ("near-view", 0),
      21 => ("cabin", 0),
      22 => ("sky", 0),
      23 => ("peaks", 0),
      _ => ("forest", 0),
    };
    let mut layer = json!({
      "id":format!("lane-{i}"),"source":source,"offset":t(offset),
      "transform":{"width":240.,"height":135.,"x":(i%3-1)*275,"y":185.},
      "span":{"start":t(3000),"duration":t(2000)},"visible":!(3..21).contains(&i)
    });
    if i == 0 {
      layer["time_map"] = json!([
        {"at":t(0),"input":t(0)},
        {"at":t(400),"input":t(250),"speed":0.},
        {"at":t(1600),"input":t(250),"speed":0.},
        {"at":t(2000),"input":t(500)}
      ]);
    } else if i == 1 {
      layer["time_map"] = json!([
        {"at":t(0),"input":t(0)},{"at":t(2000),"input":t(1000)}
      ]);
    }
    post.push(json!({"kind":"overlay","layer":layer}));
  }
  let change = app.send(json!({"op":"apply","token":initial["token"],"edits":[
    {"op":"set_post","id":"film","post":post}
  ]}))?;
  app.wait(|v| v["token"] == change["token"] && v["overlay_rows"]["total"] == 24)?;
  let before = docs();
  let ready =
    |v: &Value| v["overlay_rows"]["visible"] == v["overlay_rows"]["ready"] && v["pending"] == 0;
  let first = app.wait(|v| ready(v) && v["overlay_rows"]["visible"].as_u64() > Some(20))?;
  let samples = first["overlay_rows"]["samples"].as_array().unwrap();
  assert!(
    samples
      .iter()
      .all(|s| s["id"] == "summit" || s["id"] == "near-view")
  );
  assert!(samples.iter().any(|s| s["id"] == "near-view"));
  let times = samples
    .iter()
    .filter(|s| s["id"] == "summit")
    .map(|s| serde_json::from_value::<Time>(s["time"].clone()).unwrap())
    .collect::<Vec<_>>();
  assert!(
    times
      .iter()
      .all(|&at| (t(250)..t(750)).contains(&at) || (t(1500)..t(2500)).contains(&at))
  );
  assert!(times.iter().any(|&at| at < t(500)));
  assert_eq!(times.iter().filter(|&&at| at == t(500)).count(), 1);
  assert!(times.iter().any(|&at| at > t(2400)));
  app.capture("top")?;
  viewport(64., 0.436)?;
  let zoom =
    app.wait(|v| ready(v) && v["overlay_rows"]["samples"] != first["overlay_rows"]["samples"])?;
  let samples = zoom["overlay_rows"]["samples"].as_array().unwrap();
  assert!(
    samples
      .iter()
      .all(|s| s["id"] == "summit" || s["id"] == "near-view")
  );
  let mut distinct = 0;
  for s in samples.iter().filter(|s| s["id"] == "summit") {
    let at = serde_json::from_value::<Time>(s["time"].clone())?;
    if at != t(500) {
      assert!((t(1950)..t(2040)).contains(&at));
      distinct += 1;
    }
  }
  // At this magnification only frames 94..=97 intersect the viewport.
  // The held layer shares one sample, while the two moving layers each
  // need four. A dense set of interpolated subframes would be misleading.
  assert_eq!(distinct, 4);
  assert_eq!(samples.len(), 9);
  for i in 94..=97 {
    let expected = Time::new(1_500, 1_000)?.plus(Time::new(i - 72, 48)?)?;
    assert!(
      samples
        .iter()
        .any(|s| s["id"] == "summit" && s["time"] == json!(expected))
    );
  }
  app.capture("zoom")?;
  let point = &zoom["inspector_rows"]["links"]["timeline-overlays"];
  assert!(point.is_array());
  let scroll = |delta: f32| app.send(json!({"op":"scroll_test","at":point,"delta":delta}));
  scroll(-2500.)?;
  let end = app.wait(|v| ready(v) && v["overlay_rows"]["visible"] == 3)?;
  let ids = end["overlay_rows"]["samples"]
    .as_array()
    .unwrap()
    .iter()
    .map(|s| s["id"].as_str().unwrap())
    .collect::<Vec<_>>();
  assert_eq!(ids, ["cabin", "peaks", "sky"]);
  assert_eq!(end["at"], first["at"]);
  app.capture("end")?;
  app.send(json!({"op":"pointer_test","from":point}))?;
  let clicked = app.ready()?;
  assert!(clicked["source"].is_null());
  assert_ne!(clicked["at"], end["at"]);
  scroll(2500.)?;
  viewport(4., 0.333)?;
  app.wait(|v| ready(v) && v["overlay_rows"]["samples"] == first["overlay_rows"]["samples"])?;
  assert!(before == docs());
  let undo = app.send(json!({"op":"undo","token":change["token"]}))?;
  let original =
    app.wait(|v| v["token"] == undo["token"] && ready(v) && v["overlay_rows"]["visible"] == 2)?;
  assert_eq!(original["overlay_rows"]["total"], 2);
  assert!(
    original["overlay_rows"]["samples"]
      .as_array()
      .unwrap()
      .iter()
      .all(|s| s["id"] == "stamp" || s["id"] == "plate")
  );
  app.capture("undo")?;

  // When B no longer contains the sequence, the recalled film and
  // all of its layer tiles must come from A. Reuse the same title IDs
  // in the replacement film with different lettering to catch leaks.
  let film = app.send(json!({"op":"object","id":"film"}))?["object"].clone();
  let different = app.send(json!({"op":"apply","token":undo["token"],"edits":[
    {"op":"remove","id":"film"},
    {"op":"create","id":"replacement","name":"Afternoon","object":film},
    {"op":"set_text","id":"stamp","text":"15:10  /  THE WAY DOWN"}
  ]}))?;
  app.wait(|v| v["token"] == different["token"])?;
  let written = docs();
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"visit_reference","sequence":"film","at":t(4000)}))?;
  viewport(4., 0.333)?;
  let historic = app.wait(|v| {
    let rows = &v["overlay_rows"];
    ready(v)
      && v["reference_only"] == true
      && rows["visible"] == 2
      && rows["samples"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["reference"] == true)
  })?;
  assert_eq!(historic["at"], json!(t(4000)));
  app.capture("earlier")?;
  app.send(json!({"op":"compare","revision":null}))?;
  assert_eq!(app.ready()?["sequence"], "replacement");
  assert!(written == docs());
  app.quit()
}
