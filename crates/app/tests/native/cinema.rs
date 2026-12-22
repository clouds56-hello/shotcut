//! Expand the existing monitor on an inactive window. Check the actual
//! displayed image as well as the view state and the restored edit layout.
use super::*;

fn key(app: &Hidden, name: &str) -> Result<Value> {
  app.send(json!({"op":"key_test","key":name}))?;
  app.ready()
}

fn expanded(v: &Value) {
  assert_eq!(v["cinema"], true);
  assert_eq!(v["library"], false);
  assert_eq!(v["inspector"], false);
  assert_eq!(v["active"], false);
  assert_eq!(v["visible"], false);
  assert!(v["shot_order"].is_null());
  let links = &v["inspector_rows"]["links"];
  assert!(links["cinema"].is_array());
  assert!(links["timeline-ruler"].is_null());
  if links["cinema-scrubber"].is_array() || links["source-scrubber"].is_array() {
    let dx = links["playback"][0].as_f64().unwrap() - v["width"].as_f64().unwrap() * 0.5;
    assert!(dx.abs() <= 0.5, "playback moved by {dx} points");
  }
}

fn same_frame(a: &Value, b: &Value) {
  for field in [
    "token",
    "sequence",
    "placement",
    "at",
    "source",
    "mode",
    "observer",
    "camera_zoom",
    "monitor_zoom",
    "shown_at",
    "shown_a_at",
    "shown_b_at",
    "shown_zoom",
    "presented",
    "zoom",
    "timeline_start",
  ] {
    assert_eq!(a[field], b[field], "{field}");
  }
}

#[test]
fn an_expanded_movie_keeps_the_same_frame_and_reopens_its_shot_list() -> Result<()> {
  let (_tmp, project, app) = fixture("cinema", 860, 560)?;
  let before = documents(&project)?;
  app.ready()?;
  app.send(seek(4, 1))?;
  app.send(json!({"op":"timeline","zoom":2.0,"start":0.25}))?;
  app.ready()?;
  let parked = app.click_control("order-b")?;
  assert_eq!(parked["cinema"], false);
  assert_eq!(parked["shot_order"]["active"], "valley");
  let normal = app.capture("edit")?;
  let large = app.click_control("cinema")?;
  expanded(&large);
  same_frame(&parked, &large);
  assert!(large["inspector_rows"]["links"]["cinema-lens"].is_array());
  assert!(large["inspector_rows"]["links"]["cinema-scrubber"].is_array());
  let picture = app.capture("expanded")?;
  assert!(red_pixels(&picture) > 2 * red_pixels(&normal));
  let closed = key(&app, "escape")?;
  assert_eq!(closed["cinema"], false);
  assert_eq!(closed["shot_order"], parked["shot_order"]);
  same_frame(&closed, &parked);
  let large = key(&app, "shift-f")?;
  expanded(&large);
  let y = large["inspector_rows"]["links"]["cinema-scrubber"][1]
    .as_f64()
    .unwrap();
  app.send(json!({"op":"pointer_test","phase":"down","from":[83,y]}))?;
  assert!(app.send(json!({"op":"cinema","open":false})).is_err());
  app.send(json!({"op":"pointer_test","phase":"up","from":[430,230]}))?;
  let center = app.ready()?;
  expanded(&center);
  assert_eq!(center["at"], json!(review_core::Time::millis(4500)));
  assert_eq!(center["at"], center["shown_at"]);
  let changed = app.click_control("next-shot")?;
  assert_eq!(changed["placement"], "passengers");
  let single = app.click_control("cinema")?;
  assert_eq!(single["shot_order"]["active"], "passengers");
  same_frame(&changed, &single);
  let started = app.send(json!({"op":"play"}))?;
  let rail = app.send(json!({"op":"cinema","open":true}))?;
  let editor = app.send(json!({"op":"cinema","open":false}))?;
  for v in [rail, editor] {
    assert_eq!(v["playing"], true);
    assert_eq!(v["clock_generation"], started["clock_generation"]);
  }
  app.send(json!({"op":"pause"}))?;
  assert_eq!(documents(&project)?, before);
  app.quit()
}

#[test]
fn compare_and_orbit_through_a_live_change_in_the_same_window() -> Result<()> {
  let (_tmp, project, app) = fixture("cinema-pair", 1260, 840)?;
  app.ready()?;
  app.send(seek(4, 1))?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  let parked = app.ready()?;
  let before = documents(&project)?;
  let large = key(&app, "shift-f")?;
  expanded(&large);
  same_frame(&large, &parked);
  assert_eq!(large["sides"], 2);
  let painted = app.capture_layout("pair")?;
  same_frame(&painted, &large);
  for side in ["a", "b"] {
    assert!(painted["inspector_rows"]["links"][format!("monitor-zoom-{side}")].is_array());
  }
  let canvas = key(&app, "2")?;
  assert_eq!(canvas["mode"], "canvas");
  let scene = key(&app, "3")?;
  expanded(&scene);
  app.send(json!({"op":"pointer_test","from":[575,316],"to":[653,342]}))?;
  let turned = app.ready()?;
  assert_ne!(scene["observer"], turned["observer"]);
  assert_eq!(turned["shown_zoom"], scene["shown_zoom"]);
  app.capture("scene")?;
  assert_eq!(documents(&project)?, before);
  let mut shot = app.send(json!({"op":"object","id":"wide"}))?["object"].clone();
  shot["motion"] = Value::Null;
  shot["camera"]["zoom"] = json!(1.7);
  let edit=app.send(json!({"op":"apply","token":turned["token"],"edits":[{"op":"replace","id":"wide","object":shot}]}))?;
  app.wait(|v| v["token"] == edit["token"] && v["ready"] == true)?;
  let latest = app.ready()?;
  expanded(&latest);
  assert_eq!(latest["mode"], "scene");
  assert_eq!(latest["observer"], turned["observer"]);
  assert_eq!(latest["shown_zoom"]["a"], turned["shown_zoom"]["a"]);
  assert_ne!(latest["shown_zoom"]["b"], turned["shown_zoom"]["b"]);
  let saved = documents(&project)?;
  app.capture("changed")?;
  let camera = key(&app, "1")?;
  assert_eq!(camera["mode"], "camera");
  let back = key(&app, "escape")?;
  assert_eq!(back["sides"], 2);
  assert_eq!(back["cinema"], false);
  assert_eq!(back["history_panel"], parked["history_panel"]);
  same_frame(&camera, &back);
  assert_eq!(documents(&project)?, saved);
  app.quit()
}

#[test]
fn restore_the_local_source_clock_and_search_after_expansion() -> Result<()> {
  let (_tmp, project, app) = fixture("cinema-source", 860, 560)?;
  app.ready()?;
  let before = documents(&project)?;
  app.send(seek(7, 1))?;
  app.send(json!({"op":"inspector_panel","open":false}))?;
  app.send(json!({"op":"select_source","id":"summit","at":review_core::Time::millis(500)}))?;
  let sample = app.ready()?;
  let large = app.click_control("cinema")?;
  expanded(&large);
  same_frame(&sample, &large);
  let links = &large["inspector_rows"]["links"];
  assert!(links["cinema-scrubber"].is_null());
  assert!(links["source-scrubber"].is_array());
  app.capture("clip")?;
  app.send(json!({"op":"pointer_test","from":[430,links["source-scrubber"][1]]}))?;
  let moved = app.ready()?;
  assert_eq!(moved["at"], json!(review_core::Time::millis(1250)));
  let back = key(&app, "escape")?;
  same_frame(&back, &moved);
  assert_eq!(back["inspector"], false);
  let film = key(&app, "escape")?;
  assert!(film["source"].is_null());
  assert_eq!(film["at"], json!(review_core::Time::seconds(7)));
  for id in ["cabin", "bells"] {
    app.send(json!({"op":"select_source","id":id,"at":review_core::Time::ZERO}))?;
    let source = app.ready()?;
    let open = app.click_control("cinema")?;
    expanded(&open);
    same_frame(&source, &open);
    assert_eq!(
      open["inspector_rows"]["links"]["source-scrubber"].is_array(),
      id == "bells"
    );
    app.capture(id)?;
    let closed = app.click_control("cinema")?;
    same_frame(&closed, &open);
  }
  key(&app, "shift-f")?;
  let search = key(&app, "cmd-f")?;
  assert_eq!(search["cinema"], false);
  assert_eq!(search["find_open"], true);
  app.send(json!({"op":"text_test","text":"daybreak"}))?;
  let typing = key(&app, "shift-f")?;
  assert_eq!(typing["cinema"], false);
  key(&app, "enter")?;
  key(&app, "shift-f")?;
  let restored = key(&app, "cmd-3")?;
  assert_eq!(restored["inspector"], true);
  assert_eq!(restored["cinema"], false);
  assert!(!restored["library_query"].as_str().unwrap().is_empty());
  assert_eq!(documents(&project)?, before);
  app.quit()
}
