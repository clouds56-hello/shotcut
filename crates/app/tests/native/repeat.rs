//! Exercise the real shortcuts, placement clock and private audio sink.
use super::*;
use review_core::Time;

fn key(app: &Hidden, key: &str) -> Result<Value> {
  app.send(json!({"op":"key_test","key":key}))?;
  app.ready()
}

fn check_valley(v: &Value) -> Result<()> {
  let active = &v["shot_loop"];
  assert_eq!(active["sequence"], "film");
  assert_eq!(active["placement"], "valley");
  assert_eq!(active["shot"], "wide");
  assert_eq!(active["span"]["start"], json!(Time::millis(2500)));
  assert_eq!(active["span"]["duration"], json!(Time::millis(3500)));
  for key in ["at", "shown_at", "shown_a_at", "shown_b_at"] {
    if !v[key].is_null() {
      let t: Time = serde_json::from_value(v[key].clone())?;
      ensure!(
        (Time::millis(2500)..Time::seconds(6)).contains(&t),
        "{key} crossed the shot boundary"
      );
    }
  }
  ensure!(v["error"].is_null() && v["audio_warning"].is_null());
  Ok(())
}

#[test]
fn fit_repeat_and_exit_with_the_audio_clock_and_both_monitors() -> Result<()> {
  let (_tmp, project, app) = fixture("repeat-pair", 860, 595)?;
  let before = documents(&project)?;
  app.send(seek(11, 2))?;
  app.send(json!({"op":"compare_base"}))?;
  let start = app.ready()?;
  assert_eq!(start["sides"], 2);
  let repeat = app.click_control("loop-shot")?;
  check_valley(&repeat)?;
  let fit = app.click_control("fit-shot")?;
  for field in ["at", "shown_at", "clock_generation", "token", "compare"] {
    assert_eq!(start[field], fit[field], "{field}");
  }
  let zoom = fit["zoom"].as_f64().context("missing zoom")?;
  let left = fit["timeline_start"].as_f64().context("missing start")?;
  assert!(((2.5 / 9. - left) * zoom - 0.1).abs() < 0.001);
  assert!(((6. / 9. - left) * zoom - 0.9).abs() < 0.001);
  assert_eq!(key(&app, "0")?["zoom"], 1.);
  assert_eq!(key(&app, "shift-0")?["zoom"], fit["zoom"]);
  app.capture("narrow")?;
  assert!(key(&app, "shift-l")?["shot_loop"].is_null());
  check_valley(&key(&app, "shift-l")?)?;

  let playing = app.send(json!({"op":"play"}))?;
  let generation = playing["clock_generation"].clone();
  let deadline = Instant::now() + Duration::from_secs(15);
  loop {
    let v = app.view()?;
    check_valley(&v)?;
    assert_eq!(v["sides"], 2);
    assert_eq!(v["playing"], true);
    assert_eq!(v["audio_clock"], true);
    assert_eq!(v["timeline_start"], fit["timeline_start"]);
    if v["clock_generation"] != generation && v["preparing_playback"] == false {
      break;
    }
    ensure!(Instant::now() < deadline, "playback did not wrap");
    thread::sleep(Duration::from_millis(30));
  }
  app.send(json!({"op":"pause"}))?;
  check_valley(&app.ready()?)?;
  let whole = key(&app, "l")?;
  assert_eq!(whole["looping"], true);
  assert!(whole["shot_loop"].is_null());
  assert_eq!(key(&app, "shift-l")?["looping"], false);
  assert_eq!(key(&app, "shift-l")?["looping"], true);
  assert_eq!(key(&app, "l")?["looping"], false);
  app.send(json!({"op":"loop_shot","enabled":true}))?;
  app.send(seek(143, 24))?;
  check_valley(&app.ready()?)?;
  let outside = key(&app, "right")?;
  assert_eq!(outside["placement"], "passengers");
  assert!(outside["shot_loop"].is_null());
  app.send(seek(4, 1))?;
  assert!(app.ready()?["shot_loop"].is_null());
  assert_eq!(before, documents(&project)?);
  app.quit()
}

#[test]
fn a_repeated_placement_follows_a_move_but_never_jumps_to_another_use() -> Result<()> {
  let (_tmp, project, app) = fixture("repeat-twice", 1250, 750)?;
  app.ready()?;
  let make = |ids: &[&str]| super::order::assembly(ids);
  let update = |edits| super::order::update(&app, edits);
  update(json!([{"op":"create","id":"twice","name":"Twice","object":make(&["one","two"])}]))?;
  app.send(json!({"op":"select_sequence","id":"twice"}))?;
  app.send(seek(3, 1))?;
  let before = documents(&project)?;
  let armed = key(&app, "shift-l")?;
  assert_eq!(armed["shot_loop"]["placement"], "two");
  app.send(json!({"op":"select_source","id":"summit"}))?;
  assert!(app.ready()?["shot_loop"].is_null());
  assert!(app.send(json!({"op":"fit_shot"})).is_err());
  assert!(app.send(json!({"op":"loop_shot","enabled":true})).is_err());
  app.send(json!({"op":"select_source","id":null}))?;
  assert_eq!(app.ready()?["shot_loop"], armed["shot_loop"]);
  app.send(json!({"op":"select_sequence","id":"film"}))?;
  assert!(app.ready()?["shot_loop"].is_null());
  app.send(json!({"op":"select_sequence","id":"twice"}))?;
  assert_eq!(app.ready()?["shot_loop"], armed["shot_loop"]);
  assert_eq!(before, documents(&project)?);

  let moved = update(json!([{"op":"replace","id":"twice","object":make(&["two","one"])}]))?;
  assert_eq!(moved["shot_loop"]["placement"], "two");
  assert_eq!(moved["shot_loop"]["span"]["start"], json!(Time::ZERO));
  assert_eq!(moved["at"], json!(Time::millis(500)));
  let removed = update(json!([{"op":"replace","id":"twice","object":make(&["one"])}]))?;
  assert!(removed["shot_loop"].is_null());
  let restored = update(json!([{"op":"replace","id":"twice","object":make(&["two","one"])}]))?;
  assert!(restored["shot_loop"].is_null());
  app.quit()
}

#[test]
fn repeating_the_outgoing_side_covers_its_own_dissolve_and_honors_an_explicit_side_change()
-> Result<()> {
  let (_tmp, project, app) = fixture("repeat-join", 1310, 740)?;
  let edited = app.send(super::transitions::overlap(&app.ready()?["token"]))?;
  app.wait(|v| v["token"] == edited["token"])?;
  let before = documents(&project)?;
  app.send(seek(1, 1))?;
  key(&app, "3")?;
  let start = key(&app, "shift-l")?;
  assert_eq!(start["shot_loop"]["placement"], "dawn");
  app.send(seek(2, 1))?;
  let outgoing = app.ready()?;
  assert_eq!(outgoing["transition"]["inspecting"], "dawn");
  assert_eq!(outgoing["shot_loop"], start["shot_loop"]);
  assert_eq!(
    outgoing["shot_loop"]["span"]["duration"],
    json!(Time::millis(2500))
  );
  app.send(json!({"op":"inspect_transition","placement":"valley"}))?;
  assert!(app.ready()?["shot_loop"].is_null());
  let incoming = key(&app, "shift-l")?;
  assert_eq!(incoming["shot_loop"]["placement"], "valley");
  assert_eq!(
    incoming["shot_loop"]["span"]["start"],
    json!(Time::millis(1500))
  );
  app.send(seek(19, 4))?;
  let exit = app.ready()?;
  assert_eq!(exit["transition"]["inspecting"], "valley");
  assert_eq!(incoming["shot_loop"], exit["shot_loop"]);
  app.send(json!({"op":"reset_preview"}))?;
  assert!(app.ready()?["shot_loop"].is_null());
  assert_eq!(before, documents(&project)?);
  app.quit()
}
