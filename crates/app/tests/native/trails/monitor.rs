use super::*;
use review_core::Time;

pub(super) fn mark(app: &Hidden, layer: &str, uv: [f64; 2]) -> Result<Value> {
  app.send(json!({"op":"motion_point","scene":"crossing","layer":layer,"uv":uv}))?;
  app.wait(|v| settled(v) && v["motion_trails"]["b"]["marked"] == true)
}

pub(super) fn check(path: &Value, p: &Value, canvas: bool) {
  let exact = &path["exact"];
  assert!(p.is_object(), "missing projection for {}", path["scope"]);
  assert_eq!(p["scope"], path["scope"]);
  assert_eq!(p["uv"], path["target"]["uv"]);
  assert_eq!(p["gate"], exact["point"]["gate"]);
  assert_eq!(p["world"], exact["point"]["world"]);
  assert_eq!(p["at"], exact["at"]);
  assert_eq!(p["shot_at"], exact["shot_at"]);
  assert_eq!(p["depth"], path["point_depth"]);
  let ratio = if canvas {
    (0.72 / exact["camera"]["zoom"].as_f64().unwrap().max(1.)).max(0.05)
  } else {
    1.
  };
  for i in 0..2 {
    let shot = p["gate"][i].as_f64().unwrap();
    let image = p["image"][i].as_f64().unwrap();
    assert!((image - 0.5 - (shot - 0.5) * ratio).abs() < 0.001);
  }
}

#[test]
fn see_the_mark_on_the_finished_picture_without_replacing_it() -> Result<()> {
  let (_tmp, project, app) = fixture("point-camera", 1400, 850)?;
  let bytes = documents(&project)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  app.send(seek(5, 1))?;
  key("3")?;
  let scene = mark(&app, "cabin", [0.55, 0.4])?;
  let path = &scene["motion_trails"]["b"];
  key("1")?;
  let base = app.ready()?;
  assert_eq!(base["guides"], false);
  assert!(base["shown_motion_point"]["b"].is_null());
  let clean = app.capture("clean")?;
  let hold = |blocked| app.send(json!({"op":"delay_video_test","blocked":blocked,"paused":true}));
  hold(true)?;
  let marked = app.click_control("guides")?;
  assert!(marked["motion_trails"]["b"].is_null());
  assert_eq!(marked["shown_optics"], scene["shown_optics"]);
  check(path, &marked["shown_motion_point"]["b"], false);
  let picture = app.capture("marked")?;
  ensure!(
    monitor_distance(&picture, &clean) > 0.001,
    "missing camera crosshair"
  );
  key("g")?;
  assert_eq!(monitor_distance(&clean, &app.capture("clean-again")?), 0.);
  hold(false)?;
  key("2")?;
  let canvas = app.ready()?;
  assert_eq!(canvas["guides"], true);
  check(path, &canvas["shown_motion_point"]["b"], true);
  app.capture("canvas")?;
  key("g")?;
  assert!(app.ready()?["shown_motion_point"]["b"].is_null());
  key("1")?;
  key("g")?;
  let camera = app.ready()?;
  assert_eq!(camera["shown_motion_point"], marked["shown_motion_point"]);
  app.send(json!({"op":"monitor_zoom","scale":"double","center":camera["shown_motion_point"]["b"]["image"]}))?;
  let zoom = app.capture_layout("magnified")?;
  assert_eq!(zoom["shown_motion_point"], marked["shown_motion_point"]);
  let visibility = |mode: &str| {
    app.send(json!({"op":"preview_layer","owner":"crossing","layer":"cabin","mode":mode}))
  };
  visibility("hidden")?;
  assert!(app.ready()?["shown_motion_point"]["b"].is_null());
  visibility("shown")?;
  assert_eq!(
    app.ready()?["shown_motion_point"],
    marked["shown_motion_point"]
  );
  app.send(seek(6, 1))?;
  let later = app.ready()?;
  assert!(later["shown_motion_point"]["b"]["world"].is_array());
  assert_ne!(
    later["shown_motion_point"]["b"]["world"],
    path["exact"]["point"]["world"]
  );
  key("2")?;
  assert_eq!(app.ready()?["guides"], false);
  key("1")?;
  let back = app.ready()?;
  assert_eq!(back["shown_motion_point"], later["shown_motion_point"]);
  key("shift-p")?;
  let clear = app.ready()?;
  assert!(clear["motion_trails"]["point"].is_null() && clear["shown_motion_point"]["b"].is_null());
  assert_eq!(documents(&project)?, bytes);
  app.quit()
}

#[test]
fn read_contributing_placements_through_a_dissolve_and_a_wipe() -> Result<()> {
  let (_tmp, project, app) = fixture("point-join", 1400, 850)?;
  let edit = app.send(crate::transitions::overlap(&app.ready()?["token"]))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let bytes = documents(&project)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let select = |placement: &str| app.send(json!({"op":"inspect_transition","placement":placement}));
  app.send(seek(2, 1))?;
  key("3")?;
  let scene = mark(&app, "peaks", [0.64, 0.5])?;
  key("1")?;
  key("g")?;
  let pair = app.ready()?;
  let shown = &pair["shown_motion_point"]["b"];
  check(&scene["motion_trails"]["b"], shown, false);
  assert_eq!(shown["weight"], 0.5);
  key("f")?;
  assert_eq!(app.ready()?["point_follow"]["b"], shown["image"]);
  select("dawn")?;
  let gap = app.ready()?;
  assert!(gap["shown_motion_point"]["b"].is_null() && gap["point_follow"]["b"].is_null());
  assert!(gap["point_sampling"]["b"].is_null());
  select("valley")?;
  assert_eq!(app.ready()?["shown_motion_point"]["b"], *shown);
  // Both lenses see the same stage. Only the outgoing one contributes
  // at the chosen point on the right half of this frame.
  app.send(seek(19, 4))?;
  let incoming = app.ready()?;
  assert_eq!(incoming["transition"]["progress"], 0.5);
  assert_eq!(incoming["transition"]["inspecting"], "passengers");
  assert!(incoming["shown_motion_point"]["b"].is_null());
  select("valley")?;
  let previous = app.ready()?;
  let mark = &previous["shown_motion_point"]["b"];
  assert_eq!(mark["scope"]["placement"], "valley");
  assert_eq!(mark["shot_at"], json!(Time::millis(3250)));
  assert!(mark["image"][0].as_f64().unwrap() > 0.55);
  assert_eq!(mark["weight"], 1.);
  assert_eq!(previous["point_follow"]["b"], mark["image"]);
  app.capture("outgoing")?;
  select("passengers")?;
  assert!(app.ready()?["shown_motion_point"]["b"].is_null());
  assert_eq!(documents(&project)?, bytes);
  app.quit()
}

#[test]
fn use_the_film_clock_inside_a_trim_and_no_lens_on_its_raw_stage() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_composition(&project)?;
  let bytes = documents(&project)?;
  let app = Hidden::open(&dir, &project, 1400, 850, &capture_directory("point-clip")?)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  app.send(json!({"op":"select_source","id":"near-view","at":Time::millis(500)}))?;
  key("3")?;
  let clip = mark(&app, "cabin", [0.49, 0.4])?;
  key("1")?;
  key("g")?;
  let filmed = app.ready()?;
  let point = &filmed["shown_motion_point"]["b"];
  check(&clip["motion_trails"]["b"], point, false);
  assert_eq!(point["shot"], "detail");
  assert_eq!(point["shot_at"], json!(Time::millis(750)));
  key("f")?;
  assert_eq!(app.ready()?["point_follow"]["b"], point["image"]);
  key("2")?;
  check(
    &clip["motion_trails"]["b"],
    &app.ready()?["shown_motion_point"]["b"],
    true,
  );
  app.send(json!({"op":"inspect_input","id":"crossing","at":Time::millis(4250)}))?;
  key("3")?;
  mark(&app, "cabin", [0.49, 0.4])?;
  key("2")?;
  let raw = app.ready()?;
  let bare = &raw["shown_motion_point"]["b"];
  assert_eq!(bare["world"], point["world"]);
  assert!(
    bare["image"].is_array()
      && bare["shot"].is_null()
      && bare["gate"].is_null()
      && bare["depth"].is_null()
  );
  assert!(raw["point_follow"].is_null());
  assert!(raw["point_sampling"]["b"].is_null());
  app.capture("raw")?;
  app.send(json!({"op":"source_back"}))?;
  key("1")?;
  let saved = app.ready()?;
  assert_eq!(saved["shown_motion_point"]["b"], *point);
  assert_eq!(saved["point_follow"]["b"], point["image"]);
  assert_eq!(documents(&project)?, bytes);
  app.quit()
}
