//! One client reviews a frame while a separate writer edits the cut.
use super::*;
use review_store::{Actor, WorkingCopy};

fn edit(app: &Hidden, work: &WorkingCopy, change: Value) -> Result<Value> {
  let written = work.apply(
    work.status()?.token,
    Actor::Agent,
    &[serde_json::from_value(change)?],
  )?;
  app.wait(|v| v["token"] == json!(written.status.token))
}

fn hold(app: &Hidden, blocked: bool) -> Result<()> {
  app.send(json!({"op":"delay_video_test","blocked":blocked,"paused":true}))?;
  Ok(())
}

fn mark_pair(app: &Hidden) -> Result<Value> {
  app.ready()?;
  app.send(seek(5, 1))?;
  app.send(json!({"op":"compare_base"}))?;
  app.wait(|v| v["ready"] == true && v["sides"] == 2)?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  super::monitor::mark(app, "cabin", [0.55, 0.4])?;
  app.wait(|v| settled(v) && v["motion_trails"]["a"]["exact"]["at"] == v["shown_at"])
}

fn camera(y: f64) -> Value {
  json!({"op":"set_camera","id":"wide","camera":{"y":y,"projection":{"kind":"perspective","distance":3600}}})
}
fn next_camera() -> Value {
  json!({"op":"set_camera","id":"detail","camera":{"zoom":2.0,"projection":{"kind":"perspective","distance":3600}}})
}

fn same_frame(shown: &Value, old: &Value) {
  for field in [
    "mode",
    "placement",
    "at",
    "shown_at",
    "shown_a_at",
    "shown_b_at",
    "shown_observer",
    "shown_motion_point",
    "shown_optics",
    "point_follow",
    "point_sampling",
    "shown_layer_depth",
    "motion_trails",
    "monitor_zoom",
    "clock_generation",
    "presented",
  ] {
    assert_eq!(shown[field], old[field], "unexpected change to {field}");
  }
}

#[test]
fn keep_the_pair_through_unrelated_edits_and_swap_a_new_lens_once() -> Result<()> {
  let (_dir, project, app) = fixture("live-lens", 860, 560)?;
  let work = WorkingCopy::open(project.join("take.changes"))?;
  let bytes = documents(&project)?;
  mark_pair(&app)?;
  for key in ["1", "g", "f"] {
    app.send(json!({"op":"key_test","key":key}))?;
  }
  let before = app.ready()?;
  assert!(before["point_follow"]["a"].is_array());
  assert!(before["shown_motion_point"]["b"].is_object());
  let original = app.capture("original")?;
  hold(&app, true)?;
  let rename = edit(
    &app,
    &work,
    json!({"op":"rename","id":"wide","name":"Look to the right"}),
  )?;
  let other = edit(&app, &work, next_camera())?;
  for unchanged in [&rename, &other] {
    same_frame(unchanged, &before);
    assert_eq!(unchanged["ready"], true);
    assert!(unchanged["held_token"].is_null());
  }
  let current = edit(&app, &work, camera(72.))?;
  assert_eq!(current["held_token"], other["token"]);
  assert_eq!(current["ready"], false);
  same_frame(&current, &before);
  let held = app.readback("held")?;
  let crop = |v: &image::RgbImage| image::imageops::crop_imm(v, 196, 125, 430, 92).to_image();
  assert!(
    crop(&original) == crop(&held),
    "the visible pair changed during a held update"
  );
  let newer = edit(&app, &work, camera(48.))?;
  assert_eq!(newer["held_token"], other["token"]);
  same_frame(&newer, &before);
  hold(&app, false)?;
  let done = app.ready()?;
  assert!(done["held_token"].is_null());
  assert_eq!(done["shown_optics"]["b"][0]["camera"]["y"], 48.);
  assert_eq!(done["point_follow"]["a"], before["point_follow"]["a"]);
  assert_ne!(done["point_follow"]["b"], before["point_follow"]["b"]);
  assert_eq!(
    done["point_follow"]["b"],
    done["shown_motion_point"]["b"]["image"]
  );
  assert_eq!(
    done["presented"].as_u64(),
    before["presented"].as_u64().map(|n| n + 1)
  );
  app.capture("arrived")?;
  hold(&app, true)?;
  let undo = work.undo(work.status()?.token, Actor::Agent)?;
  let previous = app.wait(|v| v["token"] == json!(undo.status.token))?;
  same_frame(&previous, &done);
  assert_eq!(previous["held_token"], done["token"]);
  hold(&app, false)?;
  let restored = app.ready()?;
  assert_eq!(restored["shown_optics"]["b"][0]["camera"]["y"], 72.);
  assert_eq!(
    restored["shown_motion_point"]["a"],
    before["shown_motion_point"]["a"]
  );
  assert_eq!(documents(&project)?[0], bytes[0]);
  assert_eq!(work.status()?, undo.status);
  app.quit()
}

#[test]
fn keep_scene_measurements_until_their_layer_moves_and_drop_a_replaced_input() -> Result<()> {
  let (_dir, project, app) = fixture("live-stage", 1400, 850)?;
  let work = WorkingCopy::open(project.join("take.changes"))?;
  mark_pair(&app)?;
  let before = app.ready()?;
  let original = app.capture("before")?;
  let mut stage = app.send(json!({"op":"object","id":"crossing"}))?["object"].take();
  // The animation supplies the final X position. Shift its keys to
  // exercise a change through the shared input, scene and both shots.
  let mut ride = app.send(json!({"op":"object","id":"ride"}))?["object"].take();
  let motion = ride["channels"]
    .as_array_mut()
    .context("channels")?
    .iter_mut()
    .find(|c| c["property"] == "x")
    .context("travel")?;
  for key in motion["keys"].as_array_mut().context("keys")? {
    key["value"] = json!(key["value"].as_f64().context("position")? + 54.);
  }
  hold(&app, true)?;
  let other = edit(&app, &work, next_camera())?;
  same_frame(&other, &before);
  assert_eq!(other["ready"], true);
  let adjusting = edit(
    &app,
    &work,
    json!({"op":"replace","id":"ride","object":ride}),
  )?;
  assert_eq!(adjusting["held_token"], other["token"]);
  same_frame(&adjusting, &other);
  app.send(json!({"op":"pointer_test","from":[880,260],"alt":true}))?;
  let clicked = app.view()?;
  assert_eq!(clicked["layer_pick_pending"], false);
  assert_eq!(
    clicked["motion_trails"]["point"],
    before["motion_trails"]["point"]
  );
  let held = app.readback("held")?;
  let crop = |v: &image::RgbImage| image::imageops::crop_imm(v, 274, 132, 800, 337).to_image();
  assert!(
    crop(&held) == crop(&original),
    "a mark, path or layer moved ahead of its surface"
  );
  hold(&app, false)?;
  let first = app.wait(|v| v["held_token"].is_null())?;
  assert!(
    settled(&first),
    "a new frame arrived before its projected path"
  );
  let moved = app.ready()?;
  assert_eq!(
    moved["presented"].as_u64(),
    before["presented"].as_u64().map(|n| n + 1)
  );
  assert!(moved["held_token"].is_null());
  assert_eq!(moved["motion_trails"]["a"], before["motion_trails"]["a"]);
  let world = |v: &Value| {
    v["motion_trails"]["b"]["exact"]["point"]["world"][0]
      .as_f64()
      .context("world X")
  };
  assert!((world(&moved)? - world(&before)? - 54.).abs() < 1e-5);
  app.capture("moved")?;
  hold(&app, true)?;
  let pending = edit(&app, &work, camera(-35.))?;
  assert_eq!(pending["held_token"], moved["token"]);
  let cabin = stage["layers"]
    .as_array_mut()
    .context("layers")?
    .iter_mut()
    .find(|l| l["id"] == "cabin")
    .context("marked layer")?;
  cabin["source"] = json!("sky");
  let replaced = edit(
    &app,
    &work,
    json!({"op":"replace","id":"crossing","object":stage}),
  )?;
  assert!(replaced["held_token"].is_null());
  hold(&app, false)?;
  let current = app.ready()?;
  assert!(current["motion_trails"]["point"].is_null() && current["point_follow"].is_null());
  assert_eq!(current["token"], replaced["token"]);
  app.capture("replacement")?;
  app.quit()
}

#[test]
fn refresh_both_contributors_even_when_the_inspector_stays_on_the_incoming_shot() -> Result<()> {
  let (_dir, project, app) = fixture("live-wipe", 1400, 803)?;
  let work = WorkingCopy::open(project.join("take.changes"))?;
  let edited = app.send(crate::transitions::overlap(&app.ready()?["token"]))?;
  app.wait(|v| v["token"] == edited["token"])?;
  app.send(seek(19, 4))?;
  let pair = app.ready()?;
  assert_eq!(pair["shown_transition"]["b"]["from"], "valley");
  assert_eq!(pair["placement"], "passengers");
  hold(&app, true)?;
  let held = edit(&app, &work, camera(55.))?;
  assert_eq!(held["held_token"], pair["token"]);
  assert_eq!(held["shown_transition"], pair["shown_transition"]);
  same_frame(&held, &pair);
  app.readback("outgoing-held")?;
  hold(&app, false)?;
  let after = app.ready()?;
  assert_eq!(after["shown_optics"]["b"][0]["camera"]["y"], 55.);
  assert_eq!(after["shown_optics"]["b"][1], pair["shown_optics"]["b"][1]);
  hold(&app, true)?;
  let pending = edit(&app, &work, next_camera())?;
  assert_eq!(pending["held_token"], after["token"]);
  same_frame(&pending, &after);
  app.send(json!({"op":"select_source","id":"sky"}))?;
  let source = app.ready()?;
  assert_eq!(source["source"], "sky");
  assert!(source["held_token"].is_null() && source["shown_transition"]["b"].is_null());
  assert_eq!(source["token"], pending["token"]);
  hold(&app, false)?;
  app.quit()
}

#[test]
fn keep_a_marked_source_through_a_save_and_a_delayed_resolution_change() -> Result<()> {
  let (_dir, project, app) = fixture("live-source", 1220, 783)?;
  let work = WorkingCopy::open(project.join("take.changes"))?;
  let history = review_store::History::open(project.join("first-light.review"))?;
  app.ready()?;
  app.send(json!({"op":"select_source","id":"wide","at":{"ticks":2,"scale":1}}))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  super::monitor::mark(&app, "cabin", [0.55, 0.4])?;
  app.send(json!({"op":"mode","mode":"camera"}))?;
  app.send(json!({"op":"guides","visible":true}))?;
  app.send(json!({"op":"follow_point","enabled":true}))?;
  app.send(json!({"op":"preview_quality","quality":"compact"}))?;
  let start = app.ready()?;
  assert!(start["point_sampling"]["b"].is_object());
  let route = &start["source_context"];
  assert_eq!(route["target"]["placement"], "valley");
  assert_eq!(route["target"]["at"], json!({"ticks":9,"scale":2}));
  hold(&app, true)?;
  app.send(json!({"op":"preview_quality","quality":"full_hd"}))?;
  let low = app.view()?;
  assert_eq!(low["ready"], false);
  assert!(low["held_token"].is_null());
  assert_eq!(&low["source_context"], route);
  same_frame(&low, &start);
  hold(&app, false)?;
  let high = app.ready()?;
  assert_ne!(high["point_sampling"], low["point_sampling"]);
  hold(&app, true)?;
  let held = edit(&app, &work, camera(43.))?;
  same_frame(&held, &high);
  assert_eq!(held["held_token"], high["token"]);
  assert!(held["source_context"].is_null());
  let saved = work.publish(
    work.status()?.token,
    &history,
    &"main".parse().unwrap(),
    Actor::Agent,
    "Adjust a camera",
  )?;
  let waiting = app.wait(|v| v["token"] == json!(saved.status.token))?;
  same_frame(&waiting, &high);
  assert_eq!(waiting["held_token"], high["token"]);
  assert!(waiting["source_context"].is_null());
  hold(&app, false)?;
  let result = app.ready()?;
  assert_eq!(result["source"], "wide");
  assert_eq!(&result["source_context"], route);
  assert_eq!(result["dirty"], false);
  assert_eq!(result["shown_optics"]["b"][0]["camera"]["y"], 43.);
  assert!(result["held_token"].is_null());
  assert_eq!(
    result["point_follow"]["b"],
    result["shown_motion_point"]["b"]["image"]
  );
  assert_eq!(work.status()?, saved.status);
  app.quit()
}

#[test]
fn carry_the_framed_point_through_a_source_lens_change_and_an_undo() -> Result<()> {
  let (_dir, project, app) = fixture("live-framed", 860, 580)?;
  let work = WorkingCopy::open(project.join("take.changes"))?;
  app.ready()?;
  app.send(json!({"op":"select_source","id":"wide","at":{"ticks":2,"scale":1}}))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  super::monitor::mark(&app, "cabin", [0.55, 0.4])?;
  app.send(json!({"op":"frame_layer","enabled":true}))?;
  app.wait(settled)?;
  let before = app.ready()?;
  assert_eq!(before["frame_layer"], true);
  assert!(before["motion_trails"]["b"]["exact"].is_object());
  let original = app.capture("before")?;
  hold(&app, true)?;
  let updating = edit(&app, &work, camera(45.))?;
  same_frame(&updating, &before);
  assert_eq!(updating["held_token"], before["token"]);
  hold(&app, false)?;
  let first = app.wait(|v| v["held_token"].is_null())?;
  assert!(settled(&first));
  let next = app.ready()?;
  assert_eq!(
    next["presented"].as_u64(),
    before["presented"].as_u64().map(|n| n + 1)
  );
  assert_eq!(next["motion_trails"]["b"]["exact"]["camera"]["y"], 45.);
  assert_eq!(
    next["motion_trails"]["b"]["exact"]["camera"],
    next["shown_optics"]["b"][0]["camera"]
  );
  assert_eq!(next["frame_layer"], true);
  let undo = work.undo(work.status()?.token, Actor::Agent)?;
  let again = app.wait(|v| v["token"] == json!(undo.status.token) && v["held_token"].is_null())?;
  assert!(settled(&again));
  assert_eq!(
    again["presented"].as_u64(),
    before["presented"].as_u64().map(|n| n + 2)
  );
  assert_eq!(again["motion_trails"], before["motion_trails"]);
  let restored = app.capture("restored")?;
  let crop = |v: &image::RgbImage| image::imageops::crop_imm(v, 204, 133, 409, 109).to_image();
  assert!(crop(&restored) == crop(&original));
  assert_eq!(undo.status, work.status()?);
  app.quit()
}
