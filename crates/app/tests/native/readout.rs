//! The pointer and playhead can read different instants of a repeated lens.
use super::*;
use review_core::Time;

fn link(v: &Value, id: &str) -> [f64; 2] {
  serde_json::from_value(v["inspector_rows"]["links"][id].clone())
    .unwrap_or_else(|_| panic!("not drawn: {id}"))
}

fn point(app: &Hidden, xy: [f64; 2]) -> Result<Value> {
  app.send(json!({"op":"pointer_test","phase":"hover","from":xy}))?;
  app.view()
}

fn parked(a: &Value, b: &Value) {
  for field in [
    "token",
    "at",
    "placement",
    "source",
    "transition",
    "playing",
    "clock_generation",
    "shown_at",
    "shown_zoom",
    "camera_zoom",
    "timeline_speed",
    "presented",
    "zoom",
    "timeline_start",
  ] {
    assert_eq!(a[field], b[field], "{field}");
  }
}

#[test]
fn read_both_clock_mappings_then_follow_a_key_instead_of_a_rounded_pointer() -> Result<()> {
  let (_tmp, project, app) = fixture("read-curves", 934, 590)?;
  let change = app.send(
    json!({"op":"apply","token":app.ready()?["token"],"edits":super::framing::repeated_camera()}),
  )?;
  app.wait(|v| v["token"] == change["token"])?;
  app.send(json!({"op":"select_sequence","id":"twice"}))?;
  app.send(seek(3, 2))?;
  let saved = documents(&project)?;
  let before = app.ready()?;
  let y = link(&before, "timeline-camera")[1];
  let marker = link(&before, "camera-point");
  assert!((marker[0] - 259.75).abs() < 0.8);
  let join = [506.5, y];
  app.send(json!({"op":"start_trace","capacity":40}))?;
  let over = point(&app, join)?;
  parked(&before, &over);
  let hint = &over["curve_reading"];
  assert_eq!(hint["at"], json!(Time::millis(3750)));
  for (i, ms, speed) in [(0, 3750, "1.00×"), (1, 250, "2.00×")] {
    let shot = &hint["shots"][i];
    let frame = app.send(json!({"op":"picture","shot":"reframe","at":Time::millis(ms)}))?;
    assert_eq!(shot["number"], i + 1);
    assert_eq!(shot["zoom"], frame["camera"]["zoom"]);
    assert_eq!(shot["speed"], speed);
  }
  app.capture("join")?;
  let visible = app.view()?;
  let badge = link(&visible, "curve-reading");
  assert!((badge[0] - join[0]).abs() <= 1.);
  let left = point(&app, [join[0] - 2., y])?;
  parked(&before, &left);
  let across = app.wait(|v| {
    v["inspector_rows"]["links"]["curve-reading"][0]
      .as_f64()
      .is_some_and(|x| x < badge[0])
  })?;
  assert!((badge[0] - link(&across, "curve-reading")[0] - 2.).abs() <= 1.);
  assert_eq!(link(&visible, "camera-point"), marker);
  let moved = point(&app, [259., link(&visible, "timeline-speed")[1]])?;
  assert_eq!(moved["curve_reading"]["shots"][0]["speed"], "Hold");
  assert_eq!(
    moved["curve_reading"]["shots"][0]["zoom"],
    before["camera_zoom"]
  );
  parked(&before, &moved);
  app.capture("hold")?;
  let key = link(&before, "timeline-camera-key");
  let named = point(&app, key)?;
  assert!(named["curve_reading"].is_null());
  parked(&before, &named);
  let trace = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(trace["renders"], json!([]));
  app.send(json!({"op":"pointer_test","from":key}))?;
  assert_eq!(app.ready()?["at"], json!(Time::millis(500)));
  app.send(json!({"op":"pointer_test","from":join}))?;
  let clicked = app.ready()?;
  assert!(clicked["curve_reading"].is_null());
  assert_eq!(clicked["at"], hint["at"]);
  assert_eq!(clicked["camera_zoom"], hint["shots"][1]["zoom"]);
  let other = app.click_control("timeline-outgoing")?;
  assert_eq!(other["camera_zoom"], hint["shots"][0]["zoom"]);
  assert!(link(&other, "camera-point")[1] < link(&clicked, "camera-point")[1]);
  assert!(link(&other, "speed-point")[1] < link(&clicked, "speed-point")[1]);
  app.capture("outgoing")?;
  app.send(json!({"op":"timeline","zoom":10.,"start":0.45}))?;
  let wide = app.ready()?;
  let pin = [383., link(&wide, "timeline-camera")[1]];
  let hint = point(&app, pin)?;
  parked(&wide, &hint);
  app.capture("magnified")?;
  app.send(json!({"op":"pointer_test","from":pin}))?;
  assert_eq!(app.ready()?["at"], hint["curve_reading"]["at"]);
  assert_eq!(saved, documents(&project)?);
  app.quit()
}

#[test]
fn hover_keeps_a_source_open_and_clears_on_departure_and_expansion() -> Result<()> {
  let (_tmp, project, app) = fixture("read-parked", 1400, 803)?;
  let saved = documents(&project)?;
  app.send(seek(4, 1))?;
  app.send(json!({"op":"select_source","id":"summit","at":Time::millis(650)}))?;
  let source = app.ready()?;
  let row = link(&source, "timeline-camera")[1];
  for x in [125., 756., 1383.] {
    let hint = point(&app, [x, row])?;
    parked(&source, &hint);
    let at = &hint["curve_reading"]["at"];
    assert!(at.is_object(), "no free reading at {x}");
    let frame = app.send(json!({"op":"frame","sequence":"film","at":at}))?;
    assert_eq!(
      hint["curve_reading"]["shots"][0]["zoom"],
      frame["picture"]["camera"]["zoom"]
    );
    assert!(hint["curve_reading"]["shots"][0]["speed"].is_null());
  }
  app.capture("right")?;
  let gone = point(&app, [700., 170.])?;
  assert!(gone["curve_reading"].is_null());
  parked(&source, &gone);
  let again = point(&app, [682., row])?;
  assert!(again["curve_reading"].is_object());
  app.send(json!({"op":"key_test","key":"shift-f"}))?;
  assert!(app.ready()?["curve_reading"].is_null());
  app.send(json!({"op":"key_test","key":"escape"}))?;
  let back = app.ready()?;
  parked(&source, &back);
  assert!(back["curve_reading"].is_null());
  assert_eq!(saved, documents(&project)?);
  app.quit()
}
