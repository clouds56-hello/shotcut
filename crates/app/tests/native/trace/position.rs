//! Inspect the retained frame while the new clock is deliberately blocked.
use super::*;

pub(super) fn hold(app: &Hidden, blocked: bool) -> Result<()> {
  app.send(json!({"op":"delay_video_test","blocked":blocked,"paused":true}))?;
  Ok(())
}

#[test]
fn a_jump_keeps_the_old_pair_on_its_own_clock_until_both_sides_arrive() -> Result<()> {
  let (_tmp, project, app) = fixture("jump", 1400, 890)?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(seek(40, 24))?;
  let old = app.ready()?;
  let files = documents(&project)?;
  let pane =
    |photo: &image::RgbImage| image::imageops::crop_imm(photo, 275, 180, 820, 279).to_image();
  let original = pane(&app.readback("original")?);
  app.send(json!({"op":"start_trace","capacity":512}))?;
  hold(&app, true)?;
  app.send(seek(80, 24))?;
  let waiting = app.view()?;
  assert_eq!(waiting["ready"], false);
  assert_eq!(waiting["at"], seek(10, 3)["at"]);
  assert_eq!(waiting["shown_at"], old["at"]);
  assert_eq!(waiting["shown_a_at"], old["at"]);
  assert_eq!(waiting["shown_b_at"], old["at"]);
  assert_eq!(waiting["shown_observer"], old["shown_observer"]);
  assert_eq!(waiting["presented"], old["presented"]);
  ensure!(
    original == pane(&app.readback("pending")?),
    "old picture or guides changed"
  );
  // The new placement is already selected. Do not pin the old image to it.
  app.send(json!({"op":"key_test","key":"c"}))?;
  let comments = app.view()?["discussion"].clone();
  assert_eq!(comments["draft"], false);
  assert_eq!(
    comments["error"],
    "Wait for a picture in the working monitor"
  );
  hold(&app, false)?;
  let current = app.ready()?;
  assert_eq!(current["at"], waiting["at"]);
  for field in ["shown_a_at", "shown_b_at", "shown_at"] {
    assert_eq!(current[field], current["at"]);
  }
  app.click_control("close-comments")?;
  ensure!(
    original != pane(&app.readback("settled")?),
    "no replacement"
  );
  hold(&app, true)?;
  app.send(seek(6, 1))?;
  app.send(json!({"op":"select_shot","placement":"valley"}))?;
  let requested = app.view()?;
  assert_ne!(requested["at"], current["at"]);
  assert_eq!(requested["shown_at"], current["at"]);
  assert_eq!(requested["ready"], false);
  hold(&app, false)?;
  let settled = app.ready()?;
  assert_eq!(settled["placement"], "valley");
  assert_eq!(settled["shown_at"], requested["at"]);
  assert_eq!(settled["token"], old["token"]);
  let trace = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(trace["loading_paints"], json!({"primary":0,"reference":0}));
  for side in [false, true] {
    let paints = trace["paints"].as_array().unwrap();
    assert!(paints.iter().any(|p| p["reference"] == side
      && p["visible"] == old["at"]
      && p["target"] == waiting["at"]));
    assert!(!paints.iter().any(|p| p["visible"] == seek(6, 1)["at"]));
  }
  // A retained Scene pair does not qualify as a camera view.
  hold(&app, true)?;
  app.send(seek(1, 1))?;
  let switched = app.send(json!({"op":"mode","mode":"camera"}))?;
  assert!(switched["shown_at"].is_null());
  assert!(switched["monitor_size"].is_null());
  assert!(switched["reference_size"].is_null());
  hold(&app, false)?;
  assert_eq!(app.ready()?["mode"], "camera");
  assert_eq!(files, documents(&project)?);
  app.quit()
}

#[test]
fn queued_source_steps_wait_for_real_neighbors_without_blanking_the_monitor() -> Result<()> {
  let (_tmp, project, app) = fixture("steps", 1400, 890)?;
  let files = documents(&project)?;
  app.send(json!({"op":"select_source","id":"ridge"}))?;
  app.send(seek(1, 1))?;
  let old = app.ready()?;
  let clock = &old["inspector_rows"]["links"]["monitor-time"];
  let x = clock[0].as_f64().context("clock x")? as u32;
  let y = clock[1].as_f64().context("clock y")? as u32;
  let stamp =
    |photo: &image::RgbImage| image::imageops::crop_imm(photo, x - 34, y - 10, 68, 20).to_image();
  let before = stamp(&app.readback("first")?);
  app.send(json!({"op":"start_trace","capacity":512}))?;
  hold(&app, true)?;
  for key in ["right", "right", "right", "left"] {
    app.send(json!({"op":"key_test","key":key}))?;
  }
  let queued = app.view()?;
  assert_eq!(queued["pending_steps"], 1);
  assert_eq!(queued["at"], seek(25, 24)["at"]);
  assert_eq!(queued["shown_at"], old["at"]);
  assert!(queued["sample_at"].is_null());
  assert!(queued["monitor_size"].is_object());
  assert_eq!(queued["ready"], false);
  ensure!(
    before == stamp(&app.readback("kept")?),
    "counter advanced before picture"
  );
  hold(&app, false)?;
  let forward = app.ready()?;
  assert_eq!(forward["pending_steps"], 0);
  assert_eq!(forward["at"], seek(13, 12)["at"]);
  assert_eq!(forward["sample_at"], forward["at"]);
  assert_eq!(forward["shown_b_at"], forward["at"]);
  ensure!(
    before != stamp(&app.readback("next")?),
    "counter did not follow picture"
  );
  for _ in 0..2 {
    app.send(json!({"op":"step","forward":false}))?;
  }
  let back = app.ready()?;
  assert_eq!(back["shown_at"], old["at"]);
  assert_eq!(back["sample_at"], old["sample_at"]);
  assert_eq!(back["sequence_at"], old["sequence_at"]);
  let log = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(log["loading_paints"], json!({"primary":0,"reference":0}));
  assert_eq!(log["issued"], 4);
  hold(&app, true)?;
  app.send(json!({"op":"step","forward":true}))?;
  app.send(json!({"op":"step","forward":true}))?;
  let switched = app.send(json!({"op":"select_source","id":"summit"}))?;
  assert_eq!(switched["pending_steps"], 0);
  assert!(switched["shown_at"].is_null());
  assert!(switched["monitor_size"].is_null());
  hold(&app, false)?;
  assert_eq!(app.ready()?["source"], "summit");
  assert_eq!(files, documents(&project)?);
  app.quit()
}

#[test]
fn follow_the_picture_in_the_monitor_while_a_different_time_is_pending() -> Result<()> {
  let (_tmp, project, app) = fixture("jump-links", 1400, 890)?;
  let files = documents(&project)?;
  app.send(json!({"op":"inspect_input","id":"summit","at":seek(1,1)["at"]}))?;
  assert_eq!(app.ready()?["at"], seek(1, 1)["at"]);
  hold(&app, true)?;
  app.send(seek(2, 1))?;
  let pending = app.view()?;
  assert_eq!(pending["shown_at"], seek(1, 1)["at"]);
  assert_eq!(pending["at"], seek(2, 1)["at"]);
  app.readback("clip")?;
  app.press_control("clip-original")?;
  hold(&app, false)?;
  let film = app.ready()?;
  assert_eq!(film["source"], "ridge");
  assert_eq!(film["shown_at"], seek(5, 4)["at"]);
  hold(&app, true)?;
  app.send(seek(1, 2))?;
  let pending = app.view()?;
  assert_eq!(pending["at"], seek(1, 2)["at"]);
  assert_eq!(pending["shown_at"], film["at"]);
  app.readback("match")?;
  app.press_control("occurrence-0")?;
  hold(&app, false)?;
  let sequence = app.ready()?;
  assert!(sequence["source"].is_null());
  assert_eq!(sequence["at"], seek(1, 1)["at"]);
  assert_eq!(sequence["shown_at"], sequence["at"]);
  assert_eq!(files, documents(&project)?);
  app.quit()
}

#[test]
fn step_across_variable_rate_holds_in_both_directions() -> Result<()> {
  let (_tmp, project, app) = fixture("held-neighbors", 1200, 810)?;
  let generated = Command::new("ffmpeg")
    .args([
      "-nostdin",
      "-v",
      "error",
      "-f",
      "lavfi",
      "-i",
      "testsrc2=size=320x180:rate=25:duration=3",
      "-vf",
      "select='eq(n,0)+eq(n,4)+eq(n,36)+eq(n,37)+eq(n,50)+eq(n,70)'",
      "-fps_mode",
      "vfr",
      "-c:v",
      "libx264",
      "-threads",
      "2",
      "-bf",
      "2",
      "-pix_fmt",
      "yuv420p",
    ])
    .arg(project.join("variable.mp4"))
    .status()?;
  ensure!(
    generated.success(),
    "generate the temporary variable rate recording"
  );
  let first = app.ready()?;
  let imported = app.send(json!({"op":"import","token":first["token"],
    "items":[{"path":"variable.mp4","id":"variable","name":"Held takes"}]
  }))?;
  app.wait(|v| v["token"] == imported["token"])?;
  app.send(json!({"op":"select_source","id":"variable"}))?;
  app.send(seek(1, 1))?;
  let files = documents(&project)?;
  let start = app.ready()?;
  let at = |ms| json!(review_core::Time::millis(ms));
  assert_eq!(start["at"], at(1000));
  assert_eq!(start["sample_at"], at(160));
  app.send(json!({"op":"start_trace","capacity":512}))?;
  // Key repeat before the first frame arrives. Each step needs the
  // previous result to learn its neighbor on the presentation clock.
  hold(&app, true)?;
  for _ in 0..3 {
    app.send(json!({"op":"step","forward":true}))?;
  }
  let held = app.view()?;
  assert_eq!(held["at"], at(1440));
  assert_eq!(held["shown_at"], at(1000));
  assert_eq!(held["pending_steps"], 2);
  assert!(held["sample_at"].is_null());
  hold(&app, false)?;
  let end = app.ready()?;
  assert_eq!(end["at"], at(2000));
  assert_eq!(end["sample_at"], at(2000));
  for expected in [1480, 1440, 160, 0] {
    app.send(json!({"op":"step","forward":false}))?;
    let step = app.ready()?;
    assert_eq!(step["sample_at"], at(expected));
    assert_eq!(step["shown_b_at"], at(expected));
  }
  let trace = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(trace["loading_paints"], json!({"primary":0,"reference":0}));
  assert_eq!(trace["issued"], 7);
  assert_eq!(files, documents(&project)?);
  app.quit()
}
