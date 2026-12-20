use super::*;
use review_core::Time;

fn click(app: &Hidden, key: &str) -> Result<Value> {
  let view = app.wait(|v| v["inspector_rows"]["links"][key].is_array())?;
  app.send(json!({"op":"pointer_test","from":view["inspector_rows"]["links"][key]}))?;
  app.ready()
}

#[test]
fn trace_a_pass_and_monitor_the_audible_side_under_live_changes() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_mix(&project)?;
  let out = capture_directory("mix")?;
  let docs = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let before = docs()?;
  let app = Hidden::open(&dir, &project, 1512, 1000, &out)?;
  let ms = Time::millis;
  let seek_ms = |at| app.send(json!({"op":"seek","at":ms(at)}));
  let mix = |id: &str| app.send(json!({"op":"mixer_panel","open":true,"placement":id}));
  seek_ms(3000)?;
  let first = app.ready()?;
  assert_eq!(first["mixer"]["tracks"], 4);
  assert_eq!(first["mixer"]["lanes"], 3);
  assert_eq!(first["mixer"]["analyzed"], 4);
  let measure = |token: &Value| {
    app
      .send(json!({"op":"measure_audio","sequence":"film","from":{"kind":"working","token":token}}))
  };
  let report = measure(&first["token"])?;
  assert_eq!(
    report["report"]["before_clamp"]["peak"],
    first["mixer"]["peak"]
  );
  assert_eq!(report["report"]["output"]["over"], json!([0, 0]));
  assert_eq!(report["report"]["before_clamp"]["over"], json!([0, 0]));
  assert_eq!(report["report"]["output"]["samples"], 432000);
  app.capture("picture")?;
  let opened = click(&app, "timeline-mix")?;
  assert_eq!(opened["mixer"]["open"], true);
  assert_eq!(opened["mixer"]["selection"], "music");
  assert_eq!(opened["mixer"]["active"].as_array().unwrap().len(), 3);
  app.capture("music")?;
  let tower = mix("tower")?;
  assert_eq!(
    tower["mixer"]["selected_peak"],
    report["report"]["placements"]["tower"]["peak"]
  );
  app.capture("tower")?;
  let left = click(&app, "prev-sound-key")?;
  assert_eq!(left["at"], json!(ms(2425)));
  let right = click(&app, "next-sound-key")?;
  assert_eq!(right["at"], json!(ms(3500)));
  let solo = click(&app, "solo-selected")?;
  assert_eq!(solo["mixer"]["solo"], "tower");
  app.capture("solo")?;
  let clip = click(&app, "inspect-sound")?;
  assert_eq!(clip["at"], json!(ms(1750)));
  assert_eq!(clip["source"], "pass");
  assert!(clip["mixer"]["solo"].is_null());
  let original = click(&app, "clip-original")?;
  assert_eq!(original["at"], json!(ms(2000)));
  assert_eq!(original["source"], "rollers");
  app.capture("original")?;
  app.send(json!({"op":"source_back"}))?;
  app.send(json!({"op":"source_back"}))?;
  let restored = app.ready()?;
  assert_eq!(restored["at"], right["at"]);
  assert_eq!(restored["mixer"]["selection"], "tower");
  assert!(restored["mixer"]["solo"].is_null());
  let direct = click(&app, "inspect-recording")?;
  assert_eq!(direct["at"], original["at"]);
  assert_eq!(direct["source"], original["source"]);
  app.send(json!({"op":"source_back"}))?;
  mix("music")?;
  seek_ms(8100)?;
  let end = click(&app, "next-sound-key")?;
  assert_eq!(end["at"], json!(Time::new(431999, 48000)?));
  let previous = click(&app, "prev-sound-key")?;
  assert_eq!(previous["at"], json!(ms(7170)));
  seek_ms(1000)?;
  app.send(json!({"op":"compare","revision":first["base"]}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.send(json!({"op":"audition","side":"a"}))?;
  app.send(json!({"op":"solo_sound","placement":"music"}))?;
  let a = app.ready()?;
  assert_eq!(a["mixer"]["side"], "a");
  assert_eq!(a["mixer"]["solo"], "music");
  assert_eq!(
    a["mixer"]["selected_peak"],
    report["report"]["placements"]["music"]["peak"]
  );
  app.capture("compare")?;
  assert_eq!(docs()?, before);
  app.send(json!({"op":"play"}))?;
  let heard = app.wait(|v| v["mixer"]["levels"][0].as_f64().is_some_and(|n| n > 0.01))?;
  let edit = app.send(json!({"op":"apply","token":first["token"],"edits":[
    {"op":"set_mix","id":"film","placement":"music","balance":1.,"gain":0.25}
  ]}))?;
  let live = app.wait(|v| v["token"] == edit["token"] && v["waveform_pending"] == false)?;
  assert_eq!(live["clock_generation"], heard["clock_generation"]);
  assert_eq!(live["mixer"]["solo"], "music");
  assert_eq!(live["mixer"]["side"], "a");
  let after = docs()?;
  let b = app.send(json!({"op":"audition","side":"b"}))?;
  assert!(b["mixer"]["solo"].is_null());
  assert_eq!(b["mixer"]["side"], "b");
  assert_eq!(b["playing"], true);
  app.send(json!({"op":"solo_sound","placement":"music"}))?;
  let ear = app.wait(|v| v["mixer"]["levels"][1].as_f64().is_some_and(|n| n > 0.005))?;
  assert_eq!(ear["mixer"]["levels"][0], 0.);
  assert_eq!(ear["mixer"]["selected_peak"][0], 0.);
  app.readback("playing")?;
  let full = app.send(json!({"op":"mixer_panel","open":false}))?;
  assert!(full["mixer"]["solo"].is_null());
  app.wait(|v| v["mixer"]["levels"][0].as_f64().is_some_and(|n| n > 0.002))?;
  app.send(json!({"op":"pause"}))?;
  ensure!(measure(&first["token"]).is_err());
  let latest = measure(&edit["token"])?;
  assert_eq!(latest["report"]["placements"]["music"]["peak"][0], 0.);
  assert!(
    app
      .send(json!({"op":"solo_sound","placement":"absent"}))
      .is_err()
  );
  assert_eq!(docs()?, after);
  drop(app);
  let app = Hidden::open(&dir, &project, 990, 670, &out)?;
  app.send(seek(3, 1))?;
  app.send(json!({"op":"mixer_panel","open":true,"placement":"tower"}))?;
  app.capture("compact")?;
  // Both wheel passes occupy A3. Click the later pass in the timeline,
  // below the visible end of the compact inspector list.
  app.send(json!({"op":"pointer_test","from":[732,618]}))?;
  let far = app.ready()?;
  assert_eq!(far["mixer"]["selection"], "return");
  assert_eq!(far["mixer"]["solo"], Value::Null);
  app.wait(|v| v["inspector_rows"]["links"]["solo-selected"].is_array())?;
  app.capture("second-pass")?;
  app.send(seek(3, 1))?;
  app.send(json!({"op":"mixer_panel","open":true,"placement":"tower"}))?;
  app.wait(|v| v["inspector_rows"]["links"]["inspect-recording"].is_array())?;
  app.send(json!({"op":"timeline","zoom":4.,"start":0.2}))?;
  app.capture("zoom")?;
  assert_eq!(docs()?, after);
  Ok(())
}
