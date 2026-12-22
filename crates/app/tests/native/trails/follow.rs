use super::*;

fn check_sampling(view: &Value, side: &str, ratio: f64) -> Result<()> {
  let sampling = &view["point_sampling"][side];
  let v = &view["shown_motion_point"][side];
  let size = if side == "a" {
    "reference_size"
  } else {
    "monitor_size"
  };
  let shot: review_core::Size = serde_json::from_value(sampling["shot_size"].clone())?;
  let rendered: review_core::Size = serde_json::from_value(view[size].clone())?;
  let gate = review_render::fitted_gate(shot, rendered)?;
  assert_eq!(sampling["shot_radius_px"], v["depth"]["blur_radius_px"]);
  for (i, (pixels, source)) in [(gate.width, shot.width), (gate.height, shot.height)]
    .into_iter()
    .enumerate()
  {
    let factor = ratio * f64::from(pixels) / f64::from(source);
    assert!((sampling["pixel_scale"][i].as_f64().context("point scale")? - factor).abs() < 1e-8);
    if let Some(radius) = sampling["shot_radius_px"].as_f64() {
      let preview = sampling["preview_radius_px"][i]
        .as_f64()
        .context("point radius")?;
      assert!((preview - radius * factor).abs() < 1e-8);
    } else {
      assert!(sampling["preview_radius_px"].is_null());
    }
  }
  Ok(())
}

/// Compare a grid point seen through two different lenses. The guide
/// must move to the middle of each painted surface even near an edge.
pub(super) fn compare_while_paused(app: &Hidden, before: &Value) -> Result<()> {
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let hold = |blocked| app.send(json!({"op":"delay_video_test","blocked":blocked,"paused":true}));
  let set = |scale: &str| app.send(json!({"op":"follow_point","enabled":true,"scale":scale}));
  let original = app.capture("original-scale")?;
  assert!(before["point_sampling"]["a"]["shot_radius_px"].is_null());
  assert!(before["point_sampling"]["b"]["shot_radius_px"].is_number());
  for side in ["a", "b"] {
    check_sampling(before, side, 1.)?;
  }
  hold(true)?;
  assert!(set("fit").is_err());
  let followed = app.click_control("follow-point")?;
  let lock = &followed["point_follow"];
  assert_eq!(lock["scale"], "double");
  assert_ne!(lock["a"], lock["b"]);
  assert_eq!(followed["monitor_zoom"], before["monitor_zoom"]);
  let guided = app.capture("follow-both")?;
  key("g")?;
  let clean = app.capture("follow-clean")?;
  let off = app.view()?;
  assert_eq!(off["point_follow"], *lock);
  for side in ["a", "b"] {
    assert!(off["shown_motion_point"][side].is_null());
    assert_eq!(lock[side], before["shown_motion_point"][side]["image"]);
    let center = &off["inspector_rows"]["links"][format!("point-pane-{side}")];
    let x = center[0].as_f64().context("pane x")?.round() as u32;
    let y = center[1].as_f64().context("pane y")?.round() as u32;
    let changes = (y - 20..=y + 20)
      .flat_map(|j| (x - 20..=x + 20).map(move |i| (i, j)))
      .filter(|&(i, j)| guided.get_pixel(i, j) != clean.get_pixel(i, j))
      .collect::<Vec<_>>();
    ensure!(changes.len() > 8, "guide missing from {side}");
    let center_of = |axis: fn(&(u32, u32)) -> u32| {
      let lo = changes.iter().map(axis).min().unwrap();
      let hi = changes.iter().map(axis).max().unwrap();
      (lo + hi) as f64 / 2.
    };
    assert!((center_of(|p| p.0) - f64::from(x)).abs() <= 1.5);
    assert!((center_of(|p| p.1) - f64::from(y)).abs() <= 1.5);
  }
  app.click_control("quality")?;
  let readings = app.capture_layout("point-sampling")?;
  assert_eq!(readings["point_sampling"], before["point_sampling"]);
  for item in ["point-sampling-a", "point-sampling-b", "display-3"] {
    assert!(
      readings["inspector_rows"]["links"][item].is_array(),
      "{item}"
    );
  }
  let larger = app.click_control("display-3")?;
  assert_eq!(larger["point_sampling"], before["point_sampling"]);
  assert_eq!(larger["point_follow"]["scale"], "quad");
  assert_eq!(larger["monitor_zoom"], before["monitor_zoom"]);
  key("f")?;
  key("g")?;
  let after = app.ready()?;
  assert!(after["point_follow"].is_null());
  for field in [
    "presented",
    "clock_generation",
    "monitor_zoom",
    "at",
    "token",
    "shown_motion_point",
    "shown_optics",
  ] {
    assert_eq!(before[field], after[field], "{field}");
  }
  let again = app.capture("original-restored")?;
  for y in 125..205 {
    for x in 200..630 {
      assert_eq!(original.get_pixel(x, y), again.get_pixel(x, y));
    }
  }
  hold(false)?;
  Ok(())
}

#[test]
fn follow_one_moving_detail_and_release_to_a_manual_pan() -> Result<()> {
  let (_tmp, project, app) = fixture("point-follow", 1400, 850)?;
  let bytes = documents(&project)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let start = || app.send(json!({"op":"follow_point","enabled":true}));
  app.ready()?;
  assert!(start().is_err());
  app.send(seek(5, 1))?;
  key("3")?;
  super::monitor::mark(&app, "cabin", [0.55, 0.4])?;
  assert!(start().is_err());
  key("1")?;
  app.send(json!({"op":"monitor_zoom","scale":"quad","center":[0.3,0.45]}))?;
  let initial = app.ready()?;
  assert_eq!(initial["guides"], false);
  key("f")?;
  let first = app.ready()?;
  assert!(first["shown_motion_point"]["b"].is_null());
  assert!(first["point_follow"]["a"].is_null());
  assert_eq!(first["point_follow"]["scale"], "quad");
  assert!(first["point_follow"]["b"].is_array());
  key("g")?;
  let marked = app.ready()?;
  assert_eq!(
    first["point_follow"]["b"],
    marked["shown_motion_point"]["b"]["image"]
  );
  let hold = |blocked| app.send(json!({"op":"delay_video_test","blocked":blocked,"paused":true}));
  hold(true)?;
  app.send(seek(6, 1))?;
  let slow = app.view()?;
  assert_eq!(slow["ready"], false);
  assert_ne!(slow["at"], marked["at"]);
  for key in [
    "shown_at",
    "shown_optics",
    "point_follow",
    "point_sampling",
    "shown_motion_point",
  ] {
    assert_eq!(slow[key], marked[key], "retained {key}");
  }
  hold(false)?;
  let later = app.ready()?;
  assert_ne!(first["point_follow"]["b"], later["point_follow"]["b"]);
  assert_eq!(
    later["point_follow"]["b"],
    later["shown_motion_point"]["b"]["image"]
  );
  for (mode, available) in [("hidden", false), ("shown", true)] {
    app.send(json!({"op":"preview_layer","owner":"crossing","layer":"cabin","mode":mode}))?;
    let current = app.ready()?;
    assert_eq!(current["point_follow"]["b"].is_array(), available);
    assert_eq!(current["point_sampling"]["b"].is_object(), available);
    assert_eq!(current["point_follow"]["scale"], "quad");
    app.click_control("quality")?;
    let menu = app.capture_layout(if available { "one-sample" } else { "unseen" })?;
    let rows = &menu["inspector_rows"]["links"];
    assert!(rows["point-sampling-a"].is_null() && rows["point-sampling-b"].is_array());
    assert_eq!(menu["point_sampling"], current["point_sampling"]);
    app.click_control("display-3")?;
  }
  key("2")?;
  let canvas = app.ready()?;
  let zoom = canvas["shown_optics"]["b"][0]["camera"]["zoom"]
    .as_f64()
    .context("zoom")?;
  check_sampling(&canvas, "b", (0.72 / zoom.max(1.)).max(0.05))?;
  assert_eq!(
    canvas["point_follow"]["b"],
    canvas["shown_motion_point"]["b"]["image"]
  );
  key("escape")?;
  let back = app.ready()?;
  assert!(back["point_follow"].is_null());
  assert_eq!(back["monitor_zoom"], initial["monitor_zoom"]);
  key("1")?;
  app.ready()?;
  app.send(json!({"op":"follow_point","enabled":true,"scale":"double"}))?;
  let zoom = app.capture_layout("tracked")?;
  let origin = &zoom["inspector_rows"]["links"]["point-pane-b"];
  let (x, y) = (
    origin[0].as_f64().context("x")?,
    origin[1].as_f64().context("y")?,
  );
  app.send(json!({"op":"pointer_test","from":[x,y]}))?;
  assert_eq!(app.ready()?["point_follow"], zoom["point_follow"]);
  app.send(json!({"op":"pointer_test","from":[x,y],"to":[x-28.,y+17.]}))?;
  let dragged = app.ready()?;
  assert!(dragged["point_follow"].is_null());
  assert_eq!(dragged["monitor_zoom"]["scale"], "double");
  assert_ne!(dragged["monitor_zoom"], zoom["monitor_zoom"]);
  start()?;
  app.send(json!({"op":"pointer_test","from":[x,y],"double":true}))?;
  let released = app.ready()?;
  assert!(released["point_follow"].is_null());
  assert_eq!(released["monitor_zoom"], dragged["monitor_zoom"]);
  start()?;
  key("shift-p")?;
  let cleared = app.ready()?;
  assert!(cleared["point_follow"].is_null());
  assert!(cleared["point_sampling"]["b"].is_null());
  assert_eq!(cleared["monitor_zoom"], dragged["monitor_zoom"]);
  assert_eq!(bytes, documents(&project)?);
  app.quit()
}
