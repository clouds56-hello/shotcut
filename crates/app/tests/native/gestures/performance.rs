//! Count actual GPUI sample changes while the mouse is down. A trace
//! taken only after mouse-up could hide a frozen reverse drag.
use super::*;

#[test]
#[ignore = "measure forward and reverse scrubs in a hidden optimized viewer"]
fn measure_continuous_scrubs() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let files = || ["first-light.review", "take.changes"].map(|p| fs::read(project.join(p)).unwrap());
  let before = files();
  let out = capture_directory("scrubbing")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  for (key, from, to) in [
    ("forward", 158, 462),
    ("reverse", 462, 158),
    ("cut", 682, 334),
    ("pair", 461, 158),
    ("source", 345, 1024),
    ("source-reverse", 1024, 345),
  ] {
    if key == "pair" {
      app.send(json!({"op":"compare_base"}))?;
      app.send(json!({"op":"compare_by","mode":"timeline"}))?;
    }
    if key == "source" {
      app.send(json!({"op":"compare","revision":null}))?;
      app.send(json!({"op":"inspect_input","id":"opening","at":{"ticks":0,"scale":1}}))?;
    }
    app.ready()?;
    let y = row_y(
      &app,
      if key.starts_with("source") {
        "source-scrubber"
      } else {
        "timeline-ruler"
      },
    )?;
    let click = |x| app.send(json!({"op":"pointer_test","from":[x,y]}));
    click(to)?;
    let expected = app.ready()?;
    click(from)?;
    let start = app.ready()?;
    assert_ne!(expected["at"], start["at"]);
    app.send(json!({"op":"start_trace","capacity":2048}))?;
    pointer(&app, "down", from, y)?;
    let began = Instant::now();
    for k in 1..=64 {
      let x = from + (to - from) * k / 64;
      pointer(&app, "move", x, y)?;
    }
    let held = app.view()?;
    let elapsed = began.elapsed();
    let paints = held["trace"]["paints"].as_u64().unwrap() as usize;
    pointer(&app, "up", to, 310.)?;
    let end = app.ready()?;
    let trace = app.send(json!({"op":"finish_trace"}))?;
    fs::write(out.join(format!("{key}.json")), serde_json::to_vec(&trace)?)?;
    assert_eq!(end["at"], expected["at"]);
    assert_eq!(end["shown_at"], end["at"]);
    assert_eq!(end["token"], start["token"]);
    assert_eq!(trace["discarded"], 0);
    assert_eq!(trace["loading_paints"], json!({"primary":0,"reference":0}));
    let mut changes = Vec::new();
    for p in trace["paints"]
      .as_array()
      .unwrap()
      .iter()
      .take(paints)
      .filter(|p| p["reference"] == false)
    {
      let at: review_core::Time = serde_json::from_value(p["visible"].clone())?;
      if changes.last() != Some(&at) {
        changes.push(at);
      }
    }
    let stale = trace["renders"]
      .as_array()
      .unwrap()
      .iter()
      .filter(|p| p["obsolete"] == true)
      .count();
    eprintln!(
      "{key} • {} ms • {} changes before release • {} requests • {stale} superseded",
      elapsed.as_millis(),
      changes.len().saturating_sub(1),
      trace["issued"]
    );
    ensure!(
      stale <= 1,
      "only the release may supersede a pending picture"
    );
    ensure!(changes.len() > 2, "missing intermediate pictures for {key}");
    ensure!(
      changes.windows(2).all(|t| (t[0] < t[1]) == (from < to)),
      "unexpected direction for {key}"
    );
  }
  assert!(before == files());
  app.quit()
}
