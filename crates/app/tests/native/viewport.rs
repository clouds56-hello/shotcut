//! Browse a cut through the native track area, including a pinch that
//! arrives immediately after a keyboard shortcut.
use super::*;
use review_core::Time;

fn point(view: &Value, key: &str) -> [f64; 2] {
  serde_json::from_value(view["inspector_rows"]["links"][key].clone())
    .unwrap_or_else(|_| panic!("missing {key}"))
}

fn same_picture(before: &Value, after: &Value) {
  for key in [
    "at",
    "sequence_at",
    "shown_at",
    "camera_zoom",
    "shown_zoom",
    "timeline_speed",
    "transition",
    "placement",
    "source",
    "mode",
    "observer",
    "sides",
    "clock_generation",
    "presented",
    "playing",
    "token",
  ] {
    assert_eq!(before[key], after[key], "{key}");
  }
}

fn viewport(v: &Value, zoom: f64, left: f64) {
  for (key, value) in [("zoom", zoom), ("timeline_start", left)] {
    assert!(
      (v[key].as_f64().unwrap() - value).abs() < 1e-5,
      "{key} was {} instead of {value}",
      v[key]
    );
  }
}

#[test]
fn follow_an_offscreen_camera_key_without_moving_the_monitor() -> Result<()> {
  let (_tmp, project, app) = fixture("browse-curves", 934, 590)?;
  let edit = app.send(
    json!({"op":"apply","token":app.ready()?["token"],"edits":super::framing::repeated_camera()}),
  )?;
  app.wait(|v| v["token"] == edit["token"])?;
  app.send(json!({"op":"select_sequence","id":"twice"}))?;
  app.send(seek(3, 2))?;
  let saved = documents(&project)?;
  let parked = app.ready()?;
  let row = point(&parked, "timeline-camera");
  // The label and outer margins leave 825 px for the tracks.
  let mid = [506.5, row[1]];
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let wheel = |at: [f64; 2], dx: f64, dy: f64, alt: bool| {
    app.send(json!({"op":"scroll_test","at":at,"delta":dy,"horizontal":dx,"alt":alt}))
  };
  let pinch = |at: [f64; 2], delta: f64| app.send(json!({"op":"pinch_test","at":at,"delta":delta}));
  app.send(json!({"op":"start_trace","capacity":40}))?;
  wheel(mid, 0., -825., false)?;
  viewport(&app.view()?, 1., 0.);
  key("=")?;
  viewport(&app.view()?, 2., 0.);
  pinch(mid, 1.)?;
  viewport(&app.view()?, 4., 0.125);
  wheel(mid, 0., 120., true)?;
  viewport(&app.view()?, 8., 0.1875);
  wheel(mid, 0., -825., false)?;
  let earlier = app.view()?;
  viewport(&earlier, 8., 0.3125);
  assert_eq!(earlier["curve_reading"]["at"], json!(Time::new(45, 16)?));
  wheel(mid, -825., 10., false)?;
  let panned = app.ready()?;
  viewport(&panned, 8., 0.4375);
  same_picture(&parked, &panned);
  let hint = &panned["curve_reading"];
  assert_eq!(hint["at"], json!(Time::millis(3750)));
  assert_eq!(hint["shots"].as_array().unwrap().len(), 2);
  assert_eq!(hint["x"], earlier["curve_reading"]["x"]);
  app.capture("join")?;
  let restored = app.click_control("center-timeline")?;
  viewport(&restored, 8., 0.1375);
  same_picture(&parked, &restored);
  let rate = point(&restored, "timeline-speed");
  wheel(rate, -60000., 0., false)?;
  viewport(&app.view()?, 8., 0.875);
  wheel(point(&restored, "timeline-ruler"), 0., 60000., false)?;
  let first = app.ready()?;
  viewport(&first, 8., 0.);
  same_picture(&parked, &first);
  app.capture("key")?;
  let link = point(&app.view()?, "timeline-camera-key");
  assert!((link[0] - 534.).abs() < 1.);
  let trace = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(trace["renders"], json!([]));
  app.send(json!({"op":"pointer_test","from":link}))?;
  assert_eq!(app.ready()?["at"], json!(Time::millis(500)));
  key("-")?;
  viewport(&app.view()?, 4., 0.);
  key("0")?;
  viewport(&app.view()?, 1., 0.);
  assert_eq!(saved, documents(&project)?);
  app.quit()
}

#[test]
fn keep_the_source_and_comparison_clocks_during_navigation() -> Result<()> {
  let (_tmp, project, app) = fixture("browse-parked", 1400, 803)?;
  let saved = documents(&project)?;
  app.send(seek(4, 1))?;
  app.send(json!({"op":"select_source","id":"summit","at":Time::millis(650)}))?;
  let source = app.ready()?;
  let wheel = |at: [f64; 2], dy: f64, alt: bool| {
    app.send(json!({"op":"scroll_test","at":at,"delta":dy,"alt":alt}))
  };
  // A quarter of the track width from the left edge.
  let anchor = [436.25, point(&source, "timeline-shots")[1]];
  wheel(anchor, 240., true)?;
  viewport(&app.view()?, 4., 0.1875);
  wheel(anchor, -316.25, false)?;
  let parked = app.ready()?;
  viewport(&parked, 4., 0.25);
  same_picture(&source, &parked);
  app.capture("source")?;
  app.send(json!({"op":"select_source","id":null}))?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.send(json!({"op":"timeline","zoom":4.0,"start":0.0}))?;
  let pair = app.ready()?;
  let upper = point(&pair, "reference-shots");
  wheel(upper, -632.5, false)?;
  let moved = app.ready()?;
  viewport(&moved, 4., 0.125);
  same_picture(&pair, &moved);
  app.capture("both")?;
  let at = point(&moved, "timeline-ruler");
  app.send(json!({"op":"pointer_test","phase":"down","from":at}))?;
  app.send(json!({"op":"pinch_test","at":at,"delta":1.}))?;
  viewport(&app.view()?, 4., 0.125);
  app.send(json!({"op":"pointer_test","phase":"up","from":at}))?;
  app.ready()?;
  assert_eq!(saved, documents(&project)?);
  app.quit()
}
