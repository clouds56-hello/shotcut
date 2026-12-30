use super::*;
use review_agent::Session;
use review_store::{History, WorkingCopy};

fn direct(session: &Session, request: Value) -> Result<Value> {
  let response = session.respond(&serde_json::to_vec(&request)?);
  ensure!(response.ok, "{request}: {:?}", response.error);
  response.data.context("empty agent response")
}

fn camera(token: &Value, zoom: f64) -> Value {
  json!({"op":"apply","token":token,"edits":[{"op":"set_camera","id":"detail","camera":{"zoom":zoom}}]})
}

#[test]
fn compare_independent_working_files_and_publish_each_cut() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = fixture_path(&tmp)?;
  let out = capture_directory("alternatives")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let history = project.join("first-light.review");
  let active = project.join("take.changes");
  let other = project.join("panorama.changes");
  let base = WorkingCopy::open(&active)?.status()?.base;
  let session = Session {
    project: Some(history.clone()),
    working: Some(other.clone()),
    media_root: Some(project.clone()),
    output: None,
    ..Default::default()
  };
  let start = direct(&session, json!({"op":"checkout","revision":base}))?;
  let a = direct(
    &session,
    json!({"op":"apply","token":start["token"],"edits":[
      {"op":"reorder","id":"film","order":["passengers","dawn","valley"]},
      {"op":"set_camera","id":"detail","camera":{"zoom":1.05}}
    ]}),
  )?;
  let foreign = History::create(project.join("foreign.review"))?;
  foreign.checkout(
    foreign.head(&"main".parse().unwrap())?,
    project.join("unrelated.changes"),
  )?;
  fs::write(project.join("invalid.changes"), b"no project")?;
  #[cfg(unix)]
  std::os::unix::fs::symlink(&other, project.join("alias.changes"))?;
  #[cfg(windows)]
  std::os::windows::fs::symlink_file(&other, project.join("alias.changes"))?;

  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let initial = app.ready()?;
  let b = app.send(camera(&initial["token"], 2.25))?;
  app.wait(|v| v["token"] == b["token"])?;
  app.send(seek(7, 1))?;
  let parked = app.ready()?;
  let bytes = || -> Result<_> { Ok((fs::read(&history)?, fs::read(&active)?, fs::read(&other)?)) };
  let before = bytes()?;
  app.send(json!({"op":"history_panel","open":true}))?;
  let list = app.wait(|v| v["alternatives_pending"] == false)?;
  assert_eq!(list["alternatives"].as_array().unwrap().len(), 1);
  assert_eq!(list["alternatives"][0]["status"], a);
  app.capture("working-files")?;
  app.send(json!({"op":"pointer_test","from":[1240,236]}))?;
  // Park the pointer on the heading so a delayed tooltip cannot cover B.
  app.send(json!({"op":"pointer_test","from":[1215,115]}))?;
  let pair = app.wait(|v| v["sides"] == 2 && v["ready"] == true)?;
  assert_eq!(pair["reference"]["status"], a);
  assert_eq!(pair["working_id"], b["id"]);
  assert_eq!(pair["at"], parked["at"]);
  assert!(pair["compare"].is_null());
  let pane =
    |image: &image::RgbImage, x| image::imageops::crop_imm(image, x, 245, 393, 220).to_image();
  let first = app.capture("compare-files")?;
  let left = pane(&first, 275);
  let right = pane(&first, 700);
  ensure!(
    red_pixels(&left) > 80 && red_pixels(&right) > red_pixels(&left) * 2,
    "expected two views of the same placement, {} and {} red pixels",
    red_pixels(&left),
    red_pixels(&right)
  );
  ensure!(bytes()? == before, "review wrote a document");

  // The snapshot on A must remain pinned as both authors make new edits.
  let next_a = direct(&session, camera(&a["token"], 1.85))?;
  let next_b = app.send(camera(&b["token"], 1.37))?;
  let next = app.wait(|v| v["token"] == next_b["token"] && v["ready"] == true)?;
  assert_eq!(next["reference"]["status"], a);
  assert_eq!(next["at"], parked["at"]);
  let updated = app.capture("pinned-a")?;
  assert!(left == pane(&updated, 275));
  assert!(right != pane(&updated, 700));
  assert_eq!(app.send(json!({"op":"status"}))?, next_b);
  assert_eq!(direct(&session, json!({"op":"status"}))?, next_a);
  let stable = bytes()?;
  app.send(json!({"op":"compare_working","token":a["token"]}))?;
  let stale = app.wait(|v| v["alternatives_pending"] == false)?;
  assert!(
    stale["alternatives_error"]
      .as_str()
      .unwrap()
      .contains("changed")
  );
  assert_eq!(stale["reference"]["status"], a);
  app.send(json!({"op":"refresh_alternatives"}))?;
  let list = app.wait(|v| v["alternatives_pending"] == false)?;
  assert_eq!(list["alternatives"][0]["status"], next_a);
  assert_eq!(list["reference"]["status"], a);
  app.send(json!({"op":"compare_working","token":next_a["token"]}))?;
  app.wait(|v| v["reference"]["status"] == next_a && v["ready"] == true)?;
  let refreshed = app.capture("updated-a")?;
  assert!(left != pane(&refreshed, 275));
  assert!(pane(&updated, 700) == pane(&refreshed, 700));
  app.send(json!({"op":"compare","revision":base}))?;
  let saved = app.ready()?;
  assert_eq!(saved["reference"]["kind"], "revision");
  assert_eq!(saved["compare"], json!(base));
  assert_eq!(saved["at"], parked["at"]);
  app.send(json!({"op":"key_test","key":"escape"}))?;
  assert_eq!(app.ready()?["sides"], 1);
  ensure!(bytes()? == stable, "comparison modified a file");

  // Publishing the live edit must leave the other author's work recoverable.
  let published = app.send(
    json!({"op":"publish","token":next_b["token"],"branch":"main","message":"Track the lift"}),
  )?;
  app.wait(|v| v["token"] == published["token"] && v["revision_count"] == 4)?;
  let mut release = json!({"op":"publish","token":next_a["token"],"branch":"main","message":"Show the passengers first"});
  let conflict = session.respond(&serde_json::to_vec(&release)?);
  assert_eq!(conflict.error.unwrap()["code"], "branch_moved");
  assert!(fs::read(&other)? == stable.2);
  direct(
    &session,
    json!({"op":"branch","name":"panorama","revision":base}),
  )?;
  release["branch"] = "panorama".into();
  let alternative = direct(&session, release)?;
  let final_state = app.wait(|v| v["revision_count"] == 5 && v["branch_count"] == 2)?;
  assert_eq!(final_state["token"], published["token"]);
  assert_eq!(final_state["at"], parked["at"]);
  app.send(json!({"op":"compare","revision":alternative["base"]}))?;
  let replay = app.capture("replayed-branches")?;
  for x in [275, 700] {
    assert!(
      pane(&replay, x) == pane(&refreshed, x),
      "published pixels changed at {x}"
    );
  }
  app.quit()
}
