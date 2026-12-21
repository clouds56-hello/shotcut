use super::*;

#[test]
fn lost_position_updates_do_not_park_a_healthy_pair_or_outlive_a_seek() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let docs = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let before = docs();
  let out = capture_directory("position-gap")?;
  let app = Hidden::open(&dir, &project, 1170, 770, &out)?;
  let initial = app.ready()?;
  let delay = |blocked| app.send(json!({"op":"delay_position_test","blocked":blocked}));
  let time = |v: &Value| -> review_core::Time { serde_json::from_value(v["at"].clone()).unwrap() };
  assert!(delay(true).is_err());
  app.send(json!({"op":"compare","revision":initial["base"]}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.wait(|v| v["ready"] == true && v["sides"] == 2)?;
  app.send(json!({"op":"start_trace","capacity":1024}))?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| {
    v["audio_clock"] == true
      && time(v) >= review_core::Time::millis(400)
      && v["audio_queued"].as_u64() > Some(12000)
      && v["ready"] == true
  })?;
  let start = delay(true)?;
  // Let the sink keep consuming scheduled audio while the window
  // misses several notifications. The prediction itself is bounded.
  thread::sleep(Duration::from_millis(190));
  let bounded = app.wait(|v| v["ready"] == true && time(v) > time(&start))?;
  let delta = time(&bounded).sample_since(time(&start))?;
  ensure!(
    delta <= review_core::Time::millis(145),
    "clock ran beyond its horizon: {delta:?}"
  );
  assert_eq!(bounded["shown_at"], bounded["at"]);
  assert_eq!(bounded["audio_buffering"], false);
  thread::sleep(Duration::from_millis(80));
  let frozen = app.view()?;
  assert_eq!(frozen["at"], bounded["at"]);
  assert_eq!(frozen["a_at"], frozen["at"]);
  assert_eq!(frozen["audio_rebuffers"], 0);
  assert_eq!(frozen["clock_generation"], start["clock_generation"]);
  delay(false)?;
  let running = app.wait(|v| time(v) > time(&frozen) && v["ready"] == true)?;
  assert_eq!(running["audio_rebuffers"], 0);
  assert_eq!(running["audio_clock"], true);
  assert_eq!(running["clock_generation"], frozen["clock_generation"]);
  delay(true)?;
  app.send(seek(5, 1))?;
  let after = app.wait(|v| time(v) >= review_core::Time::millis(5350) && v["ready"] == true)?;
  assert_ne!(after["clock_generation"], start["clock_generation"]);
  assert_eq!(after["audio_clock"], true);
  assert_eq!(after["audio_rebuffers"], 0);
  assert_eq!(after["audio_buffering"], false);
  assert_eq!(after["at"], after["a_at"]);
  app.send(json!({"op":"pause"}))?;
  let paused = app.ready()?;
  app.capture("resumed")?;
  let log = app.send(json!({"op":"finish_trace"}))?;
  let paints = log["paints"].as_array().unwrap();
  for side in [true, false] {
    let frames = paints
      .iter()
      .filter(|p| {
        p["reference"] == side && p["playing"] == true && p["clock"] == start["clock_generation"]
      })
      .collect::<Vec<_>>();
    assert!(
      frames
        .iter()
        .any(|p| p["dispatch"]["projected_samples"].as_u64().unwrap() >= 2400)
    );
    assert!(
      frames
        .iter()
        .any(|p| p["dispatch"]["pulse_gap_us"].as_u64().unwrap() >= 165_000)
    );
    assert!(
      frames
        .iter()
        .all(|p| p["dispatch"]["projected_samples"].as_u64().unwrap() <= 4800)
    );
    assert!(
      frames
        .windows(2)
        .all(|pair| pair[0]["slot"].as_u64() <= pair[1]["slot"].as_u64())
    );
  }
  assert_eq!(paused["token"], initial["token"]);
  assert!(before == docs());
  app.quit()
}

#[test]
fn a_short_final_buffer_can_stop_or_loop_and_drops_the_old_estimate() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let docs = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let before = docs();
  let out = capture_directory("audio-tail")?;
  let app = Hidden::open(&dir, &project, 1100, 740, &out)?;
  let time = |v: &Value| -> review_core::Time { serde_json::from_value(v["at"].clone()).unwrap() };
  let first = app.ready()?;
  app.send(json!({"op":"loop","enabled":false}))?;
  app.send(seek(212, 24))?;
  app.ready()?;
  let short = app.send(json!({"op":"play"}))?;
  assert_eq!(short["audio_clock"], true);
  let ended = app.wait(|v| v["playing"] == false && v["ready"] == true)?;
  assert_eq!(ended["at"], seek(215, 24)["at"]);
  assert_eq!(ended["shown_at"], ended["at"]);
  assert!(ended["audio_warning"].is_null());
  app.send(seek(203, 24))?;
  app.send(json!({"op":"loop","enabled":true}))?;
  app.ready()?;
  let looping = app.send(json!({"op":"play"}))?;
  app.send(json!({"op":"delay_position_test","blocked":true}))?;
  // The end is a real sink reading. A notification gap may not start
  // the next loop early, nor may it suppress that final position.
  let restart = app.wait(|v| {
    v["clock_generation"] != looping["clock_generation"]
      && time(v) < review_core::Time::seconds(2)
      && time(v) > review_core::Time::millis(160)
  })?;
  assert_eq!(restart["audio_clock"], true);
  assert_eq!(restart["playing"], true);
  assert!(restart["audio_warning"].is_null());
  let quiet = app.send(json!({"op":"mute","muted":true}))?;
  app.wait(|v| time(v) > time(&quiet) && v["audio_clock"] == false)?;
  let audible = app.send(json!({"op":"mute","muted":false}))?;
  app.wait(|v| time(v) > time(&audible) && v["audio_clock"] == true)?;
  app.send(json!({"op":"pause"}))?;
  let held = app.ready()?;
  assert_eq!(held["token"], first["token"]);
  assert_eq!(held["at"], held["shown_at"]);
  assert!(before == docs());
  app.quit()
}
