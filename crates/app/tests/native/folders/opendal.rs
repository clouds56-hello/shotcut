//! Only the exact loopback address granted by the hidden viewer's parent
//! can be entered through test controls.
use super::*;
use crate::storage_fixture as storage;

const ORANGE: [u8; 3] = [243, 110, 9];
const BLUE: [u8; 3] = [26, 80, 215];

fn sample(color: [u8; 3]) -> Result<Vec<u8>> {
  let mut image = std::io::Cursor::new(Vec::new());
  image::RgbImage::from_pixel(192, 96, image::Rgb(color))
    .write_to(&mut image, image::ImageFormat::Png)?;
  Ok(image.into_inner())
}

#[test]
fn connect_and_reopen_a_service_folder_without_exposing_its_address() -> Result<()> {
  let server = storage::Server::start()?;
  server.put("雪 A/scene.png", sample(ORANGE)?);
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
  fs::write(folder.path().join("雪 A/scene.png"), sample(ORANGE)?)?;
  workflow(&uri, None)
}

#[test]
fn search_different_service_cards_by_their_decoded_parent_directory() -> Result<()> {
  let server = storage::Server::start()?;
  let temp = tempfile::tempdir()?;
  let dir = fixture_path(&temp)?;
  let out = capture_directory("service-cards")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let mut host = review_agent::Session {
    working: Some(project.join("take.changes")),
    project: Some(project.join("first-light.review")),
    media_root: Some(project.clone()),
    locations: Some(dir.join("locations")),
    ..Default::default()
  };
  let invoke = |session: &review_agent::Session, request: Value| -> Result<Value> {
    Ok(session.execute(serde_json::from_value(request)?)?)
  };
  let mut state = invoke(&host, json!({"op":"folders"}))?;
  let token = state["token"].clone();
  let mut items = vec![];
  for (id, side, uri, color) in [
    ("card-a", "Left", server.dav(), ORANGE),
    ("card-b", "Right", server.s3(), BLUE),
  ] {
    server.put(&format!("{side} Camera/DCIM/001.png"), sample(color)?);
    host.source_folder = Some(format!("{uri}/{side}%20Camera/DCIM").into());
    state = invoke(
      &host,
      json!({
        "op":"connect_folder","token":token,"folder":id,"generation":state["generation"]
      }),
    )?;
    items.push(json!({"id":id,"folder":id,"name":"Picture","path":"001.png"}));
  }
  invoke(
    &host,
    json!({
      "op":"import","token":token,"folder_generation":state["generation"],"items":items
    }),
  )?;
  let before = documents(&project)?;
  let app = Hidden::open(&dir, &project, 1030, 720, &out)?;
  let search = |query: &str| -> Result<Value> {
    app.send(json!({"op":"key_test","key":"cmd-f"}))?;
    app.send(json!({"op":"text_test","text":query}))
  };
  app.send(seek(3, 1))?;
  app.send(json!({"op":"select_source","id":"card-b"}))?;
  let parked = app.ready()?;
  let inspect = |shot: &str, id: &str, color: [u8; 3]| -> Result<()> {
    let picture = app.capture(shot)?;
    let view = app.view()?;
    assert_eq!(view["source"], id);
    assert_eq!(view["sequence_at"], parked["sequence_at"]);
    assert_eq!(view["token"], parked["token"]);
    let matched = picture
      .pixels()
      .filter(|p| {
        p.0
          .iter()
          .zip(color)
          .all(|(v, expected)| v.abs_diff(expected) <= 5)
      })
      .count();
    ensure!(matched > 35_000, "Wrong original in the monitor for {shot}");
    Ok(())
  };
  search("left camera/dcim/001")?;
  assert_eq!(app.view()?["library_size"], 1);
  inspect("library", "card-b", BLUE)?;
  app.press_control("source-row-card-a")?;
  inspect("left", "card-a", ORANGE)?;
  app.send(json!({"op":"key_test","key":"escape"}))?;
  app.send(json!({"op":"folder_panel","open":true}))?;
  let folders = app.wait(|v| v["media_files"]["checked"] == true)?;
  ensure!(!folders.to_string().contains("127.0.0.1"));
  app.capture("folders")?;
  app.press_control("browse-folder-card-b")?;
  connected(&app, &json!("card-b"))?;
  app.press_control("file-scope-2")?;
  search("right camera/dcim/001")?;
  assert_eq!(app.view()?["media_files"]["matches"], 1);
  inspect("linked", "card-a", ORANGE)?;
  app.press_control("media-row-0")?;
  inspect("right", "card-b", BLUE)?;
  ensure!(documents(&project)? == before);
  app.quit()
}

fn workflow(uri: &str, stats: Option<&storage::Stats>) -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = fixture_path(&temp)?;
  let out = capture_directory("service-folder")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let open = |empty_home: Option<&std::path::Path>| {
    let mut command = Hidden::command(&out);
    if let Some(home) = empty_home {
      command.env("HOME", home).env("USERPROFILE", home);
    }
    command
      .env("CLIP_REVIEW_TEST_SERVICE", uri)
      .arg("--project")
      .arg(project.join("first-light.review"))
      .arg("--working")
      .arg(project.join("take.changes"));
    Hidden::launch(command, &dir, 1070, 730, &out)
  };
  let untrusted = |existing: Option<(&str, &Value)>| -> Result<()> {
    if !uri.starts_with("sftp://") {
      return Ok(());
    }
    let before = documents(&project)?;
    let home = tempfile::tempdir()?;
    fs::create_dir(home.path().join(".ssh"))?;
    let known = home.path().join(".ssh/known_hosts");
    fs::write(&known, [])?;
    let visitor = open(Some(home.path()))?;
    let token = visitor.send(json!({"op":"media_panel","open":true}))?["token"].clone();
    visitor.wait(|v| v["media_files"]["checked"] == true)?;
    let start = visitor.click_control("folder-panel")?;
    if let Some((control, generation)) = existing {
      ensure!(&start["folder_panel"]["generation"] == generation);
      visitor.click_control(control)?;
    } else {
      visitor.click_control("smb-folder")?;
      visitor.send(json!({"op":"text_test","text":uri}))?;
    }
    visitor.press_control("smb-check")?;
    visitor.wait(|v| v["folder_panel"]["error"].is_string())?;
    let denied = visitor.capture_layout(if existing.is_some() {
      "untrusted-reconnect"
    } else {
      "untrusted"
    })?;
    let message = denied["folder_panel"]["error"]
      .as_str()
      .context("Missing SSH trust warning after paint")?;
    ensure!(message.contains("known_hosts") && message.contains("No password was sent"));
    ensure!(denied["inspector_rows"]["links"]["copy-storage-scope"].is_array());
    ensure!(!denied.to_string().contains("127.0.0.1"));
    ensure!(denied["folder_panel"]["generation"] == start["folder_panel"]["generation"]);
    ensure!(denied["token"] == token && denied["folder_panel"]["check"].is_null());
    ensure!(fs::read(known)?.is_empty() && documents(&project)? == before);
    visitor.quit()
  };
  untrusted(None)?;
  let before = documents(&project)?;
  let app = open(None)?;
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
  let account = app.capture_layout("account")?;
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
  // A saved folder is not evidence that a new SSH connection is trusted.
  untrusted(Some((&reconnect, &renewed["folder_panel"]["generation"])))?;
  let reopened = open(None)?;
  let state = reopened.view()?;
  ensure!(state["token"] == edit["token"]);
  ensure!(state["folder_panel"]["generation"] == renewed["folder_panel"]["generation"]);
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
