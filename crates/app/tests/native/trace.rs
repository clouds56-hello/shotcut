//! Count GPUI monitor paints rather than renderer completions. This is a
//! functional check. Leave performance thresholds to an optimized build.
use super::*;

#[test]
fn observe_two_monitors_and_keep_only_a_bounded_paint_history() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("trace")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let before = docs();
  let app = Hidden::open(&dir, &project, 1200, 810, &out)?;
  let initial = app.ready()?;
  assert!(initial["trace"].is_null());
  assert!(app.send(json!({"op":"finish_trace"})).is_err());
  for n in [0, 16385] {
    assert!(app.send(json!({"op":"start_trace","capacity":n})).is_err());
  }
  app.send(json!({"op":"compare","revision":initial["base"]}))?;
  app.wait(|v| v["ready"] == true && v["sides"] == 2)?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.ready()?;
  let bounded = app.send(json!({"op":"start_trace","capacity":1000}))?;
  assert_eq!(bounded["capacity"], 1000);
  assert!(app.send(json!({"op":"start_trace"})).is_err());
  app.send(seek(1, 4))?;
  app.ready()?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| {
    v["playing"] == true
      && v["audio_clock"] == true
      && v["presented"].as_u64() > Some(initial["presented"].as_u64().unwrap() + 8)
  })?;
  app.send(json!({"op":"pause"}))?;
  app.send(seek(4, 1))?;
  app.capture("paused")?;
  let trace = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(trace["discarded"], 0);
  let paints = trace["paints"].as_array().unwrap();
  assert!(
    paints
      .windows(2)
      .all(|p| p[0]["at_us"].as_u64() <= p[1]["at_us"].as_u64())
  );
  assert!(
    paints
      .iter()
      .any(|row| row["memory"]["footprint"].as_u64().is_some_and(|n| n > 0))
  );
  assert!(paints.iter().any(|row| {
    row["refresh"]["interval_us"]
      .as_u64()
      .is_some_and(|n| n > 0)
  }));
  for side in [true, false] {
    let frames = paints
      .iter()
      .filter(|event| event["reference"] == side)
      .collect::<Vec<_>>();
    assert!(frames.iter().any(|r| r["playing"] == true
      && r["audio"] == true
      && r["audio_queued"].as_u64().is_some_and(|n| n > 0)));
    assert!(frames.iter().any(|r| {
      r["timing"]["inputs"]["video_inputs"]
        .as_u64()
        .is_some_and(|x| x > 0)
    }));
    assert!(
      frames
        .iter()
        .filter_map(|r| r["timing"]["inputs"]["cursors"].as_u64())
        .all(|n| n <= 4)
    );
    assert!(frames.iter().any(|r| {
      r["timing"]["inputs"]["video_bytes"]
        .as_u64()
        .is_some_and(|n| n > 0)
    }));
    assert!(
      frames
        .iter()
        .all(|r| r["size"] == json!({"width":800,"height":450}))
    );
    let end = frames.last().unwrap();
    assert_eq!(end["slot"], 96);
    assert_eq!(end["visible"], seek(4, 1)["at"]);
    assert_eq!(end["target"], end["visible"]);
    assert!(
      end["timing"]["inputs"]["metal_bytes"]
        .as_u64()
        .is_some_and(|n| n > 0)
    );
  }
  assert!(app.view()?["trace"].is_null());
  app.send(json!({"op":"compare","revision":null}))?;
  app.send(json!({"op":"start_trace","capacity":2}))?;
  for t in [2, 6, 3, 8] {
    app.send(seek(t, 1))?;
    app.ready()?;
  }
  app.wait(|v| v["trace"]["discarded"].as_u64().is_some_and(|n| n > 0))?;
  let tail = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(tail["paints"].as_array().unwrap().len(), 2);
  assert_eq!(tail["paints"][1]["visible"], seek(8, 1)["at"]);
  assert_eq!(app.ready()?["token"], initial["token"]);
  assert!(before == docs());
  app.quit()
}

#[path = "trace/performance.rs"]
mod performance;
