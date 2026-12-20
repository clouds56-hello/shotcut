use super::*;

#[test]
fn compare_the_order_without_stretching_a_shorter_or_silent_edit() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("comparison")?;
  let project = dir.join("sample");
  review_demo::create_spatial(&project)?;
  let files =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let start = app.ready()?;
  let original = app.send(json!({"op":"object","id":"film"}))?["object"].clone();
  let mut short = original.clone();
  short["shots"] = json!([{"id":"follow","shot":"passing"},{"id":"alternate","shot":"arrival"}]);
  short["audio"] = json!([]);
  let replace = |token: &Value, film: &Value| {
    app.send(
      json!({"op":"apply","token":token,"edits":[{"op":"replace","id":"film","object":film}]}),
    )
  };
  let edited = replace(&start["token"], &short)?;
  app.wait(|v| v["token"] == edited["token"])?;
  let before = files();
  app.send(seek(1, 1))?;
  app.send(json!({"op":"compare_base"}))?;
  let matched = app.wait(|v| v["ready"] == true && v["sides"] == 2)?;
  assert_eq!(matched["alignment"], "placement");
  assert_eq!(matched["placement"], "follow");
  assert_eq!(matched["a_placement"], "follow");
  assert_eq!(matched["a_at"], seek(4, 1)["at"]);
  assert_eq!(matched["duration"], seek(6, 1)["at"]);
  app.capture("same-shot")?;
  app.send(seek(4, 1))?;
  let added = app.ready()?;
  assert_eq!(added["a_gap"], "no_placement");
  assert!(added["comparison_error"].is_null());
  app.capture("new-placement")?;
  app.send(json!({"op":"pointer_test","from":[475,385]}))?;
  let timed = app.ready()?;
  assert_eq!(timed["a_at"], timed["sequence_at"]);
  assert_eq!(timed["duration"], seek(9, 1)["at"]);
  assert_eq!(timed["a_placement"], "follow");
  assert_eq!(timed["placement"], "alternate");
  assert_eq!(timed["waveform"], 0);
  assert!(timed["reference_waveform"].as_u64().unwrap() > 100);
  assert!(timed["reference_strip"].as_u64().unwrap() > 6);
  assert_eq!(timed["audition"], "b");
  app.send(json!({"op":"audition","side":"a"}))?;
  let view = app.capture("order")?;
  // The two strips show the same material in a different order. A close
  // view of the red lift should be brighter in the opposite half of each.
  let count = |x, y| red_pixels(&image::imageops::crop_imm(&view, x, y, 395, 28).to_image());
  assert!(count(545, 679) > count(125, 679));
  assert!(count(125, 740) > count(545, 740));
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["audio_clock"] == true && v["audio_peak"].as_f64().is_some_and(|p| p > 0.001))?;
  let silent = app.send(json!({"op":"audition","side":"b"}))?;
  assert_eq!(silent["audio_clock"], false);
  assert_eq!(silent["playing"], true);
  app.send(json!({"op":"pause"}))?;
  app.send(json!({"op":"audition","side":"a"}))?;
  app.send(seek(7, 1))?;
  for mode in ["scene", "canvas", "camera"] {
    app.send(json!({"op":"mode","mode":mode}))?;
    let tail = app.ready()?;
    assert!(tail["placement"].is_null() && tail["shot"].is_null());
    assert_eq!(tail["b_gap"], "end");
    assert_eq!(tail["a_placement"], "pull-back");
    assert!(tail["comparison_error"].is_null());
  }
  app.capture("short-b")?;
  app.send(json!({"op":"timeline","zoom":4.,"start":0.75}))?;
  app.send(json!({"op":"audition","side":"b"}))?;
  app.capture("zoom-tail")?;
  let shot = app.wait(|v| v["inspector_rows"]["links"]["align-placement"].is_array())?;
  app
    .send(json!({"op":"pointer_test","from":shot["inspector_rows"]["links"]["align-placement"]}))?;
  let returned = app.ready()?;
  assert_eq!(returned["placement"], "alternate");
  assert!(returned["b_gap"].is_null());
  assert_eq!(returned["reference_strip"], 0);
  assert_eq!(returned["duration"], seek(6, 1)["at"]);
  app.send(json!({"op":"history_panel","open":true}))?;
  app.wait(|v| v["changes"]["count"].as_u64().unwrap_or_default() > 0)?;
  app.send(
    json!({"op":"inspect_change","at":{"object":"film","part":"placement","item":"pull-back"}}),
  )?;
  app.wait(|v| v["changes"]["reference_destinations"] == 1)?;
  app.capture("removed")?;
  click_destination(&app)?;
  let restored = app.ready()?;
  assert_eq!(restored["a_placement"], "pull-back");
  assert_eq!(restored["b_gap"], "end");
  assert_eq!(restored["alignment"], "timeline");
  app.send(json!({"op":"history_panel","open":false}))?;
  assert!(before == files());

  let mut long = original.clone();
  long["shots"]
    .as_array_mut()
    .unwrap()
    .push(json!({"id":"again","shot":"passing"}));
  let longer = replace(&edited["token"], &long)?;
  app.wait(|v| v["token"] == longer["token"])?;
  let after = files();
  app.send(json!({"op":"timeline","zoom":1.,"start":0.}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.send(seek(10, 1))?;
  let tail = app.ready()?;
  assert_eq!(tail["a_gap"], "end");
  assert_eq!(tail["placement"], "again");
  assert!(tail["comparison_error"].is_null());
  app.send(json!({"op":"audition","side":"a"}))?;
  app.capture("short-a")?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["audio_clock"] == true && v["at"] != tail["at"])?;
  assert_eq!(app.view()?["audio_peak"], 0.);
  app.send(json!({"op":"compare","revision":null}))?;
  let finished = app.send(json!({"op":"pause"}))?;
  assert!(finished["alignment"].is_null() && finished["audition"].is_null());
  assert!(after == files());
  app.quit()
}

fn click_destination(app: &Hidden) -> Result<()> {
  let state = app.wait(|v| {
    v["inspector_rows"]["links"]["first-destination"].is_array() && v["changes"]["pending"] == false
  })?;
  app.send(
    json!({"op":"pointer_test","from":state["inspector_rows"]["links"]["first-destination"]}),
  )?;
  Ok(())
}

#[test]
fn a_removed_sequence_plays_from_history_and_restores_the_live_bookmark() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("earlier-film")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let files =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let app = Hidden::open(&dir, &project, 960, 680, &out)?;
  let start = app.ready()?;
  let original = app.send(json!({"op":"object","id":"film"}))?["object"].clone();
  let edited = app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"remove","id":"film"},
    {"op":"create","id":"new","name":"New edit","object":original}
  ]}))?;
  app.wait(|v| v["token"] == edited["token"])?;
  app.send(seek(4, 1))?;
  let live = app.ready()?;
  assert_eq!(live["sequence"], "new");
  let before = files();
  app.send(json!({"op":"history_panel","open":true}))?;
  app.send(json!({"op":"compare_base"}))?;
  let absent = app.wait(|v| v["changes"]["count"] == 2 && v["ready"] == true)?;
  assert_eq!(absent["a_gap"], "no_sequence");
  app.send(json!({"op":"inspect_change","at":{"object":"film","part":"object"}}))?;
  app.wait(|v| v["changes"]["reference_destinations"] == 3)?;
  app.capture("deleted-sequence")?;
  click_destination(&app)?;
  let earlier = app.ready()?;
  assert_eq!(earlier["sequence"], "film");
  assert_eq!(earlier["reference_only"], true);
  assert_eq!(earlier["b_gap"], "no_sequence");
  assert_eq!(earlier["a_placement"], "dawn");
  assert_eq!(earlier["audition"], "a");
  assert!(
    app
      .send(json!({"op":"compare_by","mode":"placement"}))
      .is_err()
  );
  app.capture("in-history")?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["audio_clock"] == true && v["at"] != earlier["at"])?;
  assert!(before == files());
  let update = app.send(json!({"op":"apply","token":edited["token"],"edits":[
    {"op":"reorder","id":"new","order":["passengers","dawn","valley"]}
  ]}))?;
  let again = app.wait(|v| v["token"] == update["token"])?;
  assert_eq!(again["sequence"], "film");
  assert_eq!(again["playing"], true);
  let after = files();
  app.send(json!({"op":"pause"}))?;
  app.send(json!({"op":"compare","revision":null}))?;
  let revived = app.ready()?;
  assert_eq!(revived["sequence"], "new");
  assert_eq!(revived["placement"], live["placement"]);
  assert_eq!(revived["local"], live["local"]);
  assert_ne!(revived["at"], live["at"]);
  assert_eq!(revived["reference_only"], false);
  assert!(after == files());
  app.quit()
}
