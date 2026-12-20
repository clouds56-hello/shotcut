use super::*;
use review_agent::Session;

fn direct(session: &Session, request: Value) -> Result<Value> {
  let reply = session.respond(&serde_json::to_vec(&request)?);
  ensure!(reply.ok, "{request}: {:?}", reply.error);
  reply.data.context("missing response")
}

fn click(app: &Hidden, target: &str) -> Result<()> {
  let view = app
    .wait(|v| v["inspector_rows"]["links"][target].is_array() && v["changes"]["pending"] == false)
    .with_context(|| format!("Missing visible control {target}"))?;
  let center = &view["inspector_rows"]["links"][target];
  app.send(json!({"op":"pointer_test","from":center}))?;
  Ok(())
}

fn pane(image: &image::RgbImage, left: bool) -> image::RgbImage {
  image::imageops::crop_imm(image, if left { 274 } else { 704 }, 244, 393, 220).to_image()
}

#[test]
fn compare_resolve_and_undo_a_film_update_after_both_writers_advance() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("update")?;
  let project = dir.join("sample");
  review_demo::create_spatial(&project)?;
  let history = project.join("first-light.review");
  let active = project.join("take.changes");
  let other = project.join("lighting.changes");
  let files = || [&history, &active, &other].map(|path| fs::read(path).unwrap());
  let peer = Session {
    project: Some(history.clone()),
    working: Some(other.clone()),
    media_root: Some(project.clone()),
    ..Default::default()
  };
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  app.send(seek(4, 1))?;
  let initial = app.ready()?;
  let base = &initial["base"];
  let remote = direct(&peer, json!({"op":"checkout","revision":base}))?;
  let mut camera = app.send(json!({"op":"object","id":"passing"}))?["object"]["camera"].clone();
  camera["roll"] = json!(7.);
  let working = app.send(json!({"op":"apply","token":initial["token"],"edits":[
    {"op":"set_camera","id":"passing","camera":camera},
    {"op":"set_text","id":"letters","text":"WEST  15"}
  ]}))?;
  app.wait(|v| v["token"] == working["token"] && v["ready"] == true)?;
  camera["roll"] = json!(-7.);
  let edit = direct(
    &peer,
    json!({"op":"apply","token":remote["token"],"edits":[
      {"op":"set_camera","id":"passing","camera":camera},
      {"op":"reorder","id":"film","order":["follow","pull-back","wide"]},
      {"op":"set_post","id":"film","post":[{"kind":"exposure","stops":-0.8}]}
    ]}),
  )?;
  let publish = |token: &Value, message: &str| {
    direct(
      &peer,
      json!({"op":"publish","token":token,"branch":"main","message":message}),
    )
  };
  let head = publish(&edit["token"], "Open on the lift")?;
  let before = files();
  app.send(json!({"op":"history_panel","open":true}))?;
  app.wait(|v| v["revision_count"] == 4 && v["alternatives_pending"] == false)?;
  app.capture("behind")?;
  click(&app, "review-update")?;
  let proposed =
    app.wait(|v| v["changes"]["unresolved"] == 1 && v["sides"] == 2 && v["ready"] == true)?;
  assert_eq!(proposed["changes"]["target"]["head"], head["base"]);
  assert_eq!(proposed["changes"]["count"], 4);
  assert_eq!(proposed["reference"]["combined"], false);
  let frozen = app.capture("conflict")?;
  ensure!(pane(&frozen, true) != pane(&frozen, false));
  assert!(before == files());
  // The left hand branch moves, then the working file receives two edits.
  let extra = direct(
    &peer,
    json!({"op":"apply","token":head["token"],"edits":[
      {"op":"rename","id":"departure","name":"Going home"}
    ]}),
  )?;
  let newer = publish(&extra["token"], "Name the last shot")?;
  app.wait(|v| v["revision_count"] == 5 && v["changes"]["stale"].is_string())?;
  let one = app.send(json!({"op":"apply","token":working["token"],"edits":[
    {"op":"rename","id":"car","name":"Gondola"}
  ]}))?;
  let two = app.send(json!({"op":"apply","token":one["token"],"edits":[
    {"op":"set_post","id":"passing","post":[{"kind":"saturation","amount":0.03}]}
  ]}))?;
  let waiting = app.wait(|v| v["changes"]["waiting_generation"] == two["generation"])?;
  assert_eq!(waiting["token"], working["token"]);
  assert_eq!(app.send(json!({"op":"status"}))?, two);
  let stale = app.capture("stale")?;
  for left in [true, false] {
    assert!(pane(&stale, left) == pane(&frozen, left));
  }
  let address = json!({"object":"passing","part":"camera"});
  assert!(
    app
      .send(json!({"op":"resolve_update","at":address,"take":"working"}))
      .is_err()
  );
  let before = files();
  click(&app, "reload-update")?;
  let loaded =
    app.wait(|v| v["changes"]["target"]["head"] == newer["base"] && v["ready"] == true)?;
  assert_eq!(loaded["token"], two["token"]);
  assert_eq!(loaded["changes"]["unresolved"], 1);
  let again = app.capture("refreshed")?;
  ensure!(pane(&again, false) != pane(&frozen, false));
  click(&app, "first-change")?;
  app.wait(|v| v["changes"]["focus"] == address && v["changes"]["destinations"] == 1)?;
  app.capture("camera")?;
  click(&app, "first-destination")?;
  let parked = app.ready()?;
  assert_eq!(parked["at"], initial["at"]);
  assert_eq!(parked["placement"], "follow");
  click(&app, "working-choice")?;
  app.wait(|v| v["changes"]["combined"] == true && v["ready"] == true)?;
  app.capture("resolved")?;
  click(&app, "continue-update")?;
  let combined = app.capture("combined")?;
  ensure!(pane(&combined, true) != pane(&again, true));
  assert!(pane(&combined, false) == pane(&again, false));
  click(&app, "show-published")?;
  let published = app.capture("published")?;
  assert!(pane(&published, true) == pane(&again, true));
  click(&app, "show-combined")?;
  app.ready()?;
  assert!(before == files(), "review wrote an edit");
  click(&app, "apply-update")?;
  let updated = app.wait(|v| {
    v["base"] == newer["base"] && v["changes"]["target"].is_null() && v["ready"] == true
  })?;
  assert_eq!(updated["dirty"], true);
  assert_eq!(updated["placement"], "follow");
  assert_eq!(updated["local"], initial["local"]);
  assert_eq!(updated["at"], json!({"ticks":1,"scale":1}));
  assert_eq!(updated["sides"], 1);
  assert!(before[0] == files()[0] && before[2] == files()[2]);
  app.capture("applied")?;
  let log = app.send(json!({"op":"events","after":two["generation"]}))?;
  assert_eq!(log[0]["action"], "rebase");
  assert_eq!(log[0]["actor"], "human");
  let result = app.send(json!({"op":"object","id":"passing"}))?;
  assert_eq!(result["object"]["camera"]["roll"], 7.);
  assert_eq!(result["object"]["post"][0]["amount"], 0.03);
  click(&app, "history-undo")?;
  let undone = app.wait(|v| v["base"] == *base && v["ready"] == true)?;
  assert_eq!(undone["at"], initial["at"]);
  click(&app, "history-redo")?;
  let redone = app.wait(|v| v["base"] == newer["base"] && v["ready"] == true)?;
  assert_eq!(redone["at"], updated["at"]);
  let saved = files();
  app.send(json!({"op":"compare_base"}))?;
  app.wait(|v| v["changes"]["count"] == 4 && v["ready"] == true)?;
  app.capture("against-base")?;
  app.send(json!({"op":"inspect_change","at":{"object":"letters","part":"title_text"}}))?;
  app.wait(|v| v["changes"]["destinations"] == 3)?;
  app.capture("sign-uses")?;
  app.send(json!({"op":"key_test","key":"escape"}))?;
  assert_eq!(app.ready()?["sides"], 1);
  assert!(saved == files());
  app.quit()
}
