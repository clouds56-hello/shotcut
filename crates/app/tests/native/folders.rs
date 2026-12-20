use super::*;

fn choose(app: &Hidden, folder: &Value, files: &[&str]) -> Result<Value> {
  app.send(json!({"op":"choose_folder_test","folder":folder,"paths":files}))?;
  app.wait(|v| v["folder_panel"]["progress"].is_null() && !v["folder_panel"]["check"].is_null())
}

fn connected(app: &Hidden, folder: &Value) -> Result<Value> {
  app.wait(|v| {
    v["folder_panel"]["open"] == false
      && v["media_files"]["folder"] == *folder
      && v["media_files"]["checked"] == true
      && v["media_files"]["progress"].is_null()
  })
}

#[test]
fn review_external_originals_and_recover_a_card_in_place() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("folders")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let red = dir.join("Card A");
  let blue = dir.join("Card B");
  let moved = dir.join("New disk");
  let original = [203, 30, 33];
  for (folder, color) in [(&red, original), (&blue, [44, 80, 190])] {
    fs::create_dir(folder)?;
    image::RgbImage::from_pixel(128, 72, image::Rgb(color)).save(folder.join("001.png"))?;
  }
  fs::copy(project.join("cabin.png"), red.join("002.png"))?;
  let docs = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let start = docs()?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let click = |x: u32, y: u32| app.send(json!({"op":"pointer_test","from":[x,y]}));
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  app.send(seek(3, 1))?;
  let token = app.send(json!({"op":"media_panel","open":true}))?["token"].clone();
  app.wait(|v| v["media_files"]["checked"] == true)?;
  click(80, 73)?;
  ensure!(app.view()?["folder_panel"]["open"] == true);
  app.capture("start")?;
  let first = choose(&app, &Value::Null, &["Card A/001.png", "Card A/002.png"])?;
  let a = &first["folder_panel"]["check"]["folder"];
  assert_eq!(first["folder_panel"]["selected"], 2);
  ensure!(!first.to_string().contains(dir.to_str().unwrap()));
  app.capture("confirm")?;
  click(154, 608)?;
  let one = connected(&app, a)?;
  assert_eq!(one["media_files"]["selected"], 2);
  app.wait(|v| v["file_tiles"] == 2)?;
  app.capture("first")?;
  let second = choose(&app, &Value::Null, &["Card B"])?;
  let b = &second["folder_panel"]["check"]["folder"];
  assert_ne!(a, b);
  click(154, 608)?;
  connected(&app, b)?;
  app.wait(|v| v["file_tiles"] == 1)?;
  click(112, 164)?;
  let batch = app.view()?;
  assert_eq!(batch["media_files"]["selected"], 3);
  assert_eq!(batch["media_files"]["outside_filter"], 2);
  ensure!(docs()? == start);
  app.capture("batch")?;
  click(142, 609)?;
  let imported = app.wait(|v| {
    v["token"] != token && v["media_files"]["checked"] == true && v["media_files"]["selected"] == 0
  })?;
  ensure!(!project.join("001.png").exists());
  let report = app.send(json!({"op":"media_report"}))?;
  let input = report["report"]["sources"]
    .as_object()
    .unwrap()
    .iter()
    .find(|(_, s)| s["folder"] == *a && s["path"] == "001.png")
    .unwrap()
    .0;
  app.send(json!({"op":"select_source","id":input}))?;
  click(71, 75)?;
  let after = docs()?;
  let before = app.capture("connected")?;
  ensure!(red_pixels(&before) > 90_000, "wrong source selected");
  key("escape")?;
  fs::rename(&red, &moved)?;
  app.send(json!({"op":"browse_folder","folder":a}))?;
  app.wait(|v| v["media_files"]["issues"] == 2 && v["error"].is_string())?;
  click(45, 110)?;
  app.readback("offline")?;
  let wrong = choose(&app, a, &["Card B"])?;
  assert_eq!(
    wrong["folder_panel"]["check"]["problems"][input],
    "different"
  );
  app.readback("conflict")?;
  key("escape")?;
  let check = choose(&app, a, &["New disk"])?;
  assert_eq!(check["folder_panel"]["check"]["verified"], 2);
  app.readback("reconnect")?;
  click(138, 609)?;
  let restored = connected(&app, a)?;
  assert_eq!(restored["media_files"]["issues"], 0);
  assert_eq!(restored["media_files"]["group"], "linked");
  assert_eq!(restored["token"], imported["token"]);
  assert_eq!(restored["source"], *input);
  ensure!(red_pixels(&app.capture("back")?) > 90_000);
  ensure!(docs()? == after);
  key("cmd-f")?;
  app.send(json!({"op":"text_test","text":"new disk/001"}))?;
  assert_eq!(app.view()?["media_files"]["matches"], 1);
  key("escape")?;
  key("escape")?;
  key("cmd-f")?;
  app.send(json!({"op":"text_test","text":"new disk/001"}))?;
  assert_eq!(app.view()?["library_size"], 1);
  key("escape")?;
  ensure!(docs()? == after);

  // The working side now uses a different card from the historical side.
  // A mapping change on A alone must redraw A without navigating away.
  let published = app.send(
    json!({"op":"publish","token":imported["token"],"branch":"main","message":"Save originals"}),
  )?;
  app.wait(|v| v["token"] == published["token"] && v["revision_count"] == 4)?;
  let mut media = app.send(json!({"op":"inspect_media","folder":b,"path":"001.png"}))?;
  media["kind"] = json!("media");
  let edited = app.send(json!({"op":"apply","token":published["token"],"edits":[
    {"op":"replace","id":input,"object":media}
  ]}))?;
  app.wait(|v| v["token"] == edited["token"])?;
  app.send(json!({"op":"compare","revision":published["base"]}))?;
  let compare = app.capture("two-cards")?;
  ensure!(red_pixels(&compare) > 45_000);
  let bytes = docs()?;
  let local = app.send(json!({"op":"folders"}))?;
  let detached=app.send(json!({"op":"disconnect_folder","token":edited["token"],"folder":a,"generation":local["generation"]}))?;
  let lost = app.wait(|v| {
    v["comparison_error"].is_string() && v["folder_panel"]["generation"] == detached["generation"]
  })?;
  ensure!(lost["error"].is_null() && lost["sides"] == 2 && lost["media_files"]["open"] == false);
  app.readback("left-offline")?;
  let host = review_agent::Session {
    working: Some(project.join("take.changes")),
    project: Some(project.join("first-light.review")),
    locations: Some(dir.join("locations")),
    source_folder: Some(moved),
    media_root: Some(project.clone()),
    ..Default::default()
  };
  let response=host.execute(serde_json::from_value(json!({"op":"connect_folder","token":edited["token"],"folder":a,"generation":detached["generation"]}))?)?;
  let recovered = app.wait(|v| {
    v["folder_panel"]["generation"] == response["generation"]
      && v["ready"] == true
      && v["comparison_error"].is_null()
  })?;
  assert_eq!(recovered["source"], *input);
  assert_eq!(recovered["sequence_at"], restored["sequence_at"]);
  assert_eq!(recovered["compare"], published["base"]);
  assert_eq!(recovered["token"], edited["token"]);
  let again = app.capture("left-back")?;
  for x in [490, 920] {
    assert_eq!(again.get_pixel(x, 325), compare.get_pixel(x, 325));
  }
  ensure!(red_pixels(&again) > 45_000 && docs()? == bytes);
  app.quit()
}
