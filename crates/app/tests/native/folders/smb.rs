//! Check local entry and direct host grants using only our loopback fixture.
use super::*;
use crate::smb_fixture as fixture;
use review_agent::Session;

#[test]
#[ignore = "requires an existing loopback SMB share on the local fixture drive"]
fn type_a_network_folder_review_then_reconnect_without_exposing_the_address() -> Result<()> {
  let base =
    std::env::var_os("CLIP_REVIEW_SMB_FIXTURES").context("Set CLIP_REVIEW_SMB_FIXTURES")?;
  let temp = tempfile::tempdir_in(base)?;
  let dir = fixture_path(&temp)?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let before = documents(&project)?;
  let original = dir.join("雪 #1");
  let moved = dir.join("雪 #2");
  fs::create_dir(&original)?;
  image::RgbImage::from_pixel(112, 72, image::Rgb([225u8, 41, 45]))
    .save(original.join("print.jpg"))?;
  let out = capture_directory("network-entry")?;
  let app = Hidden::open(&dir, &project, 1070, 730, &out)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let enter = |path: &Path| -> Result<Value> {
    app.send(json!({"op":"text_test","text":path}))?;
    let v = app.view()?;
    ensure!(v["folder_panel"]["progress"].is_null() && v["folder_panel"]["check"].is_null());
    ensure!(!v.to_string().contains("localhost"));
    Ok(v)
  };
  let token = app.send(json!({"op":"media_panel","open":true}))?["token"].clone();
  app.wait(|v| v["media_files"]["checked"] == true)?;
  let start = app.click_control("folder-panel")?;
  let generation = &start["folder_panel"]["generation"];
  app.capture("folders")?;
  app.click_control("smb-folder")?;
  app.capture("empty-address")?;
  let uri = fixture::loopback(&original, true)?;
  enter(&uri)?;
  key("escape")?;
  let closed = app.wait(|v| v["inspector_rows"]["links"]["smb-folder"].is_array())?;
  assert_eq!(&closed["folder_panel"]["generation"], generation);
  assert!(documents(&project)? == before);
  app.click_control("smb-folder")?;
  for address in [
    "smb://user:private-value@localhost/share",
    "smb://outside/denied",
    r"\\localhost\D$\elsewhere",
  ] {
    enter(Path::new(address))?;
    key("enter")?;
    let blocked = app.wait(|v| v["folder_panel"]["error"].is_string())?;
    ensure!(blocked["folder_panel"]["progress"].is_null());
    assert_eq!(&blocked["folder_panel"]["generation"], generation);
    ensure!(!blocked.to_string().contains("private-value"));
    key("cmd-a")?;
  }
  enter(&uri)?;
  app.capture("entry")?;
  app.press_control("smb-check")?;
  let checked = app.wait(|v| v["folder_panel"]["check"]["folder"].is_string())?;
  assert_eq!(&checked["folder_panel"]["generation"], generation);
  ensure!(!checked.to_string().contains("localhost"));
  let id = &checked["folder_panel"]["check"]["folder"];
  app.capture("review")?;
  app.press_control("confirm-folder")?;
  let active = connected(&app, id)?;
  assert_eq!(active["folder_panel"]["folders"][0]["network"], true);
  assert_eq!(active["token"], token);
  assert!(documents(&project)? == before);
  app.press_control("media-row-0")?;
  app.press_control("confirm-import")?;
  let edited = app.wait(|v| {
    v["token"] != token && v["media_files"]["selected"] == 0 && v["media_files"]["checked"] == true
  })?;
  let imported = documents(&project)?;
  fs::rename(&original, &moved)?;
  app.click_control("folder-panel")?;
  app.click_control(&format!("smb-reconnect-{}", id.as_str().unwrap()))?;
  // An existing file is inside the test grant, but cannot be a folder.
  enter(&fixture::loopback(&moved.join("print.jpg"), false)?)?;
  key("enter")?;
  let unavailable = app.wait(|v| v["folder_panel"]["error"].is_string())?;
  ensure!(
    unavailable["folder_panel"]["error"]
      .as_str()
      .unwrap()
      .contains("Cannot open this SMB folder")
  );
  ensure!(!unavailable.to_string().contains("localhost"));
  app.capture("retry")?;
  app.press_control("smb-address")?;
  key("cmd-a")?;
  enter(&fixture::loopback(&moved, false)?)?;
  key("enter")?;
  let check = app.wait(|v| v["folder_panel"]["check"]["verified"] == 1)?;
  assert_eq!(check["folder_panel"]["check"]["folder"], *id);
  app.capture("relocated")?;
  app.press_control("confirm-folder")?;
  let connected = connected(&app, id)?;
  assert_eq!(connected["token"], edited["token"]);
  assert_eq!(connected["media_files"]["issues"], 0);
  ensure!(documents(&project)? == imported);
  app.quit()
}

#[test]
#[ignore = "requires an existing loopback SMB share on the local fixture drive"]
fn import_a_remote_lut_compare_and_reconnect_the_same_frame() -> Result<()> {
  let base =
    std::env::var_os("CLIP_REVIEW_SMB_FIXTURES").context("Set CLIP_REVIEW_SMB_FIXTURES")?;
  fixture::loopback(&PathBuf::from(&base).canonicalize()?, false)?;
  let temp = tempfile::tempdir_in(base)?;
  let dir = fixture_path(&temp)?;
  let out = capture_directory("network-color")?;
  let project = dir.join("sample");
  review_demo::create_color(&project)?;
  let original = dir.join("Color #1");
  let moved = dir.join("New share");
  fs::create_dir(&original)?;
  let name = "冷色.cube";
  let table = format!("LUT_3D_SIZE 2\n{}", "0.05 0.45 0.85\n".repeat(8));
  fs::write(original.join(name), &table)?;
  let mut host = Session {
    working: Some(project.join("take.changes")),
    project: Some(project.join("first-light.review")),
    media_root: Some(project.clone()),
    locations: Some(dir.join("locations")),
    source_folder: Some(fixture::loopback(&original, true)?),
    ..Default::default()
  };
  let token = review_store::WorkingCopy::open(project.join("take.changes"))?
    .status()?
    .token;
  let request = |token: Value, generation: Value| {
    json!({
      "op":"connect_folder", "folder":"looks", "token":token, "generation":generation
    })
  };
  let live = host.execute(serde_json::from_value(request(
    json!(token),
    json!(uuid::Uuid::nil()),
  ))?)?;
  let app = Hidden::open(&dir, &project, 1512, 1000, &out)?;
  app.send(seek(5, 1))?;
  let baseline = app.capture("before")?;
  app.send(json!({"op":"media_panel","open":true}))?;
  app.wait(|v| v["media_files"]["checked"] == true)?;
  let folders = app.click_control("folder-panel")?;
  assert_eq!(folders["folder_panel"]["folders"][0]["network"], true);
  ensure!(!folders["folder_panel"].to_string().contains("localhost"));
  app.capture("folders")?;
  app.press_control("browse-folder-looks")?;
  connected(&app, &json!("looks"))?;
  app.press_control("media-row-0")?;
  app.press_control("confirm-import")?;
  app.wait(|v| v["token"] != json!(token) && v["media_files"]["selected"] == 0)?;
  let report = app.send(json!({"op":"media_report"}))?;
  let id = report["report"]["sources"]
    .as_object()
    .unwrap()
    .iter()
    .find(|(_, entry)| entry["folder"] == "looks" && entry["path"] == name)
    .context("Missing imported network table")?
    .0;
  ensure!(!project.join(name).exists());
  app.send(json!({"op":"media_panel","open":false}))?;
  app.ready()?;
  app.click_control("color-panel")?;
  app.click_control("add-shot")?;
  let chosen = app.click_inspector(&format!("look-table-{id}"))?;
  let graded = app.capture("with-table")?;
  ensure!(monitor_distance(&baseline, &graded) > 10.);
  let saved = documents(&project)?;
  let pair = app.click_inspector("compare-wide-table")?;
  ensure!(pair["sides"] == 2 && pair["token"] == chosen["token"]);
  app.capture("compared")?;
  app.quit()?;

  fs::rename(&original, &moved)?;
  let reopened = Hidden::open(&dir, &project, 1512, 1000, &out)?;
  reopened.send(seek(5, 1))?;
  let offline = reopened.wait(|v| v["offline_folder"]["b"] == "looks" && v["error"].is_string())?;
  assert_eq!(offline["token"], chosen["token"]);
  reopened.readback("offline")?;
  host.source_folder = Some(fixture::loopback(&moved, false)?);
  let connect = request(offline["token"].clone(), live["generation"].clone());
  fs::write(moved.join(name), table.replace("0.45", "0.35"))?;
  ensure!(
    host
      .execute(serde_json::from_value(connect.clone())?)
      .is_err()
  );
  fs::write(moved.join(name), &table)?;
  let linked = host.execute(serde_json::from_value(connect)?)?;
  let back = reopened.wait(|v| {
    v["folder_panel"]["generation"] == linked["generation"]
      && v["ready"] == true
      && v["error"].is_null()
  })?;
  assert_eq!(back["token"], chosen["token"]);
  assert_eq!(back["at"], chosen["at"]);
  ensure!(monitor_distance(&graded, &reopened.capture("restored")?) < 0.1);
  ensure!(documents(&project)? == saved && fs::read_to_string(moved.join(name))? == table);
  reopened.quit()
}
