use super::*;

#[path = "trails/focus.rs"]
mod focus;
#[path = "trails/follow.rs"]
mod follow;
#[path = "trails/live.rs"]
mod live;
#[path = "trails/monitor.rs"]
mod monitor;
#[path = "trails/point.rs"]
mod point;
#[path = "trails/rebuilt.rs"]
mod rebuilt;

fn settled(v: &Value) -> bool {
  let b = &v["motion_trails"]["b"];
  b["pending"] == false && b["exact"]["at"] == v["shown_at"] && v["ready"] == true
}

#[test]
fn follow_a_part_and_its_camera_under_independent_observers() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_motion(&project)?;
  let out = capture_directory("paths")?;
  let files =
    || ["first-light.review", "take.changes"].map(|file| fs::read(project.join(file)).unwrap());
  let before = files();
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let path = |enabled| app.send(json!({"op":"motion_trails","enabled":enabled}));
  app.send(seek(7, 1))?;
  let first = app.ready()?;
  assert!(path(true).is_err());
  key("3")?;
  app.send(json!({"op":"layer_details","scene":"downhill","layer":"lead-glove"}))?;
  let plain = app.capture("before")?;
  app.click_control("motion-trails")?;
  let seen = app.wait(settled)?;
  let b = &seen["motion_trails"]["b"];
  assert_eq!(b["scope"]["placement"], "pursuit");
  assert_eq!(b["target"]["layer"], "lead-glove");
  assert_eq!(b["at"], first["at"]);
  let info = app.send(
    json!({"op":"motion_path","scope":b["scope"],"target":b["target"],"at":b["at"],"samples":2}),
  )?;
  assert_eq!(b["exact"], info["path"]["samples"][1]);
  let painted = app.capture("mounted")?;
  ensure!(
    monitor_distance(&plain, &painted) > 0.05,
    "motion paths missing from picture"
  );
  app.send(json!({"op":"delay_video_test","blocked":true,"paused":true}))?;
  let waiting = app.send(json!({"op":"orbit","yaw":26.,"pitch":-23.,"zoom":1.1}))?;
  assert_eq!(waiting["shown_observer"], seen["observer"]);
  assert_eq!(waiting["motion_trails"]["b"]["exact"], b["exact"]);
  let held = app.readback("held-trail")?;
  // Include the legend and the motion path under the old projection.
  ensure!(
    image::imageops::crop_imm(&held, 285, 120, 760, 465).to_image()
      == image::imageops::crop_imm(&painted, 285, 120, 760, 465).to_image(),
    "the trail or legend moved ahead of the picture"
  );
  app.send(json!({"op":"delay_video_test","blocked":false}))?;
  let turned = app.wait(settled)?;
  assert_eq!(turned["shown_observer"], waiting["observer"]);
  assert_eq!(turned["motion_trails"]["b"]["exact"], b["exact"]);
  ensure!(monitor_distance(&painted, &app.capture("turned")?) > 3.);
  key("f")?;
  app.wait(settled)?;
  app.capture("focused")?;
  key("f")?;
  app
    .send(json!({"op":"preview_layer","owner":"downhill","layer":"lead-glove","mode":"hidden"}))?;
  let hidden = app.wait(settled)?;
  assert_eq!(hidden["motion_trails"]["b"]["show_part"], false);
  assert_eq!(hidden["motion_trails"]["b"]["exact"], b["exact"]);
  app.capture("hidden")?;
  app.send(json!({"op":"preview_layer","owner":"downhill","layer":"lead-glove","mode":"shown"}))?;
  app.send(seek(6, 1))?;
  let arriving = app.wait(settled)?;
  assert_eq!(
    arriving["motion_trails"]["b"]["scope"]["placement"],
    "pursuit"
  );
  app.send(json!({"op":"inspect_transition","placement":"valley"}))?;
  let leaving =
    app.wait(|v| settled(v) && v["motion_trails"]["b"]["scope"]["placement"] == "valley")?;
  assert_eq!(arriving["at"], leaving["at"]);
  assert_ne!(
    arriving["motion_trails"]["b"]["exact"]["camera"],
    leaving["motion_trails"]["b"]["exact"]["camera"]
  );
  app.capture("outgoing")?;
  key("g")?;
  assert!(app.ready()?["motion_trails"]["b"].is_null());
  key("g")?;
  app.wait(settled)?;
  key("p")?;
  assert_eq!(app.ready()?["motion_trails"]["enabled"], false);
  path(true)?;
  app.send(seek(7, 1))?;
  app.send(json!({"op":"compare_base"}))?;
  let pair = app.wait(|v| {
    settled(v) && v["motion_trails"]["a"]["exact"]["at"] == v["shown_a_at"] && v["sides"] == 2
  })?;
  assert_eq!(
    pair["motion_trails"]["a"]["exact"],
    pair["motion_trails"]["b"]["exact"]
  );
  app.capture("pair")?;
  assert_eq!(pair["token"], first["token"]);
  assert!(before == files());
  app.quit()?;
  let small = Hidden::open(&dir, &project, 860, 580, &out)?;
  small.send(seek(7, 1))?;
  small.send(json!({"op":"mode","mode":"scene"}))?;
  small.send(json!({"op":"layer_details","scene":"downhill","layer":"lead-coat"}))?;
  small.click_control("motion-trails")?;
  small.wait(settled)?;
  small.capture("compact")?;
  assert!(before == files());
  small.quit()
}

#[test]
fn a_live_tracking_change_only_moves_the_working_lens() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_motion(&project)?;
  let out = capture_directory("path-update")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let original = fs::read(project.join("first-light.review"))?;
  app.send(seek(7, 1))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"layer_details","scene":"downhill","layer":"lead-glove"}))?;
  app.send(json!({"op":"motion_trails","enabled":true}))?;
  let ready =
    |v: &Value| settled(v) && v["sides"] == 2 && v["motion_trails"]["a"]["exact"]["at"] == v["at"];
  let was = app.wait(ready)?;
  let baseline = &was["motion_trails"]["a"]["exact"];
  assert_eq!(baseline, &was["motion_trails"]["b"]["exact"]);
  app.send(seek(4, 1))?;
  let start = app.send(json!({"op":"play"}))?;
  let edited=app.send(json!({"op":"apply","token":was["token"],"edits":[
    {"op":"set_tracking","id":"detail","tracking":{"target":{"layer":"lead-glove"},"screen":[0.27,0.68]}}
  ]}))?;
  let playing = app.wait(|v| {
    v["token"] == edited["token"]
      && v["playing"] == true
      && v["motion_trails"]["b"]["scope"]["placement"] == "pursuit"
      && v["motion_trails"]["b"]["exact"]["point"]["gate"][0]
        .as_f64()
        .is_some_and(|x| (x - 0.27).abs() < 1e-6)
  })?;
  assert_eq!(playing["clock_generation"], start["clock_generation"]);
  app.send(json!({"op":"pause"}))?;
  app.send(seek(7, 1))?;
  let live = app.wait(ready)?;
  let a = &live["motion_trails"]["a"]["exact"];
  let b = &live["motion_trails"]["b"]["exact"];
  assert_eq!(a, baseline);
  assert_ne!(a["eye"], b["eye"]);
  assert_eq!(a["point"]["world"], b["point"]["world"]);
  for (i, value) in [0.27, 0.68].into_iter().enumerate() {
    assert!((b["point"]["gate"][i].as_f64().unwrap() - value).abs() < 1e-6);
  }
  let changed = fs::read(project.join("take.changes"))?;
  app.capture("compare")?;
  let camera = app.send(json!({"op":"mode","mode":"camera"}))?;
  assert!(camera["motion_trails"]["a"].is_null());
  app.capture("film")?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  let returned = app.wait(ready)?;
  assert_eq!(returned["at"], live["at"]);
  assert_eq!(returned["motion_trails"]["b"]["exact"], *b);
  assert!(changed == fs::read(project.join("take.changes"))?);
  let undo = app.send(json!({"op":"undo","token":edited["token"]}))?;
  let reverted = app.wait(|v| v["token"] == undo["token"] && ready(v))?;
  assert_eq!(reverted["motion_trails"]["b"]["exact"], *baseline);

  // Replace the scene while both observers follow a soloed layer.
  app.send(json!({"op":"layer_details","scene":"downhill","layer":"trail"}))?;
  app.send(json!({"op":"preview_layer","owner":"downhill","layer":"trail","mode":"solo"}))?;
  app.send(json!({"op":"frame_layer","enabled":true}))?;
  let solo = app.wait(|v| ready(v) && v["motion_trails"]["b"]["target"]["layer"] == "trail")?;
  assert_eq!(solo["frame_layer"], true);
  assert_eq!(solo["solo"], json!(["downhill", "trail"]));
  assert_eq!(solo["token"], undo["token"]);
  let mut scene = app.send(json!({"op":"object","id":"downhill"}))?["object"].clone();
  scene["layers"]
    .as_array_mut()
    .unwrap()
    .retain(|l| l["id"] != "trail");
  let removed = app.send(json!({"op":"apply","token":solo["token"],"edits":[
    {"op":"replace","id":"downhill","object":scene}
  ]}))?;
  let after = app.wait(|v| v["token"] == removed["token"] && ready(v))?;
  assert_eq!(after["at"], solo["at"]);
  assert!(after["expanded_layer"].is_null() && after["solo"].is_null());
  assert_eq!(after["frame_layer"], false);
  for side in ["a", "b"] {
    assert_eq!(after["motion_trails"][side]["target"]["layer"], "lead-coat");
  }
  let restored = app.send(json!({"op":"undo","token":after["token"]}))?;
  let final_view = app.wait(|v| v["token"] == restored["token"] && ready(v))?;
  assert!(final_view["expanded_layer"].is_null() && final_view["solo"].is_null());
  assert_eq!(final_view["frame_layer"], false);
  assert_eq!(
    final_view["motion_trails"]["b"]["exact"],
    after["motion_trails"]["b"]["exact"]
  );
  assert!(original == fs::read(project.join("first-light.review"))?);
  app.quit()
}

#[test]
fn an_animated_sheet_and_the_camera_share_the_same_material_point() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("path-grid")?;
  let app = Hidden::open(&dir, &project, 1250, 831, &out)?;
  let surface = json!({"layer":"clouds","uv":[1./3.,0.5],"space":"surface"});
  app.send(seek(5, 1))?;
  let original = app.ready()?;
  let change = app.send(json!({"op":"apply","token":original["token"],"edits":[
    {"op":"set_tracking","id":"wide","tracking":{"target":surface,"screen":[0.42,0.33]}}
  ]}))?;
  app.wait(|v| v["token"] == change["token"] && v["ready"] == true)?;
  let docs = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let before = docs();
  app.send(json!({"op":"layer_details","scene":"crossing","layer":"clouds"}))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"motion_trails","enabled":true}))?;
  let seen = app.wait(settled)?;
  let path = &seen["motion_trails"]["b"];
  assert_eq!(path["target"], surface);
  let at = &path["exact"]["timing"]["input"];
  let spot = |space: &str| {
    app.send(json!({"op":"anchor_point","scene":"crossing","at":at,
    "target":{"layer":"clouds","space":space,"uv":surface["uv"]}}))
  };
  assert_eq!(spot("surface")?["world"], path["exact"]["point"]["world"]);
  assert_ne!(spot("rigid")?["world"], path["exact"]["point"]["world"]);
  app.capture("clouds")?;
  app.send(json!({"op":"reset_preview"}))?;
  let clean = app.ready()?;
  assert_eq!(clean["motion_trails"]["enabled"], false);
  assert!(clean["motion_trails"]["b"].is_null());
  assert!(before == docs());
  app.quit()
}

#[test]
fn a_world_trail_has_no_lens_in_the_asset_and_keeps_the_shots_own_clock() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_spatial(&project)?;
  let out = capture_directory("path-space")?;
  let docs = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let before = docs();
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  app.send(seek(4, 1))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"motion_trails","enabled":true}))?;
  let shot = app.wait(settled)?;
  let path = &shot["motion_trails"]["b"];
  assert_eq!(path["target"]["layer"], "lift");
  assert_eq!(path["exact"]["shot_at"], seek(1, 1)["at"]);
  assert_eq!(path["exact"]["timing"]["input"], seek(4, 1)["at"]);
  assert!(path["exact"]["eye"].is_array());
  for (i, n) in [0.46, 0.54].into_iter().enumerate() {
    assert!((path["exact"]["point"]["gate"][i].as_f64().unwrap() - n).abs() < 1e-6)
  }
  app.capture("filmed")?;
  app.send(json!({"op":"layer_details","scene":"station","layer":"lift"}))?;
  app.send(json!({"op":"inspect_input","id":"station","at":seek(4,1)["at"]}))?;
  app.send(json!({"op":"layer_details","scene":"station","layer":"lift"}))?;
  let asset = app.wait(|v| settled(v) && v["motion_trails"]["b"]["scope"]["kind"] == "source")?;
  let view = &asset["motion_trails"]["b"]["exact"];
  assert!(view["camera"].is_null() && view["eye"].is_null() && view["point"]["gate"].is_null());
  assert_eq!(view["timing"]["input"], seek(4, 1)["at"]);
  app.capture("asset")?;
  app.send(json!({"op":"orbit","yaw":-75.,"pitch":40.,"zoom":1.02}))?;
  let moved = app.wait(settled)?;
  assert_eq!(moved["motion_trails"]["b"]["exact"], *view);
  app.capture("asset-turned")?;
  app.send(json!({"op":"source_back"}))?;
  let restored = app.wait(settled)?;
  assert_eq!(restored["motion_trails"]["b"]["exact"], path["exact"]);
  assert_eq!(restored["observer"], shot["observer"]);
  assert!(before == docs());
  app.quit()
}

#[test]
fn between_sparse_marks_the_reading_belongs_to_the_presented_picture() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_motion(&project)?;
  let out = capture_directory("path-sparse")?;
  let app = Hidden::open(&dir, &project, 1100, 710, &out)?;
  let original = app.ready()?;
  let mut film = app.send(json!({"op":"object","id":"film"}))?["object"].clone();
  film["frame_duration"] = seek(1, 120)["at"].clone();
  let edit = app.send(json!({"op":"apply","token":original["token"],"edits":[
    {"op":"replace","id":"film","object":film}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let before = fs::read(project.join("take.changes"))?;
  app.send(seek(7, 1))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"layer_details","scene":"downhill","layer":"lead-glove"}))?;
  app.send(json!({"op":"motion_trails","enabled":true}))?;
  let start = app.wait(settled)?;
  let path = &start["motion_trails"]["b"];
  assert_eq!(path["sparse"], true);
  let query = |at: &Value, count| {
    app.send(json!({
      "op":"motion_path", "scope":path["scope"], "target":path["target"], "at":at,"samples":count
    }))
  };
  let base = query(&path["at"], 192)?;
  let regular = base["path"]["samples"].as_array().unwrap();
  assert_eq!(regular.len(), path["samples"].as_u64().unwrap() as usize);
  let play = app.send(json!({"op":"play"}))?;
  let between = |v: &Value| {
    let b = &v["motion_trails"]["b"];
    v["playing"] == true
      && b["pending"] == false
      && b["scope"] == path["scope"]
      && b["target"] == path["target"]
      && !regular.iter().any(|s| s["at"] == v["shown_at"])
  };
  let shown = app.wait(between)?;
  let b = &shown["motion_trails"]["b"];
  assert_eq!(b["exact"]["at"], shown["shown_at"]);
  assert_eq!(b["samples"], path["samples"]);
  assert_eq!(shown["clock_generation"], play["clock_generation"]);
  app.send(json!({"op":"pause"}))?;
  let at = &shown["shown_at"];
  let check = query(at, 2)?;
  assert_eq!(check["path"]["samples"][1], b["exact"]);
  app.send(json!({"op":"seek","at":at}))?;
  let paused = app.wait(settled)?;
  assert_eq!(paused["motion_trails"]["b"]["exact"], b["exact"]);
  app.capture("between")?;
  app
    .send(json!({"op":"preview_layer","owner":"downhill","layer":"lead-glove","mode":"hidden"}))?;
  let hidden = app.wait(settled)?;
  assert_eq!(hidden["motion_trails"]["b"]["show_part"], false);
  assert_eq!(hidden["motion_trails"]["b"]["exact"], b["exact"]);
  assert_eq!(hidden["token"], edit["token"]);
  assert!(fs::read(project.join("take.changes"))? == before);
  app.quit()
}

#[test]
fn the_scene_stays_fixed_as_the_camera_travels_across_a_soloed_plate() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("path-overview")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let original = app.ready()?;
  let t = |ms: u64| seek(ms, 1000)["at"].clone();
  let change=app.send(json!({"op":"apply","token":original["token"],"edits":[
    {"op":"set_motion","id":"wide","motion":{"kind":"inline","animation":{"duration":t(3500),"channels":[
      {"property":"x","keys":[{"at":t(0),"value":-1070},{"at":t(3500),"value":2020}]},
      {"property":"y","keys":[{"at":t(0),"value":-300},{"at":t(3500),"value":275}]},
      {"property":"roll","keys":[{"at":t(0),"value":-15},{"at":t(3500),"value":50}]},
      {"property":"zoom","keys":[{"at":t(0),"value":1.15},{"at":t(3500),"value":2.4}]}
    ]}}}
  ]}))?;
  app.wait(|v| v["token"] == change["token"])?;
  let docs = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let before = docs();
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  app.send(seek(3, 1))?;
  key("3")?;
  app.send(json!({"op":"preview_layer","owner":"crossing","layer":"peaks","mode":"solo"}))?;
  app.ready()?;
  key("p")?;
  let start = app.wait(settled)?;
  app.capture("framed")?;
  key("g")?;
  let first = app.capture("plain")?;
  for (at, label) in [(4, "middle"), (5, "end")] {
    app.send(seek(at, 1))?;
    let next = app.capture(label)?;
    assert_eq!(monitor_distance(&first, &next), 0.);
  }
  key("g")?;
  let end = app.wait(settled)?;
  let camera = |v: &Value| {
    v["motion_trails"]["b"]["exact"]["camera"]["x"]
      .as_f64()
      .unwrap()
  };
  assert!(camera(&end) - camera(&start) > 1000.);
  app.capture("moved")?;
  app.send(json!({"op":"orbit","yaw":50.,"pitch":-12.,"zoom":1.0}))?;
  app.wait(settled)?;
  key("g")?;
  let turned = app.capture("turned")?;
  assert!(monitor_distance(&first, &turned) > 1.);
  app.send(seek(3, 1))?;
  assert_eq!(monitor_distance(&turned, &app.capture("turned-start")?), 0.);
  key("g")?;
  app.wait(settled)?;
  key("p")?;
  key("g")?;
  let single = app.capture("one-frame")?;
  assert!(monitor_distance(&turned, &single) > 1.);
  assert_eq!(app.ready()?["at"], start["at"]);
  // Hold the rolling queue at its first picture. Toggling the path
  // must not reset sound. On pause the same instant needs one redraw.
  app.send(json!({"op":"mute","muted":true}))?;
  let hold = |blocked| app.send(json!({"op":"delay_video_test","blocked":blocked}));
  for (enabled, expected, label) in [
    (true, &turned, "pause-with"),
    (false, &single, "pause-without"),
  ] {
    key("g")?;
    app.ready()?;
    hold(true)?;
    let started = app.send(json!({"op":"play"}))?;
    app.send(json!({"op":"motion_trails","enabled":enabled}))?;
    let frozen = app.wait(|v| {
      v["playing"] == true
        && v["motion_trails"]["enabled"] == enabled
        && v["video_buffering"] == true
        && (!enabled || settled(v))
    })?;
    assert_eq!(frozen["clock_generation"], started["clock_generation"]);
    assert_eq!(frozen["shown_at"], start["at"]);
    app.send(json!({"op":"pause"}))?;
    hold(false)?;
    app.wait(|v| {
      v["ready"] == true && v["presented"].as_u64().unwrap() > frozen["presented"].as_u64().unwrap()
    })?;
    key("g")?;
    assert_eq!(monitor_distance(expected, &app.capture(label)?), 0.);
    assert_eq!(app.ready()?["at"], start["at"]);
  }
  assert!(docs() == before);
  app.quit()
}
