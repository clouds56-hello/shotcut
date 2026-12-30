//! Only the exact loopback address granted by the hidden viewer's parent
//! can be entered through test controls.
use super::*;
#[path = "../../../../../tools/fixtures/storage.rs"]
mod storage;

fn sample() -> Result<Vec<u8>> {
  let mut image = std::io::Cursor::new(Vec::new());
  image::RgbImage::from_pixel(192, 96, image::Rgb([243u8, 110, 9]))
    .write_to(&mut image, image::ImageFormat::Png)?;
  Ok(image.into_inner())
}

#[test]
fn connect_and_reopen_a_service_folder_without_exposing_its_address() -> Result<()> {
  let server = storage::Server::start()?;
  server.put("雪 A/scene.png", sample()?);
  for uri in [server.dav(), server.s3()] {
    workflow(&uri, Some(server.stats()))?;
  }
  Ok(())
}

#[test]
#[ignore = "requires the local side of a disposable SMB or SFTP fixture"]
fn enter_and_reopen_an_authenticated_service_folder() -> Result<()> {
  let address = review_media::RemoteAddress::parse(&std::env::var("CLIP_REVIEW_TEST_SHARE")?)?;
  ensure!(address.is_loopback(), "use an isolated loopback fixture");
  let folder = tempfile::Builder::new().prefix("generated-").tempdir_in(
    std::env::var_os("CLIP_REVIEW_TEST_SOURCE").context("Set CLIP_REVIEW_TEST_SOURCE")?,
  )?;
  let segment = folder.path().file_name().unwrap().to_str().unwrap();
  let uri = format!("{}/{segment}", address.as_str());
  fs::create_dir(folder.path().join("雪 A"))?;
  fs::write(folder.path().join("雪 A/scene.png"), sample()?)?;
  workflow(&uri, None)
}

fn workflow(uri: &str, stats: Option<&storage::Stats>) -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = fixture_path(&temp)?;
  let out = capture_directory("service-folder")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let open = || {
    let mut command = Hidden::command(&out);
    command
      .env("CLIP_REVIEW_TEST_SERVICE", uri)
      .arg("--project")
      .arg(project.join("first-light.review"))
      .arg("--working")
      .arg(project.join("take.changes"));
    Hidden::launch(command, &dir, 1070, 730, &out)
  };
  let before = documents(&project)?;
  let app = open()?;
  let token = app.send(json!({"op":"media_panel","open":true}))?["token"].clone();
  app.wait(|v| v["media_files"]["checked"] == true)?;
  let panel = app.click_control("folder-panel")?;
  let generation = &panel["folder_panel"]["generation"];
  app.click_control("smb-folder")?;
  app.capture("address-form")?;
  let field = app.view()?["inspector_rows"]["links"]["smb-address"].clone();
  ensure!(field.is_array());
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  for address in [
    "webdavs://user:private-value@outside/card",
    "s3://outside/card",
    "sftp://outside/card",
    "smb-rs://outside/test",
    "webdav://127.0.0.1:1/another",
  ] {
    app.send(json!({"op":"text_test","text":address}))?;
    key("enter")?;
    let failed = app.wait(|v| v["folder_panel"]["error"].is_string())?;
    ensure!(
      !failed.to_string().contains("private-value") && !failed.to_string().contains("127.0.0.1")
    );
    ensure!(&failed["folder_panel"]["generation"] == generation);
    ensure!(failed["inspector_rows"]["links"]["smb-address"] == field);
    key("cmd-a")?;
  }
  app.send(json!({"op":"text_test","text":uri}))?;
  app.capture("account")?;
  let account = app.view()?;
  ensure!(account["inspector_rows"]["links"]["smb-address"] == field);
  ensure!(account["inspector_rows"]["links"]["copy-storage-scope"].is_array());
  ensure!(!account.to_string().contains("127.0.0.1"));
  app.press_control("smb-check")?;
  let checked = app.wait(|v| v["folder_panel"]["check"]["folder"].is_string())?;
  ensure!(!checked.to_string().contains("127.0.0.1"));
  let id = &checked["folder_panel"]["check"]["folder"];
  ensure!(documents(&project)? == before);
  app.capture("confirm")?;
  app.press_control("confirm-folder")?;
  let active = connected(&app, id)?;
  ensure!(active["token"] == token && active["folder_panel"]["folders"][0]["network"] == true);
  ensure!(!active.to_string().contains("127.0.0.1"));
  ensure!(documents(&project)? == before);
  app.press_control("media-row-0")?;
  app.press_control("confirm-import")?;
  let edit = app.wait(|v| {
    v["token"] != token && v["media_files"]["checked"] == true && v["media_files"]["selected"] == 0
  })?;
  app.capture("after-import")?;
  let saved = documents(&project)?;
  ensure!(saved != before && !project.join("雪 A").exists());
  for bytes in &saved {
    ensure!(!bytes.windows(9).any(|s| s == b"127.0.0.1"));
  }
  let previous = app.click_control("folder-panel")?;
  // Pasting a known address must check the account again and use the
  // original ID. Dismissing that proposal cannot change the generation.
  app.click_control("smb-folder")?;
  app.send(json!({"op":"text_test","text":uri}))?;
  key("enter")?;
  let duplicate = app.wait(|v| v["folder_panel"]["check"]["verified"] == 1)?;
  ensure!(duplicate["folder_panel"]["check"]["folder"] == *id);
  ensure!(duplicate["folder_panel"]["check"]["current_location"] == true);
  ensure!(duplicate["folder_panel"]["generation"] == previous["folder_panel"]["generation"]);
  app.capture("same-address")?;
  key("escape")?;
  app.wait(|v| v["folder_panel"]["check"].is_null())?;
  let reconnect = format!("smb-reconnect-{}", id.as_str().unwrap());
  if let Some(stats) = stats {
    use std::sync::atomic::Ordering::SeqCst;
    app.click_control(&reconnect)?;
    // Keep the only member pending until Escape has dismissed the check.
    stats.gather(2);
    key("enter")?;
    app.wait(|v| v["folder_panel"]["progress"].is_string() && stats.active.load(SeqCst) == 1)?;
    key("escape")?;
    let cancelled = app.wait(|v| v["folder_panel"]["progress"].is_null())?;
    stats.release();
    ensure!(cancelled["folder_panel"]["check"].is_null());
    ensure!(cancelled["folder_panel"]["generation"] == previous["folder_panel"]["generation"]);
    ensure!(cancelled["token"] == edit["token"] && documents(&project)? == saved);
    let done = app.wait(|_| stats.active.load(SeqCst) == 0)?;
    ensure!(done["folder_panel"]["check"].is_null());
  }
  app.click_control(&reconnect)?;
  // The last verified address is already selected. Retry without typing.
  key("enter")?;
  let retry = app.wait(|v| v["folder_panel"]["check"]["verified"] == 1)?;
  ensure!(retry["folder_panel"]["check"]["current_location"] == true);
  app.press_control("confirm-folder")?;
  let renewed = connected(&app, id)?;
  ensure!(renewed["folder_panel"]["generation"] != previous["folder_panel"]["generation"]);
  ensure!(renewed["token"] == edit["token"] && documents(&project)? == saved);
  app.quit()?;
  let reopened = open()?;
  let state = reopened.view()?;
  ensure!(state["token"] == edit["token"]);
  let report = reopened.send(json!({"op":"media_report"}))?;
  ensure!(
    report["report"]["sources"]
      .as_object()
      .unwrap()
      .values()
      .any(|file| file["folder"] == *id && file["path"] == "雪 A/scene.png")
  );
  ensure!(!report.to_string().contains("127.0.0.1"));
  ensure!(documents(&project)? == saved);
  reopened.quit()
}
