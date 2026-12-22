use super::*;

#[test]
fn compare_a_focus_pull_and_refocus_while_listening() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("optics")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let files = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let frame =
    |ticks: u64| app.send(json!({"op":"frame","sequence":"film","at":{"ticks":ticks,"scale":4}}));
  app.send(seek(25, 4))?;
  let old = app.ready()?;
  let pinhole = app.capture("pinhole")?;
  let motion = app.send(json!({"op":"object","id":"detail"}))?["object"]["motion"].clone();
  let mut rack = motion.clone();
  let channels = rack["animation"]["channels"]
    .as_array_mut()
    .context("shot curves")?;
  channels.push(json!({"property":"focus_distance","keys":[
    {"at":{"ticks":1,"scale":2},"value":3700,"easing":"smooth"},{"at":{"ticks":2,"scale":1},"value":3600}
  ]}));
  channels.push(json!({"property":"aperture","keys":[
    {"at":{"ticks":0,"scale":1},"value":800},{"at":{"ticks":3,"scale":1},"value":600}
  ]}));
  let lens = json!({"focus_distance":3600,"aperture":800});
  let edit = app.send(json!({"op":"apply","token":old["token"],"edits":[
    {"op":"set_motion","id":"detail","motion":rack},
    {"op":"set_lens","id":"detail","lens":lens}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let after = files()?;
  let far = app.capture("peaks")?;
  ensure!(monitor_distance(&pinhole, &far) > 1.);
  for (ticks, distance) in [(25, 3700.), (29, 3650.), (33, 3600.)] {
    let f = frame(ticks)?;
    assert_eq!(f["picture"]["camera"]["lens"]["focus_distance"], distance);
    assert_eq!(
      f["audio"][0]["input"]["at"],
      json!({"ticks":ticks,"scale":4})
    );
  }
  assert!(frame(20)?["picture"]["camera"]["lens"].is_null());
  app.send(json!({"op":"compare","revision":old["base"]}))?;
  app.capture("compare")?;
  app.send(json!({"op":"history_panel","open":true}))?;
  app.wait(|v| v["changes"]["pending"] == false && v["changes"]["shots"]["count"] == 1)?;
  app.send(json!({"op":"inspect_change","at":{"object":"detail","part":"lens"}}))?;
  for tick in [25, 29, 33, 25] {
    app.send(seek(tick, 4))?;
    let view = app.ready()?;
    let sample = &view["shown_optics"]["b"][0];
    assert_eq!(sample["camera"], frame(tick)?["picture"]["camera"]);
    assert_eq!(sample["shot"], "detail");
    assert!(view["shown_optics"]["a"][0]["camera"]["lens"].is_null());
    assert!(view["inspector_rows"]["links"]["history-optics-b"].is_array());
    assert!(view["inspector_rows"]["links"]["history-optics-a"].is_array());
  }
  app.capture("history-settings")?;
  app.send(json!({"op":"history_panel","open":false}))?;
  key("3")?;
  app.capture("observers")?;
  key("b")?;
  app.send(json!({"op":"orbit","yaw":49.,"pitch":15.,"zoom":1.08}))?;
  let scene = app.capture("scene")?;
  key("g")?;
  ensure!(monitor_distance(&scene, &app.capture("no-guides")?) > 0.5);
  key("g")?;
  key("2")?;
  app.capture("canvas")?;
  key("1")?;
  app.send(seek(33, 4))?;
  let near = app.capture("gondola")?;
  ensure!(after == files()?);
  let undo = app.send(json!({"op":"undo","token":edit["token"]}))?;
  app.wait(|v| v["token"] == undo["token"])?;
  ensure!(monitor_distance(&near, &app.capture("undo")?) > 0.5);
  app.send(seek(25, 4))?;
  ensure!(monitor_distance(&pinhole, &app.capture("restored")?) < 0.4);
  let redo = app.send(json!({"op":"redo","token":undo["token"]}))?;
  app.wait(|v| v["token"] == redo["token"])?;
  ensure!(monitor_distance(&far, &app.capture("restored-rack")?) < 0.4);
  app.send(seek(5, 1))?;
  app.send(json!({"op":"play"}))?;
  let clock = app.wait(|v| v["playing"] == true && v["audio_clock"] == true)?;
  let locked = app.send(json!({"op":"apply","token":redo["token"],"edits":[
    {"op":"set_motion","id":"detail","motion":motion},
    {"op":"set_lens","id":"detail","lens":lens,"target":{"layer":"cabin"}}
  ]}))?;
  key("3")?;
  let crossed = app.wait(|v| {
    v["token"] == locked["token"] && v["playing"] == true && v["placement"] == "passengers"
  })?;
  assert_eq!(crossed["clock_generation"], clock["clock_generation"]);
  app.send(json!({"op":"pause"}))?;
  app.send(seek(25, 4))?;
  assert_eq!(
    frame(25)?["picture"]["camera"]["lens"],
    json!({"focus_distance":3600.,"aperture":800.})
  );
  let pending = files()?;
  app.capture("target")?;
  app.click_inspector("related-Focus target-cabin")?;
  assert_eq!(app.ready()?["expanded_layer"], json!(["crossing", "cabin"]));
  app.capture("locked")?;
  key("f")?;
  app.capture("framed")?;
  key("1")?;
  ensure!(monitor_distance(&far, &app.capture("near")?) > 1.);
  ensure!(pending == files()?);
  let saved = app.send(json!({"op":"publish","token":locked["token"],"branch":"main","message":"Keep focus on the gondola"}))?;
  app.wait(|v| v["token"] == saved["token"])?;
  app.quit()?;
  let small = Hidden::open(&dir, &project, 860, 560, &out)?;
  small.send(seek(25, 4))?;
  small.send(json!({"op":"key_test","key":"3"}))?;
  small.capture("compact")?;
  small.send(json!({"op":"scroll_test","at":[794,333],"delta":-380.}))?;
  small.capture("compact-layers")?;
  small.send(json!({"op":"lens_curves","open":true}))?;
  let bound = lens_ready(&small)?;
  assert_eq!(bound["lens_curves"]["focus_keys"], 0);
  assert_eq!(bound["lens_curves"]["aperture_keys"], 0);
  assert_eq!(
    bound["lens_curves"]["current"],
    json!({"focus_distance":3600.,"aperture":800.})
  );
  assert!(bound["inspector_rows"]["links"]["timeline-focus-key"].is_null());
  small.capture("compact-lens")?;
  let shot = small.send(json!({"op":"object","id":"detail"}))?;
  assert_eq!(shot["object"]["focus_target"]["layer"], "cabin");
  let original = files()?;
  small.send(json!({"op":"compare","revision":old["base"]}))?;
  small.ready()?;
  small.send(json!({"op":"compare_by","mode":"timeline"}))?;
  small.send(json!({"op":"scene_lanes","scene":"crossing"}))?;
  check_both_pictures(&small)?;
  assert_eq!(original, files()?);
  small.quit()
}

#[test]
fn two_retimed_shots_do_not_squeeze_the_compared_scenes_out_of_the_window() -> Result<()> {
  let (_dir, project, app) = fixture("paired-rates", 1100, 740)?;
  let t = review_core::Time::millis;
  let token = app.view()?["token"].clone();
  let edited=app.send(json!({"op":"apply","token":token,"edits":[
    {"op":"set_audio","id":"film","audio":[{"id":"music","source":"bells","span":{"start":t(0),"duration":t(8500)}}]},
    {"op":"set_transition","id":"film","placement":"passengers","transition":{"from":"valley","duration":t(500)}},
    {"op":"set_lens","id":"detail","lens":{"focus_distance":3600,"aperture":48}},
    {"op":"set_time_map","id":"wide","time_map":[{"at":t(0),"input":t(0)},{"at":t(3500),"input":t(3000)}]},
    {"op":"set_time_map","id":"detail","time_map":[{"at":t(0),"input":t(0)},{"at":t(3000),"input":t(2500)}]}
  ]}))?;
  app.wait(|v| v["token"] == edited["token"])?;
  let before = documents(&project)?;
  app.send(seek(27, 4))?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.ready()?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.send(json!({"op":"scene_lanes","scene":"crossing"}))?;
  app.send(json!({"op":"lens_curves","open":true}))?;
  check_both_pictures(&app)?;
  assert_eq!(before, documents(&project)?);
  app.quit()
}

fn check_both_pictures(small: &Hidden) -> Result<()> {
  lens_ready(small)?;
  let left = small.capture("compact-pair")?;
  let both = small.view()?;
  assert_eq!(both["sides"], 2);
  small.send(json!({"op":"orbit","yaw":42.,"pitch":-12.,"zoom":1.14}))?;
  let right = small.capture("compact-turn")?;
  // A crowded timeline used to leave only a twenty-pixel sliver for
  // each picture. Check actual changes in both rendered scenes.
  let link = |id: &str, axis: usize| -> Result<u32> {
    let pos = both["inspector_rows"]["links"][id][axis]
      .as_f64()
      .with_context(|| format!("missing {id}"))?;
    let scale = f64::from(left.width()) / both["width"].as_f64().context("width")?;
    Ok((pos * scale).round() as u32)
  };
  let first = link("view-3", 1)?;
  let half = (link("monitor-zoom-b", 0)? - link("monitor-zoom-a", 0)?) / 2;
  for id in ["monitor-zoom-a", "monitor-zoom-b"] {
    let center = link(id, 0)?;
    let changed = (first..link(id, 1)?)
      .filter(|&y| {
        (center - half..center + half).any(|x| left.get_pixel(x, y) != right.get_pixel(x, y))
      })
      .count();
    ensure!(
      changed >= 50,
      "{id} only updated {changed} rows of the Scene picture"
    );
  }
  Ok(())
}

fn lens_ready(app: &Hidden) -> Result<Value> {
  let view = app.wait(|v| {
    v["lens_curves"]["error"].is_string()
      || (v["ready"] == true
        && v["lens_curves"]["pending"] == false
        && v["inspector_rows"]["links"]["timeline-focus"].is_array()
        && v["inspector_rows"]["links"]["timeline-aperture"].is_array())
  })?;
  ensure!(view["lens_curves"]["error"].is_null(), "lens review failed");
  Ok(view)
}

#[test]
fn opening_lens_curves_keeps_the_camera_clock_and_shows_only_authored_lens_keys() -> Result<()> {
  let (_tmp, project, app) = fixture("lens-lanes", 1400, 855)?;
  let t = review_core::Time::millis;
  app.send(seek(7, 1))?;
  let flat = app.ready()?;
  assert_eq!(flat["lens_curves"]["available"], false);
  assert!(app.send(json!({"op":"lens_curves","open":true})).is_err());
  let lens = json!({"focus_distance":3600,"aperture":24});
  let edited = app.send(json!({"op":"apply","token":flat["token"],"edits":[
    {"op":"set_lens","id":"detail","lens":lens},
    {"op":"set_motion","id":"detail","motion":{"kind":"inline","animation":{
      "duration":t(3000),"channels":[
        {"property":"focus_distance","keys":[
          {"at":t(500),"value":4000,"easing":"smooth"},{"at":t(1500),"value":3200}
        ]},
        {"property":"aperture","keys":[{"at":t(0),"value":24},{"at":t(3000),"value":0}]},
        {"property":"x","keys":[{"at":t(750),"value":12},{"at":t(1300),"value":14}]}
      ]}}}
  ]}))?;
  app.wait(|v| v["token"] == edited["token"])?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"fit_shot"}))?;
  let base = app.ready()?;
  let untouched = documents(&project)?;
  assert_eq!(base["sides"], 2);
  assert_eq!(base["lens_curves"]["available"], true);
  assert_eq!(base["lens_curves"]["open"], false);
  app.press_control("lens-curves")?;
  let open = lens_ready(&app)?;
  let plots = &open["lens_curves"];
  assert_eq!(plots["focus_range"], json!([3200., 4000.]));
  assert_eq!(plots["aperture_range"], json!([0., 24.]));
  assert_eq!(plots["focus_keys"], 2);
  assert_eq!(plots["aperture_keys"], 2);
  assert_eq!(
    plots["current"],
    json!({"focus_distance":3600.,"aperture":16.})
  );
  for name in [
    "at",
    "shown_at",
    "clock_generation",
    "token",
    "camera_zoom",
    "camera_keys",
    "compare",
    "zoom",
    "timeline_start",
  ] {
    assert_eq!(open[name], base[name], "{name}");
  }
  let links = &open["inspector_rows"]["links"];
  for id in ["camera-point", "focus-point", "aperture-point"] {
    assert!(links[id].is_array(), "{id}");
  }
  app.capture("focus-rack")?;
  let x = links["timeline-focus"][0].as_f64().context("focus x")?;
  let y = links["timeline-focus"][1].as_f64().context("focus y")?;
  app.send(json!({"op":"pointer_test","phase":"hover","from":[x,y-8.]}))?;
  let reading = app.wait(|v| v["curve_reading"]["shots"][0]["lens"].is_object())?;
  assert_eq!(reading["at"], open["at"]);
  let exact =
    app.send(json!({"op":"frame","sequence":"film","at":reading["curve_reading"]["at"]}))?;
  assert_eq!(
    reading["curve_reading"]["shots"][0]["lens"],
    exact["picture"]["camera"]["lens"]
  );
  assert_ne!(plots["current"], exact["picture"]["camera"]["lens"]);
  let keyed = app.click_control("timeline-focus-key")?;
  assert_eq!(keyed["at"], json!(t(6500)));
  assert_eq!(keyed["lens_curves"]["current"]["focus_distance"], 4000.);
  app.click_inspector("inspector-lens-curves")?;
  assert_eq!(app.view()?["lens_curves"]["open"], false);
  app.send(seek(11, 2))?;
  app.send(json!({"op":"play"}))?;
  let clock = app.wait(|v| v["playing"] == true && v["audio_clock"] == true)?;
  app.send(json!({"op":"lens_curves","open":true}))?;
  let playing = app.wait(|v| v["lens_curves"]["current"].is_object())?;
  assert_eq!(playing["playing"], true);
  assert_eq!(playing["clock_generation"], clock["clock_generation"]);
  app.send(json!({"op":"pause"}))?;
  app.send(seek(5, 1))?;
  let earlier = app.ready()?;
  assert!(earlier["lens_curves"]["current"].is_null());
  assert_eq!(earlier["lens_curves"]["open"], true);
  assert_eq!(untouched, documents(&project)?);

  let undo = app.send(json!({"op":"undo","token":edited["token"]}))?;
  let no_lens = app.wait(|v| v["token"] == undo["token"] && v["ready"] == true)?;
  assert_eq!(no_lens["lens_curves"]["available"], false);
  assert_eq!(no_lens["lens_curves"]["open"], false);
  assert!(no_lens["lens_curves"]["focus_range"].is_null());
  let redo = app.send(json!({"op":"redo","token":undo["token"]}))?;
  app.wait(|v| v["token"] == redo["token"])?;
  assert_eq!(
    lens_ready(&app)?["lens_curves"]["focus_range"],
    plots["focus_range"]
  );
  app.quit()
}
