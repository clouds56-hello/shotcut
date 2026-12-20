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
  app.send(json!({"op":"pointer_test","from":[1352,396]}))?;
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
  let small = Hidden::open(&dir, &project, 860, 580, &out)?;
  small.send(seek(25, 4))?;
  small.send(json!({"op":"key_test","key":"3"}))?;
  small.capture("compact")?;
  small.send(json!({"op":"scroll_test","at":[794,333],"delta":-380.}))?;
  small.capture("compact-layers")?;
  let shot = small.send(json!({"op":"object","id":"detail"}))?;
  assert_eq!(shot["object"]["focus_target"]["layer"], "cabin");
  small.quit()
}
