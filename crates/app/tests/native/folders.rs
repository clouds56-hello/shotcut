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
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  app.send(seek(3, 1))?;
  let token = app.send(json!({"op":"media_panel","open":true}))?["token"].clone();
  app.wait(|v| v["media_files"]["checked"] == true)?;
  app.press_control("folder-panel")?;
  ensure!(app.view()?["folder_panel"]["open"] == true);
  app.capture("start")?;
  let first = choose(&app, &Value::Null, &["Card A/001.png", "Card A/002.png"])?;
  let a = &first["folder_panel"]["check"]["folder"];
  assert_eq!(first["folder_panel"]["selected"], 2);
  ensure!(!first.to_string().contains(dir.to_str().unwrap()));
  app.capture("confirm")?;
  app.press_control("confirm-folder")?;
  let one = connected(&app, a)?;
  assert_eq!(one["media_files"]["selected"], 2);
  app.wait(|v| v["file_tiles"] == 2)?;
  app.capture("first")?;
  let second = choose(&app, &Value::Null, &["Card B"])?;
  let b = &second["folder_panel"]["check"]["folder"];
  assert_ne!(a, b);
  app.press_control("confirm-folder")?;
  connected(&app, b)?;
  app.wait(|v| v["file_tiles"] == 1)?;
  app.press_control("media-row-0")?;
  let batch = app.view()?;
  assert_eq!(batch["media_files"]["selected"], 3);
  assert_eq!(batch["media_files"]["outside_filter"], 2);
  ensure!(docs()? == start);
  app.capture("batch")?;
  app.press_control("confirm-import")?;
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
  app.press_control("folder-panel")?;
  let after = docs()?;
  let before = app.capture("connected")?;
  ensure!(red_pixels(&before) > 90_000, "wrong source selected");
  key("escape")?;
  fs::rename(&red, &moved)?;
  app.send(json!({"op":"browse_folder","folder":a}))?;
  app.wait(|v| v["media_files"]["issues"] == 2 && v["error"].is_string())?;
  app.press_control("file-scope-0")?;
  app.readback("offline")?;
  let wrong = choose(&app, a, &["Card B"])?;
  assert_eq!(
    wrong["folder_panel"]["check"]["problems"][input],
    "different"
  );
  assert_eq!(wrong["folder_panel"]["check"]["assigned_to"], *b);
  app.readback("conflict")?;
  key("escape")?;
  let check = choose(&app, a, &["New disk"])?;
  assert_eq!(check["folder_panel"]["check"]["verified"], 2);
  app.readback("reconnect")?;
  app.press_control("confirm-folder")?;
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
  assert_eq!(lost["offline_folder"], json!({"a":a,"b":null}));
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

  // Only the comparison now refers to the disconnected card. Repair
  // must not add the originals back to B or jump to the New group.
  let hill = report["report"]["sources"]
    .as_object()
    .unwrap()
    .iter()
    .find(|(_, s)| s["folder"] == *a && s["path"] == "002.png")
    .unwrap()
    .0;
  let removed =
    app.send(json!({"op":"apply","token":edited["token"],"edits":[{"op":"remove","id":hill}]}))?;
  app.wait(|v| v["token"] == removed["token"])?;
  let bytes = docs()?;
  let before = app
    .send(json!({"op":"folders","reference":{"kind":"revision","revision":published["base"]}}))?;
  let unmap=app.send(json!({"op":"disconnect_folder","token":removed["token"],"folder":a,"generation":before["generation"]}))?;
  let offline = app.wait(|v| {
    v["comparison_error"].is_string() && v["folder_panel"]["generation"] == unmap["generation"]
  })?;
  let card_row = offline["folder_panel"]["folders"]
    .as_array()
    .unwrap()
    .iter()
    .find(|r| r["id"] == *a)
    .context("lost comparison directory")?;
  assert_eq!(card_row["files"], 0);
  assert_eq!(card_row["reference_only"], 2);
  assert_eq!(card_row["connected"], false);
  app.readback("show-a")?;
  app.press_control("locate-reference-folder")?;
  app.wait(|v| v["folder_panel"]["open"] == true && v["media_files"]["checked"] == true)?;
  assert_eq!(offline["offline_folder"]["a"], *a);
  app.readback("only-a")?;
  let second = dir.join("New disk/002.png");
  let held = dir.join("held.png");
  fs::rename(&second, &held)?;
  let incomplete = choose(&app, a, &["New disk"])?;
  assert_eq!(
    incomplete["folder_panel"]["check"]["reference_only"]["verified"],
    1
  );
  assert_eq!(
    incomplete["folder_panel"]["check"]["reference_only"]["problems"][hill],
    "missing"
  );
  app.readback("only-a-partial")?;
  key("escape")?;
  fs::rename(&held, &second)?;
  let initial = choose(&app, a, &["New disk"])?;
  assert_eq!(
    initial["folder_panel"]["check"]["reference_only"]["verified"],
    2
  );
  app.readback("only-a-check")?;
  app.send(json!({"op":"compare","revision":null}))?;
  let stale = app.wait(|v| v["folder_panel"]["check"].is_null() && v["compare"].is_null())?;
  assert!(
    stale["folder_panel"]["error"]
      .as_str()
      .unwrap_or_default()
      .contains("comparison")
  );
  assert_eq!(stale["folder_panel"]["generation"], unmap["generation"]);
  app.send(json!({"op":"compare","revision":published["base"]}))?;
  app.wait(|v| v["comparison_error"].is_string() && v["compare"] == published["base"])?;
  let old = choose(&app, a, &["New disk"])?;
  assert_eq!(old["folder_panel"]["check"]["verified"], 0);
  assert_eq!(
    old["folder_panel"]["check"]["reference_only"]["verified"],
    2
  );
  app.readback("recover-a")?;
  app.press_control("confirm-folder")?;
  let ok = app.wait(|v| {
    v["folder_panel"]["generation"] != unmap["generation"]
      && v["folder_panel"]["progress"].is_null()
      && v["ready"] == true
      && v["comparison_error"].is_null()
  })?;
  assert_eq!(ok["source"], *input);
  assert_eq!(ok["sequence_at"], restored["sequence_at"]);
  assert_eq!(ok["compare"], published["base"]);
  assert_eq!(ok["token"], removed["token"]);
  assert_eq!(ok["folder_panel"]["open"], true);
  assert_eq!(ok["media_files"]["folder"], old["media_files"]["folder"]);
  ensure!(red_pixels(&app.capture("only-a-restored")?) > 45_000 && docs()? == bytes);

  // A drive disappears then comes back at exactly the same path.
  // There is no mapping change to trigger a redraw in this case.
  let drive = dir.join("New disk");
  fs::rename(&drive, &red)?;
  app.send(json!({"op":"compare","revision":null}))?;
  app.wait(|v| v["compare"].is_null())?;
  app.send(json!({"op":"compare","revision":published["base"]}))?;
  app.wait(|v| v["offline_folder"]["a"] == *a)?;
  fs::rename(&red, &drive)?;
  let retry = choose(&app, a, &["New disk"])?;
  assert_eq!(retry["folder_panel"]["check"]["current_location"], true);
  app.readback("same-folder")?;
  app.press_control("confirm-folder")?;
  let final_state = app.wait(|v| {
    v["comparison_error"].is_null() && v["ready"] == true && v["folder_panel"]["progress"].is_null()
  })?;
  assert_eq!(
    final_state["folder_panel"]["generation"],
    ok["folder_panel"]["generation"]
  );
  ensure!(red_pixels(&app.capture("rechecked")?) > 45_000 && docs()? == bytes);
  app.quit()
}

#[test]
fn tell_three_identically_named_camera_directories_apart() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("camera-roots")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let mut host = review_agent::Session {
    working: Some(project.join("take.changes")),
    project: Some(project.join("first-light.review")),
    media_root: Some(project.clone()),
    locations: Some(dir.join("locations")),
    ..Default::default()
  };
  let invoke = |session: &review_agent::Session, op: Value| -> Result<Value> {
    session
      .execute(serde_json::from_value(op)?)
      .map_err(Into::into)
  };
  let mut state = invoke(&host, json!({"op":"folders"}))?;
  let token = state["token"].clone();
  let mut items = Vec::new();
  for (name, shade) in [("Left", 170), ("Right", 50), ("Backup", 170)] {
    let path = dir.join(name).join("DCIM");
    fs::create_dir_all(&path)?;
    image::RgbImage::from_pixel(128, 72, image::Rgb([shade, 24u8, 50]))
      .save(path.join("001.png"))?;
    if name == "Backup" {
      continue;
    }
    host.source_folder = Some(path);
    let id = format!("card-{}", name.to_lowercase());
    state = invoke(
      &host,
      json!({"op":"connect_folder","token":token,"folder":id,"generation":state["generation"]}),
    )?;
    items.push(json!({"id":id,"folder":id,"name":"Still","path":"001.png"}));
  }
  invoke(
    &host,
    json!({"op":"import","token":token,"folder_generation":state["generation"],"items":items}),
  )?;
  let bytes = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let before = bytes()?;
  let app = Hidden::open(&dir, &project, 960, 680, &out)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let query = |text: &str| app.send(json!({"op":"text_test","text":text}));
  app.send(json!({"op":"select_source","id":"card-left"}))?;
  key("cmd-f")?;
  query("left/dcim/001")?;
  assert_eq!(app.view()?["library_size"], 1);
  app.capture("left")?;
  key("escape")?;
  app.send(json!({"op":"folder_panel","open":true}))?;
  app.wait(|v| v["media_files"]["checked"] == true)?;
  app.capture("cards")?;
  let card = json!("card-left");
  let wrong = choose(&app, &card, &["Right/DCIM"])?;
  assert_eq!(wrong["folder_panel"]["check"]["assigned_to"], "card-right");
  app.capture("other")?;
  key("escape")?;
  let backup = choose(&app, &card, &["Backup/DCIM"])?;
  assert_eq!(backup["folder_panel"]["check"]["verified"], 1);
  app.capture("copy")?;
  key("escape")?;
  app.send(json!({"op":"browse_folder","folder":"card-right"}))?;
  connected(&app, &json!("card-right"))?;
  app.capture("new")?;
  app.press_control("file-scope-2")?;
  assert_eq!(app.view()?["media_files"]["group"], "linked");
  key("cmd-f")?;
  query("right/dcim/001")?;
  assert_eq!(app.view()?["media_files"]["matches"], 1);
  app.capture("right")?;
  ensure!(bytes()? == before);
  app.quit()
}

#[test]
fn find_the_missing_original_from_a_picture_or_waveform() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("offline-monitor")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let card = dir.join("Sound unit");
  fs::create_dir(&card)?;
  for file in ["bells.wav", "ridge.mp4"] {
    fs::copy(project.join(file), card.join(file))?;
  }
  let mut host = review_agent::Session {
    working: Some(project.join("take.changes")),
    project: Some(project.join("first-light.review")),
    locations: Some(dir.join("locations")),
    source_folder: Some(card.clone()),
    media_root: Some(project.clone()),
    ..Default::default()
  };
  let invoke = |session: &review_agent::Session, op: Value| -> Result<Value> {
    Ok(session.execute(serde_json::from_value(op)?)?)
  };
  let initial = invoke(&host, json!({"op":"folders"}))?;
  let folder = json!("microphone");
  let saved = invoke(
    &host,
    json!({"op":"connect_folder","token":initial["token"],"generation":initial["generation"],"folder":folder}),
  )?;
  let next = invoke(
    &host,
    json!({"op":"import","token":initial["token"],"folder_generation":saved["generation"],"items":[
      {"id":"recorder","name":"Recording","folder":folder,"path":"bells.wav"},
      {"id":"rushes","name":"Rushes","folder":folder,"path":"ridge.mp4"}
    ]}),
  )?;
  let token = &next["token"];
  let documents = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let before = documents()?;
  let moved = dir.join("Moved");
  fs::rename(&card, &moved)?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  app.send(json!({"op":"select_source","id":"rushes"}))?;
  app.wait(|v| v["offline_folder"]["b"] == folder && v["error"].is_string())?;
  app.readback("clip")?;
  app.send(json!({"op":"select_source","id":"recorder"}))?;
  app.wait(|v| {
    v["waveform_pending"] == false
      && v["offline_folder"]["b"] == folder
      && v["source_waveform"] == 0
  })?;
  app.readback("audio")?;
  app.press_control("locate-working-folder")?;
  app.wait(|v| v["folder_panel"]["open"] == true && v["media_files"]["checked"] == true)?;
  app.readback("audio-location")?;
  host.source_folder = Some(moved);
  let restored = invoke(
    &host,
    json!({"op":"connect_folder","token":token,"generation":saved["generation"],"folder":folder}),
  )?;
  let sound = app.wait(|v| {
    v["folder_panel"]["generation"] == restored["generation"] && v["source_waveform"] == 1100
  })?;
  assert_eq!(sound["offline_folder"], json!({"a":null,"b":null}));
  assert_eq!(sound["source"], "recorder");
  app.capture("waveform")?;
  app.send(json!({"op":"select_source","id":"rushes"}))?;
  assert_eq!(app.ready()?["token"], *token);
  app.capture("movie")?;
  ensure!(documents()? == before);
  app.quit()
}

#[test]
fn reconnect_names_the_broken_frame_on_each_side_without_changing_the_cut() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("render-folders")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let card = dir.join("Passes");
  let candidate = dir.join("Other");
  for path in [&card, &candidate] {
    fs::create_dir(path)?;
    for prefix in ["sun", "wind"] {
      for n in 1..=5u8 {
        let color = if n == 3 && prefix == "wind" {
          180
        } else {
          60 + n
        };
        image::RgbImage::from_pixel(64, 36, image::Rgb([color, 64, 9]))
          .save(path.join(format!("{prefix}_100{n}.png")))?;
      }
    }
  }
  let docs = || -> Result<_> {
    Ok((
      fs::read(project.join("first-light.review"))?,
      fs::read(project.join("take.changes"))?,
    ))
  };
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let initial = app.ready()?;
  app.send(json!({"op":"folder_panel","open":true}))?;
  let proposal = choose(&app, &Value::Null, &["Passes"])?;
  let folder = &proposal["folder_panel"]["check"]["folder"];
  let confirm = || app.press_control("confirm-folder");
  confirm()?;
  let linked = connected(&app, folder)?;
  let generation = &linked["folder_panel"]["generation"];
  let import = |prefix: &str, token: &Value| {
    app.send(json!({
      "op":"import","token":token,"folder_generation":generation,
      "items":[{"id":"pass","name":"Light","path":format!("{prefix}_1001.png"),"folder":folder,
        "frames":{"count":5,"frame_duration":{"ticks":1,"scale":24}}}]
    }))
  };
  let original = import("sun", &initial["token"])?;
  let saved = app
    .send(json!({"op":"publish","token":original["token"],"branch":"main","message":"Sun pass"}))?;
  let removed =
    app.send(json!({"op":"apply","token":saved["token"],"edits":[{"op":"remove","id":"pass"}]}))?;
  let working = import("wind", &removed["token"])?;
  // A publication and two edits can arrive between consecutive polls.
  // The first view at this token must already name the new revision.
  let followed = app.wait(|v| v["token"] == working["token"])?;
  assert_eq!(followed["base"], saved["base"]);
  assert_eq!(
    followed["revision_count"].as_u64(),
    initial["revision_count"].as_u64().map(|n| n + 1)
  );
  app.send(json!({"op":"compare","revision":saved["base"]}))?;
  app.wait(|v| v["compare"] == saved["base"])?;
  assert!(
    app
      .send(json!({"op":"compare","revision":uuid::Uuid::nil()}))
      .is_err()
  );
  assert_eq!(app.view()?["compare"], saved["base"]);
  let before = docs()?;
  app.send(json!({"op":"folder_panel","open":true}))?;
  fs::copy(
    candidate.join("wind_1003.png"),
    candidate.join("sun_1003.png"),
  )?;
  fs::remove_file(candidate.join("wind_1004.png"))?;
  let broken = choose(&app, folder, &["Other"])?;
  let check = &broken["folder_panel"]["check"];
  assert_eq!(check["problems"]["pass"], "missing");
  assert_eq!(check["failed_members"]["pass"], "wind_1004.png");
  assert_eq!(check["reference_only"]["problems"]["pass"], "different");
  assert_eq!(
    check["reference_only"]["failed_members"]["pass"],
    "sun_1003.png"
  );
  assert_eq!(broken["folder_panel"]["generation"], *generation);
  ensure!(!check.to_string().contains(dir.to_str().unwrap()));
  app.capture("broken")?;
  for name in ["wind_1004.png", "sun_1003.png"] {
    fs::copy(card.join(name), candidate.join(name))?;
  }
  let recovered = choose(&app, folder, &["Other"])?;
  let check = &recovered["folder_panel"]["check"];
  assert_eq!(check["full"], 1);
  assert_eq!(check["reference_only"]["full"], 1);
  assert!(check["failed_members"].is_null() && check["reference_only"]["failed_members"].is_null());
  app.capture("matched")?;
  confirm()?;
  let updated = app.wait(|v| {
    v["folder_panel"]["generation"] != *generation && v["folder_panel"]["open"] == false
  })?;
  assert_eq!(updated["compare"], saved["base"]);
  assert_eq!(updated["token"], working["token"]);
  assert_eq!(updated["at"], initial["at"]);
  ensure!(docs()? == before);
  app.quit()
}
