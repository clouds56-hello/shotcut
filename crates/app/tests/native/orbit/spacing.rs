use super::*;

#[test]
fn temporary_layer_spacing_survives_review_without_changing_the_film() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_motion(&project)?;
  let out = capture_directory("layer-spacing")?;
  let files =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let original = files();
  let app = Hidden::open(&dir, &project, 1360, 855, &out)?;
  let key = |value: &str| app.send(json!({"op":"key_test","key":value}));
  let spread = |amount: f64| app.send(json!({"op":"spread_layers","amount":amount}));
  let pose = || app.send(json!({"op":"pose","scene":"downhill","at":{"ticks":9,"scale":2}}));
  app.send(seek(7, 1))?;
  let base = app.ready()?;
  let rig = pose()?;
  let movie = app.capture("movie")?;
  assert!(spread(1.).is_err());
  key("3")?;
  let closed = app.ready()?;
  let slots = closed["shown_stack_slots"]["b"].as_u64().unwrap();
  assert!(slots > 3);
  let packed = app.capture("packed")?;
  assert!(spread(2.1).is_err() && spread(-0.01).is_err());
  let open = app.click_control("spread-layers")?;
  check_pose(&open);
  assert_eq!(open["observer"]["spread"], 1.);
  assert_eq!(open["at"], base["at"]);
  assert!(monitor_distance(&packed, &app.capture("spread")?) > 1.);
  let button = &open["inspector_rows"]["links"]["spread-layers"];
  app.send(json!({"op":"scroll_test","at":button,"delta":70.}))?;
  let wheel = app.ready()?;
  check_pose(&wheel);
  assert_ne!(wheel["shown_observer"]["spread"], 1.);
  assert_eq!(wheel["observer"]["zoom"], open["observer"]["zoom"]);
  key("x")?;
  assert_eq!(app.ready()?["observer"], closed["observer"]);
  assert!(monitor_distance(&packed, &app.capture("packed-again")?) < 0.4);
  spread(1.25)?;
  let hide = |mode: &str| {
    app.send(json!({"op":"preview_layer","owner":"downhill","layer":"lead-skis","mode":mode}))
  };
  for mode in ["hidden", "shown", "solo", "clear_solo"] {
    hide(mode)?;
    let v = app.ready()?;
    assert_eq!(v["shown_stack_slots"]["b"], slots);
    assert_eq!(v["observer"]["spread"], 1.25);
  }
  app.send(json!({"op":"reset_preview"}))?;
  assert_eq!(app.ready()?["observer"]["spread"], 0.);
  spread(1.)?;
  key("1")?;
  ensure!(monitor_distance(&movie, &app.capture("movie-again")?) < 0.4);
  key("3")?;
  assert_eq!(app.ready()?["shown_observer"]["spread"], 1.);
  let log = app.send(json!({"op":"history"}))?;
  app.send(json!({"op":"compare","revision":log["checkpoints"]["assembly"]}))?;
  let pair = app.ready()?;
  assert_eq!(pair["sides"], 2);
  app.send(json!({"op":"play"}))?;
  let start = app.wait(|v| v["playing"] == true)?;
  let generation = &start["clock_generation"];
  spread(0.65)?;
  app.send(json!({"op":"orbit","yaw":-55.,"pitch":13.,"zoom":1.15}))?;
  let running = app.wait(|v| {
    v["playing"] == true
      && v["shown_observer"]["spread"]
        .as_f64()
        .is_some_and(|amount| (amount - 0.65).abs() < 1e-6)
      && v["shown_observer"]["yaw"] == -55.
  })?;
  assert_eq!(&running["clock_generation"], generation);
  app.send(json!({"op":"pause"}))?;
  let end = app.ready()?;
  assert_eq!(end["token"], base["token"]);
  assert_eq!(end["dirty"], false);
  assert_eq!(pose()?, rig);
  assert_eq!(app.send(json!({"op":"history"}))?, log);
  ensure!(original == files());
  Ok(())
}
