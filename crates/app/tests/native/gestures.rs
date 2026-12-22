//! A drag may finish over another panel with no final mouse-move. Use a
//! direct click or a full drag as the reference for that release position.
use super::*;

#[path = "gestures/performance.rs"]
mod performance;

fn pointer(app: &Hidden, phase: &str, x: i32, y: f64) -> Result<()> {
  app.send(json!({"op":"pointer_test","phase":phase,"from":[x,y]}))?;
  Ok(())
}

fn row_y(app: &Hidden, name: &str) -> Result<f64> {
  let v = app.wait(|v| v["inspector_rows"]["links"][name].is_array())?;
  v["inspector_rows"]["links"][name][1]
    .as_f64()
    .context("missing track")
}

fn scrub(app: &Hidden, name: &str, xs: [i32; 3]) -> Result<Value> {
  let [down, movement, up] = xs;
  let y = row_y(app, name)?;
  app.send(json!({"op":"pointer_test","from":[up,y]}))?;
  let expected = app.ready()?;
  let reference = app.readback(&format!("{name}-click"))?;
  app.send(json!({"op":"start_trace","capacity":128}))?;
  pointer(app, "down", down, y)?;
  pointer(app, "move", movement, y)?;
  let midway = app.ready()?;
  assert_ne!(expected["at"], midway["at"]);
  pointer(app, "up", up, 310.)?;
  let end = app.ready()?;
  let log = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(log["loading_paints"], json!({"primary":0,"reference":0}));
  assert_eq!(expected["at"], end["at"]);
  assert_eq!(end["at"], end["shown_at"]);
  assert_eq!(expected["source"], end["source"]);
  assert_eq!(end["playing"], false);
  if end["sides"] == 2 {
    assert_eq!(end["shown_a_at"], end["shown_b_at"]);
    assert!(end["reference_size"].is_object());
  }
  let released = app.readback(&format!("{name}-released"))?;
  ensure!(
    monitor_distance(&reference, &released) < 0.1,
    "release changed the view"
  );
  // Return to the same sample with just a press and a release.
  pointer(app, "down", down, y)?;
  pointer(app, "up", up, 310.)?;
  let direct = app.ready()?;
  assert_eq!(direct["at"], expected["at"]);
  Ok(direct)
}

#[test]
fn finish_ruler_layer_source_and_pan_at_the_release_position() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let files = || ["first-light.review", "take.changes"].map(|p| fs::read(project.join(p)).unwrap());
  let before = files();
  let out = capture_directory("gesture")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let token = app.ready()?["token"].clone();
  scrub(&app, "timeline-ruler", [452, 605, 1011])?;
  app.send(json!({"op":"timeline","zoom":2.0,"start":0.25}))?;
  app.ready()?;
  scrub(&app, "timeline-ruler", [812, 643, 317])?;
  app.send(json!({"op":"scene_lanes","scene":"crossing"}))?;
  app.ready()?;
  scrub(&app, "lane-name-0", [420, 643, 989])?;
  app.send(json!({"op":"scene_lanes","scene":null}))?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.ready()?;
  let pair = scrub(&app, "timeline-ruler", [812, 643, 399])?;
  let zoom = || app.send(json!({"op":"monitor_zoom","scale":"quad","center":[0.5,0.5]}));
  zoom()?;
  app.ready()?;
  app.send(json!({"op":"pointer_test","from":[530,251],"to":[789,309]}))?;
  let expected = app.ready()?;
  let full = app.readback("pan-full")?;
  zoom()?;
  app.ready()?;
  pointer(&app, "down", 530, 251.)?;
  pointer(&app, "move", 569, 292.)?;
  let mid = app.ready()?;
  pointer(&app, "up", 789, 309.)?;
  let end = app.ready()?;
  assert_ne!(mid["monitor_zoom"], expected["monitor_zoom"]);
  assert_eq!(end["monitor_zoom"], expected["monitor_zoom"]);
  assert_eq!(end["presented"], pair["presented"]);
  assert!(monitor_distance(&full, &app.readback("pan-release")?) < 0.1);
  app.send(json!({"op":"compare","revision":null}))?;
  app.send(json!({"op":"inspect_input","id":"opening","at":{"ticks":0,"scale":1}}))?;
  app.ready()?;
  let local = scrub(&app, "source-scrubber", [492, 650, 963])?;
  assert_eq!(local["source"], "opening");
  assert_eq!(local["sequence_at"], pair["sequence_at"]);
  assert_eq!(local["token"], token);
  assert!(before == files());
  app.quit()
}

#[test]
fn interrupt_a_drag_without_redirecting_the_pointer_or_resuming_another_subject() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("drag-interrupt")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let start = app.ready()?;
  let y = row_y(&app, "timeline-ruler")?;
  app.send(json!({"op":"start_trace","capacity":32}))?;
  app.send(json!({"op":"pointer_test","from":[541,y]}))?;
  let bookmark = app.ready()?;
  let log = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(log["issued"], 1);
  app.send(json!({"op":"mute","muted":true}))?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["playing"] == true && v["at"] != bookmark["at"])?;
  pointer(&app, "down", 452, y)?;
  let paused = app.ready()?;
  assert_eq!(paused["playing"], false);
  pointer(&app, "up", 541, 310.)?;
  let resumed = app.wait(|v| v["playing"] == true)?;
  let at =
    |v: &Value| -> Result<review_core::Time> { Ok(serde_json::from_value(v["at"].clone())?) };
  assert!(at(&resumed)? >= at(&bookmark)?);
  assert_ne!(resumed["clock_generation"], paused["clock_generation"]);
  pointer(&app, "down", 380, y)?;
  app.send(json!({"op":"pause"}))?;
  let interrupted = app.ready()?;
  pointer(&app, "up", 680, 310.)?;
  let end = app.ready()?;
  assert_eq!(end["playing"], false);
  assert_eq!(end["at"], interrupted["at"]);
  pointer(&app, "down", 380, y)?;
  app.send(seek(4, 1))?;
  pointer(&app, "up", 900, 310.)?;
  assert_eq!(app.ready()?["at"], seek(4, 1)["at"]);
  app.send(json!({"op":"inspect_input","id":"opening","at":{"ticks":0,"scale":1}}))?;
  app.ready()?;
  let source = row_y(&app, "source-scrubber")?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["playing"] == true)?;
  pointer(&app, "down", 455, source)?;
  pointer(&app, "move", 574, source)?;
  app.send(json!({"op":"select_source","id":null}))?;
  let away = app.ready()?;
  pointer(&app, "move", 672, 350.)?;
  pointer(&app, "up", 680, 350.)?;
  let back = app.ready()?;
  assert!(back["source"].is_null());
  assert_eq!(back["at"], away["at"]);
  assert_eq!(back["playing"], false);
  pointer(&app, "down", 460, y)?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  let scene = app.ready()?;
  pointer(&app, "up", 710, 300.)?;
  assert_eq!(app.ready()?["at"], scene["at"]);
  pointer(&app, "down", 560, 275.)?;
  app.send(json!({"op":"mode","mode":"camera"}))?;
  pointer(&app, "up", 785, 321.)?;
  let camera = app.ready()?;
  assert_eq!(camera["mode"], "camera");
  assert_eq!(camera["token"], start["token"]);
  app.quit()
}

#[test]
fn a_slow_scrub_shows_intermediate_pairs_and_discards_stale_coordinates() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("drag-slow")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.send(seek(7, 1))?;
  let parked = app.ready()?;
  let y = row_y(&app, "timeline-ruler")?;
  let image = app.readback("before")?;
  let hold = |blocked| app.send(json!({"op":"delay_video_test","blocked":blocked,"paused":true}));
  app.send(json!({"op":"start_trace","capacity":512}))?;
  hold(true)?;
  pointer(&app, "down", 880, y)?;
  let initial = app.view()?;
  assert_ne!(initial["at"], parked["at"]);
  for x in [840, 700, 630, 532, 470, 350, 300, 217, 237, 265, 302, 345] {
    pointer(&app, "move", x, y)?;
    let v = app.view()?;
    assert_eq!(v["shown_at"], parked["at"]);
    assert_eq!(v["shown_b_at"], v["shown_a_at"]);
    assert_eq!(v["trace"]["issued"], 1);
    assert_eq!(v["ready"], false);
  }
  let frozen = app.readback("awaiting")?;
  let pane =
    |photo: &image::RgbImage| image::imageops::crop_imm(photo, 275, 180, 820, 279).to_image();
  ensure!(pane(&image) == pane(&frozen), "old pair disappeared");
  let target = app.view()?;
  hold(false)?;
  let held = app.ready()?;
  assert_eq!(held["at"], target["at"]);
  assert_eq!(held["shown_at"], held["at"]);
  assert_eq!(held["shown_b_at"], held["shown_a_at"]);
  assert_eq!(held["trace"]["issued"], 2);
  let moving = app.readback("before-release")?;
  ensure!(pane(&image) != pane(&moving), "no motion until release");
  hold(true)?;
  pointer(&app, "move", 381, y)?;
  pointer(&app, "move", 420, y)?;
  pointer(&app, "up", 701, 296.)?;
  hold(false)?;
  let end = app.ready()?;
  let log = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(log["loading_paints"], json!({"primary":0,"reference":0}));
  assert_eq!(end["at"], end["shown_at"]);
  assert_eq!(end["shown_b_at"], end["shown_a_at"]);
  assert_eq!(end["token"], parked["token"]);
  assert!(end["reference_size"].is_object());
  assert_ne!(end["at"], target["at"]);
  for side in [false, true] {
    let mut slots = log["paints"]
      .as_array()
      .unwrap()
      .iter()
      .filter(|p| p["reference"] == side)
      .map(|p| p["visible"].clone())
      .collect::<Vec<_>>();
    slots.dedup();
    assert_eq!(
      slots,
      [
        parked["at"].clone(),
        initial["at"].clone(),
        held["at"].clone(),
        end["at"].clone()
      ]
    );
  }
  app.send(json!({"op":"pointer_test","from":[701,y]}))?;
  assert_eq!(app.ready()?["at"], end["at"]);
  app.quit()
}

#[test]
fn seek_two_clocks_of_one_recording_and_keep_a_single_complete_pair() -> Result<()> {
  let (_tmp, project, app) = fixture("pair-seek", 1400, 890)?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.ready()?;
  let run = || -> Result<Value> {
    app.send(json!({"op":"start_trace","capacity":512}))?;
    for ms in [2400, 2200, 1900, 1600, 1300, 900, 600, 330, 100] {
      app.send(seek(ms, 1000))?;
      let pair = app.ready()?;
      assert_eq!(pair["sides"], 2);
      assert_eq!(pair["shown_a_at"], pair["at"]);
      assert_eq!(pair["shown_b_at"], pair["at"]);
      assert!(pair["comparison_error"].is_null());
    }
    let trace = app.send(json!({"op":"finish_trace"}))?;
    assert_eq!(trace["loading_paints"], json!({"primary":0,"reference":0}));
    Ok(trace)
  };
  let parallel = |log: &Value| {
    log["renders"]
      .as_array()
      .unwrap()
      .iter()
      .filter(|r| r["inputs"]["preparation"]["adopted"] == 1)
      .count()
  };
  // One decoded frame supplies both versions when their clocks match.
  let same = run()?;
  assert_eq!(parallel(&same), 0);
  app.send(json!({"op":"compare","revision":null}))?;
  let before = app.ready()?;
  let time = review_core::Time::millis;
  let edit = app.send(json!({"op":"apply","token":before["token"],"edits":[
    {"op":"set_time_map","id":"opening","time_map":[
      {"at":time(0),"input":time(0)},{"at":time(2500),"input":time(1250)}
    ]}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let files = documents(&project)?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.ready()?;
  let different = run()?;
  ensure!(parallel(&different) > 0, "no independent seek adopted");
  for render in different["renders"].as_array().unwrap() {
    assert_eq!(render["failed"], false);
    assert_eq!(render["presentation"]["surfaces"], 2);
    assert!(render["inputs"]["cursors"].as_u64().unwrap() <= 4);
  }
  // Returning from a different view forces a regular redraw at exactly
  // the same time. Check the actual pixels of both panes together.
  app.send(seek(21, 10))?;
  let moved = app.capture("seek")?;
  app.send(json!({"op":"mode","mode":"canvas"}))?;
  app.ready()?;
  app.send(json!({"op":"mode","mode":"camera"}))?;
  let drawn = app.capture("redraw")?;
  ensure!(monitor_distance(&moved, &drawn) < 0.1);
  assert!(files == documents(&project)?);
  app.quit()
}
