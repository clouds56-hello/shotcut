use super::*;
use uuid::Uuid;

fn wait_for(app: &Hidden, id: &Value) -> Result<Value> {
  let limit = Instant::now() + Duration::from_secs(24);
  loop {
    let status = app.send(json!({"op":"import_status","job":id}))?;
    if matches!(
      status["phase"].as_str(),
      Some("completed" | "failed" | "cancelled")
    ) {
      return Ok(status);
    }
    ensure!(Instant::now() < limit, "Import did not end {status}");
    thread::sleep(Duration::from_millis(25));
  }
}

#[test]
fn live_agent_imports_can_be_resumed_cancelled_and_undone_without_taking_the_view() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("live-import")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let art = project.join("art");
  fs::create_dir(&art)?;
  let frame = |n: usize| art.join(format!("wave_{n:04}.png"));
  fs::copy(project.join("cabin.png"), frame(1))?;
  for n in 2..=8 {
    fs::hard_link(frame(1), frame(n))?;
  }
  // Keep a separate still selected by the human during the remote change.
  fs::copy(project.join("sky.png"), project.join("chosen.png"))?;
  let docs = || -> Result<_> {
    Ok((
      fs::read(project.join("first-light.review"))?,
      fs::read(project.join("take.changes"))?,
    ))
  };
  let original = docs()?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  app.send(seek(4, 1))?;
  app.send(json!({"op":"media_panel","open":true}))?;
  app.wait(|v| v["media_files"]["checked"] == true)?;
  app.send(json!({"op":"key_test","key":"cmd-f"}))?;
  app.send(json!({"op":"text_test","text":"chosen"}))?;
  app.wait(|v| v["media_files"]["matches"] == 1)?;
  let before = app.click_control("media-row-0")?;
  assert_eq!(before["media_files"]["selected"], 1);
  assert_eq!(before["media_files"]["linked"], 0);
  assert_eq!(before["media_files"]["totals"]["linked"], 8);
  let token = &before["token"];
  let start = |n: usize, job: Uuid| {
    app.send(json!({
      "op":"start_import","token":token,"job":job,
      "items":[{"id":"waves","name":"Waves","path":"art/wave_0001.png",
        "frames":{"count":n,"frame_duration":{"ticks":1,"scale":24}}}]
    }))
  };
  let job = Uuid::new_v4();
  fs::rename(frame(4), dir.join("held.png"))?;
  let first = start(8, job)?;
  assert_eq!(first["actor"], "agent");
  assert_eq!(first["job"], json!(job));
  let failed = wait_for(&app, &first["job"])?;
  assert_eq!(failed["phase"], "failed");
  assert_eq!(failed["error"]["code"], "media_error");
  ensure!(
    failed["error"]["message"]
      .as_str()
      .unwrap()
      .contains("wave_0004.png")
  );
  assert!(start(8, job).is_err());
  assert!(
    app
      .send(json!({"op":"cancel_import","job":Uuid::new_v4()}))
      .is_err()
  );
  fs::rename(dir.join("held.png"), frame(4))?;
  let renders = dir.join("busy");
  fs::create_dir(&renders)?;
  // The same compressed picture is cheap to store and still has to be decoded.
  let total = 768;
  for n in 1..=total {
    fs::hard_link(project.join("sky.png"), renders.join(format!("{n:04}.png")))?;
  }
  fs::rename(&renders, project.join("busy"))?;
  let long = app.send(json!({"op":"start_import","token":token,"items":[{
    "id":"busy","name":"Clouds","path":"busy/0001.png",
    "frames":{"count":total,"frame_duration":{"ticks":1,"scale":24}}
  }]}))?;
  let running = app.wait(|v| {
    v["media_files"]["import_progress"]["checked"]
      .as_u64()
      .is_some_and(|n| n > 0)
  })?;
  assert_eq!(
    running["media_files"]["import_progress"]["job"],
    long["job"]
  );
  assert_eq!(running["media_files"]["import_progress"]["total"], total);
  app.capture("running")?;
  let stop = json!({"op":"cancel_import","job":long["job"]});
  assert_eq!(app.send(stop.clone())?["accepted"], true);
  assert_eq!(wait_for(&app, &long["job"])?["phase"], "cancelled");
  assert_eq!(app.send(stop)?["accepted"], true);
  assert_eq!(app.view()?["token"], *token);
  ensure!(docs()? == original);
  let retry = start(8, Uuid::new_v4())?;
  let finished = wait_for(&app, &retry["job"])?;
  assert_eq!(finished["phase"], "completed", "{finished}");
  assert_eq!(finished["total"], 8);
  assert_eq!(finished["checked"], 8);
  assert_eq!(finished["items"], 1);
  assert_eq!(
    app.send(json!({"op":"cancel_import","job":retry["job"]}))?["accepted"],
    false
  );
  let after = app.wait(|v| {
    v["token"] == finished["result"]["token"]
      && v["media_files"]["checked"] == true
      && v["media_files"]["progress"].is_null()
  })?;
  for key in ["at", "sequence", "placement", "mode", "source"] {
    assert_eq!(before[key], after[key], "{key}");
  }
  for key in [
    "open",
    "group",
    "query",
    "selected",
    "matches",
    "linked",
    "outside_filter",
  ] {
    assert_eq!(
      before["media_files"][key], after["media_files"][key],
      "{key}"
    );
  }
  ensure!(after["media_files"]["error"].is_null());
  // The remote change updates the denominator while the filter stays active.
  assert_eq!(after["media_files"]["totals"]["linked"], 9);
  assert_eq!(after["media_files"]["linked"], 0);
  assert_eq!(after["library_totals"]["assets"], 10);
  let originals = || -> Result<usize> {
    Ok(
      app.send(json!({"op":"media_report"}))?["report"]["sources"]
        .as_object()
        .unwrap()
        .len(),
    )
  };
  assert_eq!(originals()?, 9);
  app.capture("applied")?;
  assert_eq!(app.send(json!({"op":"import_status","job":job}))?, failed);
  let events = app.send(json!({"op":"events","after":before["generation"]}))?;
  assert_eq!(events.as_array().unwrap().len(), 1);
  assert_eq!(events[0]["actor"], "agent");
  let stale = start(8, Uuid::new_v4())?;
  let stale = wait_for(&app, &stale["job"])?;
  assert_eq!(stale["phase"], "failed");
  assert_eq!(stale["error"]["code"], "stale_working_copy");
  assert_eq!(stale["error"]["current"], after["token"]);
  assert_eq!(app.view()?["token"], after["token"]);
  let undone = app.send(json!({"op":"undo","token":after["token"]}))?;
  let restored =
    app.wait(|v| v["token"] == undone["token"] && v["media_files"]["checked"] == true)?;
  assert_eq!(restored["media_files"]["query"], "chosen");
  assert_eq!(restored["media_files"]["selected"], 1);
  assert_eq!(originals()?, 8);
  assert_eq!(restored["media_files"]["totals"]["linked"], 8);
  assert_eq!(restored["library_totals"]["assets"], 9);
  let hits = app.send(json!({"op":"find_sources","query":"Waves"}))?;
  assert_eq!(hits["total"], 0);
  app.quit()
}
