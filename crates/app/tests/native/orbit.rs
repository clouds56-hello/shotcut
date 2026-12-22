//! Read the monitor before releasing the mouse and before a replacement
//! can arrive. Waiting for ready after each gesture would hide blank frames.
use super::*;

#[path = "orbit/depth.rs"]
mod depth;

#[path = "orbit/performance.rs"]
mod performance;

#[path = "orbit/picking.rs"]
mod picking;

#[path = "orbit/spacing.rs"]
mod spacing;

fn check_no_loading(report: &Value) {
  assert_eq!(
    report["loading_paints"],
    json!({"primary":0, "reference":0})
  );
}

fn check_pose(v: &Value) {
  assert_eq!(v["ready"], true);
  assert_eq!(v["shown_at"], v["at"]);
  assert!(v["monitor_size"].is_object());
  assert_eq!(v["shown_observer"], v["observer"]);
}

#[test]
fn a_slow_orbit_keeps_the_picture_and_guides_then_catches_the_pointer() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("slow-orbit")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let files = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let original = files();
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  app.send(seek(215, 24))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  let start = app.ready()?;
  check_pose(&start);
  let before = app.readback("before")?;
  let pointer =
    |phase: &str, x: i32, y: i32| app.send(json!({"op":"pointer_test","phase":phase,"from":[x,y]}));
  let hold = |blocked| app.send(json!({"op":"delay_video_test","blocked":blocked,"paused":true}));
  app.send(json!({"op":"start_trace","capacity":256}))?;
  hold(true)?;
  pointer("down", 600, 245)?;
  for i in 1..=12 {
    pointer("move", 600 + 12 * i, 245 + 5 * i)?;
    let moving = app.view()?;
    assert_eq!(moving["shown_at"], start["at"]);
    assert_eq!(moving["monitor_size"], start["monitor_size"]);
    assert_eq!(moving["shown_observer"], start["observer"]);
    assert_ne!(moving["observer"], start["observer"]);
    assert_eq!(moving["ready"], false);
    assert_eq!(moving["trace"]["issued"], 1);
    check_no_loading(&moving["trace"]);
  }
  let blocked = app.readback("held")?;
  ensure!(
    monitor_distance(&before, &blocked) < 0.1,
    "the parked image or its guides flashed"
  );
  hold(false)?;
  // The pointer is still down. Do not wait for mouse-up to present.
  let settled = app.ready()?;
  check_pose(&settled);
  assert_ne!(settled["observer"], start["observer"]);
  assert_eq!(settled["trace"]["issued"], 2);
  let middle = app.readback("still-down")?;
  ensure!(
    monitor_distance(&middle, &before) > 2.,
    "no visible movement"
  );
  pointer("move", 870, 270)?;
  let final_pose = app.ready()?;
  check_pose(&final_pose);
  assert!(
    final_pose["observer"]["yaw"].as_f64().unwrap()
      < settled["observer"]["yaw"].as_f64().unwrap() - 20.
  );
  pointer("up", 870, 270)?;
  let report = app.send(json!({"op":"finish_trace"}))?;
  check_no_loading(&report);
  assert_eq!(report["issued"], 3);
  assert_eq!(report["renders"].as_array().unwrap().len(), 3);
  assert!(
    report["renders"]
      .as_array()
      .unwrap()
      .iter()
      .any(|r| r["presentation"]["pooled_surfaces"] == 1)
  );
  assert!(
    report["renders"]
      .as_array()
      .unwrap()
      .iter()
      .all(|r| r["cancelled"] == false && r["failed"] == false)
  );
  let paints = report["paints"].as_array().unwrap();
  assert!(paints.iter().any(|paint| {
    paint["observer"] == start["observer"] && paint["requested_observer"] != paint["observer"]
  }));
  assert!(paints.iter().any(|paint| {
    paint["observer"] == settled["observer"] && paint["requested_observer"] == paint["observer"]
  }));
  let after = app.capture("released")?;
  ensure!(
    monitor_distance(&middle, &after) > 1.,
    "did not reach the release position"
  );
  let angle = &final_pose["observer"];
  let same = app
    .send(json!({"op":"orbit","yaw":angle["yaw"],"pitch":angle["pitch"],"zoom":angle["zoom"]}))?;
  check_pose(&same);
  assert_eq!(same["presented"], final_pose["presented"]);

  // A wheel event must preserve the previous image too. Changing mode
  // must immediately invalidate any unfinished observation.
  app.send(json!({"op":"start_trace","capacity":256}))?;
  hold(true)?;
  app.send(json!({"op":"scroll_test","at":[720,270],"delta":44}))?;
  let zooming = app.view()?;
  assert_eq!(zooming["shown_observer"], final_pose["observer"]);
  assert_eq!(zooming["ready"], false);
  assert_ne!(zooming["observer"]["zoom"], angle["zoom"]);
  let held = app.readback("zoom-held")?;
  ensure!(
    monitor_distance(&held, &after) < 0.1,
    "wheel input cleared the picture"
  );
  check_no_loading(&app.send(json!({"op":"finish_trace"}))?);
  app.send(json!({"op":"mode","mode":"camera"}))?;
  hold(false)?;
  let camera = app.ready()?;
  assert!(camera["shown_observer"].is_null());
  app.send(json!({"op":"mode","mode":"scene"}))?;
  let resumed = app.ready()?;
  check_pose(&resumed);
  assert_eq!(resumed["shown_observer"], zooming["observer"]);
  for key in [
    "at",
    "token",
    "sequence",
    "placement",
    "dirty",
    "generation",
    "preview_quality",
    "monitor_size",
  ] {
    assert_eq!(resumed[key], start[key], "{key}");
  }
  // The drag belongs to the monitor even while crossing another panel.
  // Include a release position beyond the last mouse move.
  let yaw = resumed["observer"]["yaw"].as_f64().unwrap();
  let expected = |dx: f64| (yaw - dx * 0.2 + 180.).rem_euclid(360.) - 180.;
  pointer("down", 700, 230)?;
  pointer("move", 1200, 289)?;
  let over_inspector = app.ready()?;
  check_pose(&over_inspector);
  assert_eq!(over_inspector["observer"]["yaw"], expected(500.));
  pointer("up", 1250, 310)?;
  let released = app.ready()?;
  check_pose(&released);
  assert_eq!(released["observer"]["yaw"], expected(550.));
  pointer("move", 820, 190)?;
  assert_eq!(app.ready()?["observer"], released["observer"]);
  assert_eq!(released["token"], start["token"]);
  assert!(files() == original);
  app.quit()
}

#[test]
fn both_panes_keep_turning_and_playing_together() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("orbit-pair")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.ready()?;
  // Changing projection invalidates both panes. Confirm that the
  // recorder observes these loading captions before testing a turn.
  app.send(json!({"op":"start_trace","capacity":1}))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.ready()?;
  let opening = app.send(json!({"op":"finish_trace"}))?;
  for side in ["primary", "reference"] {
    assert!(opening["loading_paints"][side].as_u64().unwrap() > 0);
  }
  let pose = |i: i32| json!({"op":"orbit","yaw":-50+i*4,"pitch":17-i,"zoom":1.1});
  // Both panes need the same recorded moment under a new angle.
  // Reproject the decoded sample without moving the video cursor.
  app.send(seek(45, 24))?;
  app.ready()?;
  app.send(json!({"op":"start_trace","capacity":32}))?;
  app.send(pose(-1))?;
  check_pose(&app.ready()?);
  let redraw = app.send(json!({"op":"finish_trace"}))?;
  check_no_loading(&redraw);
  let inputs = &redraw["renders"][0]["inputs"];
  assert_eq!(inputs["reused_inputs"], 2, "{inputs}");
  assert_eq!(inputs["reader"]["decoded"], 0);
  assert_eq!(inputs["reader"]["seeks"], 0);
  assert!(inputs["projection_bytes"].as_u64().unwrap() > 0);
  for muted in [true, false] {
    app.send(seek(45, 24))?;
    app.send(json!({"op":"mute","muted":muted}))?;
    let parked = app.ready()?;
    check_pose(&parked);
    assert!(parked["reference_size"].is_object());
    app.send(json!({"op":"start_trace","capacity":512}))?;
    app.send(json!({"op":"play"}))?;
    let first = app.wait(|v| v["playing"] == true && v["at"] != parked["at"])?;
    let mut seen = vec![];
    for i in 0..18 {
      let v = app.send(pose(i))?;
      assert_eq!(v["playing"], true);
      assert_eq!(v["clock_generation"], first["clock_generation"]);
      assert_eq!(v["monitor_size"], parked["monitor_size"]);
      assert_eq!(v["reference_size"], parked["reference_size"]);
      assert!(!v["shown_at"].is_null());
      assert_eq!(v["shown_a_at"], v["shown_at"]);
      assert_eq!(v["shown_b_at"], v["shown_at"]);
      assert_eq!(v["ready"], false);
      if seen.last() != Some(&v["shown_observer"]) {
        seen.push(v["shown_observer"].clone());
      }
    }
    ensure!(seen.len() >= 3, "only {} angles while playing", seen.len());
    let ahead = app
      .wait(|v| v["buffered"].as_u64().unwrap_or(0) > 1 && v["shown_observer"] == v["observer"])?;
    assert_ne!(first["at"], ahead["at"]);
    assert_eq!(ahead["clock_generation"], first["clock_generation"]);
    app.send(json!({"op":"pause"}))?;
    let end = app.ready()?;
    check_pose(&end);
    assert_eq!(end["observer"]["yaw"], 18.);
    assert_eq!(end["token"], parked["token"]);
    assert_eq!(end["shown_a_at"], end["shown_b_at"]);
    let report = app.send(json!({"op":"finish_trace"}))?;
    check_no_loading(&report);
    let pairs = report["renders"]
      .as_array()
      .unwrap()
      .iter()
      .map(|r| &r["presentation"])
      .filter(|p| p["surfaces"] == 2)
      .collect::<Vec<_>>();
    assert!(pairs.iter().any(|p| p["pooled_surfaces"] == 2));
    // More than two complete pairs can be retained for playback.
    assert!(
      pairs
        .iter()
        .any(|p| p["pooled_surfaces"].as_u64().unwrap() < 2)
    );
  }
  app.capture("turned")?;
  app.quit()
}

#[test]
fn a_delayed_turn_does_not_follow_the_viewer_into_another_working_file() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("switch-orbit")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let history = review_store::History::open(project.join("first-light.review"))?;
  let other = history.checkout(
    history.head(&"main".parse().unwrap())?,
    project.join("other.changes"),
  )?;
  let files = || {
    ["first-light.review", "take.changes", "other.changes"]
      .map(|name| fs::read(project.join(name)).unwrap())
  };
  let original = files();
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let observe = || -> Result<()> {
    app.send(seek(163, 24))?;
    app.send(json!({"op":"mode","mode":"scene"}))?;
    check_pose(&app.ready()?);
    Ok(())
  };
  observe()?;
  let first = app.view()?;
  for (file, token) in [
    ("other.changes", json!(other.status()?.token)),
    ("take.changes", first["token"].clone()),
  ] {
    app.send(json!({"op":"delay_video_test","blocked":true,"paused":true}))?;
    app.send(json!({"op":"orbit","yaw":103,"pitch":-6,"zoom":1.4}))?;
    assert_ne!(app.view()?["shown_observer"]["yaw"], 103.);
    app.send(json!({"op":"open_test","file":file}))?;
    let opened = app.ready()?;
    assert_eq!(opened["token"], token);
    assert!(opened["shown_observer"].is_null());
    observe()?;
    app.send(json!({"op":"start_trace","capacity":256}))?;
    for yaw in [-24, 12, 30] {
      app.send(json!({"op":"orbit","yaw":yaw,"pitch":12,"zoom":1.2}))?;
      let settled = app.ready()?;
      check_pose(&settled);
      assert_eq!(settled["shown_observer"]["yaw"], f64::from(yaw));
      assert_eq!(settled["token"], token);
    }
    app.readback(if file == "other.changes" {
      "other"
    } else {
      "returned"
    })?;
    let trace = app.send(json!({"op":"finish_trace"}))?;
    check_no_loading(&trace);
    let paints = trace["paints"].as_array().unwrap();
    assert!(paints.iter().all(|p| p["observer"]["yaw"] != 103.));
    assert!(
      paints
        .iter()
        .any(|p| p["dispatch"]["turn_wakes"].as_u64().unwrap() > 0)
    );
  }
  assert!(files() == original);
  app.quit()
}
