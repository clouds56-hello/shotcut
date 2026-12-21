use super::*;

fn settled(app: &Hidden) -> Result<Value> {
  app.wait(|v| {
    v["media_files"]["progress"].is_null()
      && v["ready"] == true
      && v["pending"] == 0
      && v["waveform_pending"] == false
  })
}

#[test]
fn locate_missing_sources_and_restore_their_pictures_and_sound() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("locate")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let history = project.join("first-light.review");
  let working = project.join("take.changes");
  let bytes = || -> Result<_> { Ok((fs::read(&history)?, fs::read(&working)?)) };
  let before = bytes()?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let start = app.ready()?;
  assert_eq!(start["waveform"], 1100);

  let relocated = project.join("moved");
  fs::create_dir(&relocated)?;
  for file in ["ridge.mp4", "bells.wav", "cabin.png"] {
    fs::rename(project.join(file), relocated.join(file))?;
  }
  fs::copy(project.join("first-light.mp4"), project.join("ridge.mp4"))?;
  app.press_control("import-files")?;
  let checked = settled(&app)?;
  let files = &checked["media_files"];
  ensure!(
    files["issues"] == 3 && files["linked"] == 5 && files["group"] == "issues",
    "{checked}"
  );
  assert_eq!(checked["waveform"], 0);
  assert!(checked["error"].is_string());
  app.readback("disconnected")?;
  app.press_control("media-row-1")?;
  app.send(json!({"op":"preview_match","id":"bells","path":"moved/bells.wav"}))?;
  let sound = settled(&app)?;
  assert_eq!(sound["source_waveform"], 0);
  assert_eq!(sound["reference_waveform"], 1100);
  app.send(json!({"op":"audition","side":"a"}))?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["audio_clock"] == true && v["audio_peak"].as_f64().unwrap_or_default() > 0.01)?;
  app.send(json!({"op":"pause"}))?;
  app.readback("candidate-sound")?;
  app.press_control("media-row-2")?;
  let missing = settled(&app)?;
  assert_eq!(missing["source"], "cabin");
  assert_eq!(missing["occurrences"], 2);
  assert!(missing["error"].is_string());
  app.readback("missing-cabin")?;
  assert_eq!(missing["source_shots"], json!(["detail", "wide"]));
  app.press_control("choose-match-0")?;
  // Click outside the selected match. It must remain open while inspecting the file.
  app.send(json!({"op":"pointer_test","from":[1270,130]}))?;
  let candidate = settled(&app)?;
  ensure!(
    candidate["reference"]["kind"] == "candidate" && candidate["sides"] == 2,
    "{candidate}"
  );
  assert_eq!(candidate["reference"]["path"], "moved/cabin.png");
  assert!(candidate["comparison_error"].is_null());
  assert!(candidate["error"].is_string());
  let preview = app.readback("candidate")?;
  assert!(red_pixels(&preview) > 1000);
  for t in [5, 7] {
    app.send(json!({"op":"visit","sequence":"film","at":{"ticks":t,"scale":1}}))?;
    let shot = settled(&app)?;
    assert!(shot["comparison_error"].is_null());
    assert!(shot["error"].is_string());
    let preview = app.readback(&format!("shot-{t}"))?;
    assert!(red_pixels(&preview) > 250);
  }
  app.press_control("media-row-2")?;
  assert_eq!(settled(&app)?["reference"]["kind"], "candidate");
  ensure!(before == bytes()?, "scanning files edited the project");
  // Changing the candidate after preview must fail the final check.
  fs::rename(relocated.join("cabin.png"), dir.join("original"))?;
  fs::write(relocated.join("cabin.png"), b"not the same input")?;
  app.press_control("apply-link")?;
  let failed = settled(&app)?;
  ensure!(failed["media_files"]["error"].is_string(), "{failed}");
  assert!(before == bytes()?);
  fs::rename(dir.join("original"), relocated.join("cabin.png"))?;
  fs::rename(relocated.join("ridge.mp4"), project.join("ridge.mp4"))?;
  fs::rename(relocated.join("bells.wav"), project.join("bells.wav"))?;
  app.press_control("files-refresh")?;
  let retry = settled(&app)?;
  ensure!(
    retry["media_files"]["issues"] == 1 && retry["waveform"] == 1100,
    "{retry}"
  );
  assert!(before == bytes()?);
  app.press_control("choose-match-0")?;
  assert_eq!(settled(&app)?["reference"]["kind"], "candidate");
  app.press_control("apply-link")?;
  let linked = settled(&app)?;
  ensure!(
    linked["media_files"]["issues"] == 0 && linked["media_files"]["error"].is_null(),
    "{linked}"
  );
  assert!(linked["reference"].is_null());
  assert_eq!(linked["media_files"]["group"], "issues");
  assert_eq!(retry["media_files"]["totals"]["issues"], 1);
  assert_eq!(linked["media_files"]["totals"]["issues"], 0);
  assert!(
    linked["media_files"]["notice"]
      .as_str()
      .unwrap()
      .contains("Full")
  );
  assert_eq!(linked["source"], "cabin");
  assert_eq!(linked["sequence_at"], json!({"ticks":7,"scale":1}));
  assert!(linked["token"] != start["token"]);
  let events = app.send(json!({"op":"events","after":start["generation"]}))?;
  assert_eq!(events.as_array().unwrap().len(), 1);
  assert_eq!(events[0]["actor"], "human");
  assert_eq!(events[0]["changed"], json!(["cabin"]));
  assert!(red_pixels(&app.capture("linked")?) > 2000);
  let undo = app.send(json!({"op":"undo","token":linked["token"]}))?;
  app.wait(|v| v["token"] == undo["token"])?;
  let undone = settled(&app)?;
  assert_eq!(undone["media_files"]["issues"], 1);
  assert_eq!(undone["media_files"]["group"], "issues");
  assert!(undone["media_files"]["notice"].is_null());
  assert!(undone["error"].is_string());
  let redo = app.send(json!({"op":"redo","token":undo["token"]}))?;
  app.wait(|v| v["token"] == redo["token"])?;
  assert!(settled(&app)?["error"].is_null());
  app.quit()?;

  let after = bytes()?;
  assert!(after.0 == before.0 && after.1 != before.1);
  let reopened = Hidden::open(&dir, &project, 1100, 750, &out)?;
  reopened.send(seek(7, 1))?;
  reopened.send(json!({"op":"compare","revision":start["base"]}))?;
  let compared = reopened.ready()?;
  assert_eq!(compared["token"], redo["token"]);
  assert!(
    compared["comparison_error"]
      .as_str()
      .unwrap()
      .contains("cabin.png")
  );
  reopened.capture("history-offline")?;
  fs::copy(relocated.join("cabin.png"), project.join("cabin.png"))?;
  reopened.send(json!({"op":"media_panel","open":true}))?;
  let restored = settled(&reopened)?;
  assert!(restored["comparison_error"].is_null() && restored["error"].is_null());
  assert_eq!(restored["sides"], 2);
  assert!(after == bytes()?);
  reopened.quit()?;

  fs::rename(relocated.join("cabin.png"), relocated.join("next.png"))?;
  let small = Hidden::open(&dir, &project, 860, 560, &out)?;
  small.send(json!({"op":"media_panel","open":true}))?;
  settled(&small)?;
  small.send(json!({"op":"select_source","id":"cabin"}))?;
  small.send(json!({"op":"preview_match","id":"cabin","path":"moved/next.png"}))?;
  let pinned = settled(&small)?;
  small.send(json!({"op":"scroll_test","at":[730,275],"delta":-204.0}))?;
  small.readback("compact-match")?;
  let other_edit = small.send(json!({"op":"apply","token":pinned["token"],"edits":[
    {"op":"rename","id":"ridge","name":"A new title"}
  ]}))?;
  let changed = small.wait(|v| v["token"] == other_edit["token"])?;
  assert_eq!(changed["reference"], pinned["reference"]);
  assert_eq!(changed["source"], "cabin");
  let repaired=small.send(json!({"op":"relink","token":changed["token"],"id":"cabin","path":"moved/next.png","full":true}))?;
  small.wait(|v| v["token"] == repaired["token"])?;
  let live = settled(&small)?;
  assert!(live["reference"].is_null() && live["error"].is_null());
  assert_eq!(live["source"], "cabin");
  assert_eq!(live["media_files"]["group"], "issues");
  small.quit()
}

#[test]
fn import_mixed_files_with_a_single_human_transaction() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("import")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let start = app.ready()?;
  fs::write(project.join("01-invalid.mp4"), b"broken recording")?;
  for (file, name) in [
    ("sky.png", "02-image.png"),
    ("bells.wav", "03-audio.wav"),
    ("ridge.mp4", "04-video.mp4"),
  ] {
    fs::copy(project.join(file), project.join(name))?;
  }
  // A captured frame or simulated gesture would force a layout in the
  // offscreen harness. Drive the paused viewer through its regular socket.
  app.send(json!({"op":"media_panel","open":true}))?;
  let data = settled(&app)?;
  assert_eq!(data["media_files"]["available"], 6);
  assert_eq!(data["media_files"]["group"], "new");
  let tiles = app.wait(|v| v["file_tiles"] == 6 && v["file_tiles_pending"] == 0)?;
  assert_eq!(tiles["file_tile_errors"], 1);
  for i in 0..4 {
    app.press_control(&format!("media-row-{i}"))?;
  }
  let selected = settled(&app)?;
  assert_eq!(selected["token"], start["token"]);
  assert_eq!(selected["media_files"]["selected"], 4);
  app.capture("new-files")?;
  app.press_control("confirm-import")?;
  let failed = settled(&app)?;
  ensure!(
    failed["media_files"]["error"]
      .as_str()
      .is_some_and(|e| e.matches("01-invalid.mp4").count() == 1),
    "{failed}"
  );
  assert_eq!(failed["token"], start["token"]);
  assert_eq!(failed["library_size"], start["library_size"]);
  app.capture("failed-import")?;
  app.press_control("files-refresh")?;
  settled(&app)?;
  app.press_control("media-row-0")?;
  app.press_control("full-import")?;
  let ready = settled(&app)?;
  ensure!(
    ready["media_files"]["selected"] == 3 && ready["media_files"]["full"] == true,
    "{ready}"
  );
  app.press_control("confirm-import")?;
  let imported = settled(&app)?;
  ensure!(
    imported["media_files"]["linked"] == 11 && imported["library_size"] == 12,
    "{imported}"
  );
  assert_eq!(imported["at"], start["at"]);
  assert_eq!(imported["media_files"]["selected"], 0);
  let events = app.send(json!({"op":"events","after":start["generation"]}))?;
  assert_eq!(events.as_array().unwrap().len(), 1);
  assert_eq!(events[0]["actor"], "human");
  let created = events[0]["changed"].as_array().unwrap();
  assert_eq!(created.len(), 3);
  let mut kinds = Vec::new();
  for id in created {
    let item = app.send(json!({"op":"object","id":id}))?;
    let obj = &item["object"];
    assert!(obj["identity"]["sha256"].is_string());
    kinds.push(obj["media"]["kind"].as_str().unwrap().to_string());
    app.send(json!({"op":"select_source","id":id}))?;
    let source = app.ready()?;
    assert_eq!(source["occurrences"], 0);
    if obj["media"]["kind"] == "audio" {
      assert_eq!(source["source_waveform"], 1100);
    }
  }
  kinds.sort();
  assert_eq!(kinds, ["audio", "image", "video"]);
  let undo = app.send(json!({"op":"undo","token":imported["token"]}))?;
  app.wait(|v| v["token"] == undo["token"])?;
  let undone = settled(&app)?;
  assert_eq!(undone["library_size"], start["library_size"]);
  assert_eq!(undone["media_files"]["available"], 6);
  assert!(undone["source"].is_null());
  let saved = fs::read(project.join("take.changes"))?;
  for i in 0..100 {
    fs::copy(
      project.join("cabin.png"),
      project.join(format!("turn-{i:03}.png")),
    )?;
  }
  app.press_control("files-refresh")?;
  settled(&app)?;
  app.send(json!({"op":"scroll_test","at":[125,323],"delta":-8000.0}))?;
  let last =
    app.wait(|v| v["file_end"] == 106 && v["file_tiles_pending"] == 0 && v["file_tiles"] != 0)?;
  ensure!(
    last["file_tiles"].as_u64().unwrap() < 14,
    "decoded offscreen rows"
  );
  assert_eq!(last["file_tile_errors"], 0);
  let bottom = app.capture("last-files")?;
  let pictures =
    |image: &image::RgbImage| image::imageops::crop_imm(image, 15, 148, 58, 396).to_image();
  ensure!(
    red_pixels(&pictures(&bottom)) > 400,
    "missing file pictures"
  );
  for i in 85..100 {
    fs::copy(
      project.join("sky.png"),
      project.join(format!("turn-{i:03}.png")),
    )?;
  }
  app.press_control("files-refresh")?;
  settled(&app)?;
  app.wait(|v| v["file_end"] == 106 && v["file_tiles_pending"] == 0 && v["file_tiles"] != 0)?;
  let replaced = app.capture("refreshed-files")?;
  assert_eq!(red_pixels(&pictures(&replaced)), 0);
  app.send(json!({"op":"key_test","key":"escape"}))?;
  let library = app.wait(|v| v["media_files"]["open"] == false && v["file_tiles"] == 0)?;
  assert_eq!(library["at"], start["at"]);
  assert!(saved == fs::read(project.join("take.changes"))?);
  app.quit()
}
