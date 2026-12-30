//! Count GPUI monitor paints rather than renderer completions. This is a
//! functional check. Leave performance thresholds to an optimized build.
use super::*;

#[cfg(target_os = "macos")]
const DEVICE_MEMORY: &str = "metal_bytes";
#[cfg(windows)]
const DEVICE_MEMORY: &str = "gpu_bytes";

#[path = "trace/inspector.rs"]
mod inspector;
#[path = "trace/position.rs"]
mod position;

#[test]
fn observe_two_monitors_and_keep_only_a_bounded_paint_history() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = fixture_path(&tmp)?;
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
  let paired = app.capture("paused")?;
  let trace = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(trace["discarded"], 0);
  let paints = trace["paints"].as_array().unwrap();
  let renders = trace["renders"].as_array().unwrap();
  assert_eq!(trace["discarded_renders"], 0);
  assert!(trace["issued"].as_u64().unwrap() >= renders.len() as u64);
  let mut requests = std::collections::BTreeMap::new();
  for render in renders {
    let id = render["request"].as_u64().unwrap();
    assert!(requests.insert(id, render).is_none());
    let [queued, start, finish, received] =
      ["queued_us", "started_us", "finished_us", "received_us"]
        .map(|k| render[k].as_u64().unwrap());
    assert!(queued <= start && start <= finish && finish <= received);
    if let Some(wait) = render["behind"].as_object() {
      assert!(matches!(
        wait["kind"].as_str(),
        Some("picture" | "strip" | "file" | "thumbnail")
      ));
      let us = wait["us"].as_u64().unwrap();
      assert!(us > 0 && us <= start - queued);
    }
    assert_eq!(render["failed"], false);
    let display = &render["presentation"];
    assert!(display["pooled_surfaces"].as_u64().unwrap() <= display["surfaces"].as_u64().unwrap());
    assert!(display["acquire_us"].as_u64().unwrap() <= display["submit_us"].as_u64().unwrap());
    if render["cancelled"] == true {
      assert_eq!(render["obsolete"], true);
      assert!(display["surfaces"].as_u64().unwrap() < 2);
    } else {
      assert_eq!(display["surfaces"], 2);
    }
    let sources = &render["inputs"];
    let video = sources["video_us"].as_u64().unwrap();
    let preparation: u64 = ["cursor_us", "seek_us", "read_us", "import_us"]
      .map(|k| sources["reader"][k].as_u64().unwrap())
      .iter()
      .sum();
    assert!(video >= preparation);
    let total = sources["source_us"].as_u64().unwrap()
      + display["submit_us"].as_u64().unwrap()
      + display["wait_us"].as_u64().unwrap();
    assert!(finish - start >= total);
  }
  assert!(
    renders
      .iter()
      .any(|r| r["inputs"]["reader"]["decoded"].as_u64() > Some(0))
  );
  for paint in paints.iter().filter(|p| !p["timing"].is_null()) {
    let timing = &paint["timing"];
    let job = requests[&timing["request"].as_u64().unwrap()];
    assert_eq!(job["cancelled"], false);
    assert_eq!(job["epoch"], paint["epoch"]);
    assert_eq!(job["at"], paint["visible"]);
    assert_eq!(job["presentation"], timing["presentation"]);
    assert_eq!(job["inputs"], timing["inputs"]);
    assert!(job["received_us"].as_u64() <= paint["at_us"].as_u64());
  }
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
  for row in paints {
    let refresh = &row["refresh"];
    let surface = refresh["surface_us"]
      .as_u64()
      .context("missing GPUI transfer time")?;
    if refresh["interval_us"].as_u64().unwrap() > 0 {
      ensure!(refresh["paint_us"].as_u64().unwrap() >= surface);
    }
  }
  assert!(
    paints
      .iter()
      .all(|paint| paint["dispatch"]["turn_wakes"] == 0)
  );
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
      end["timing"]["inputs"][DEVICE_MEMORY]
        .as_u64()
        .is_some_and(|n| n > 0)
    );
  }
  assert!(app.view()?["trace"].is_null());

  // Alternate direction across the cut. An interrupted pair must never
  // paint either monitor and the final seek must settle on both sides.
  app.send(json!({"op":"start_trace","capacity":1024}))?;
  for i in 0..55 {
    app.send(seek(if i % 2 == 0 { i } else { 203 - i }, 24))?;
  }
  app.send(seek(4, 1))?;
  let settled = app.ready()?;
  assert_eq!(settled["shown_at"], seek(4, 1)["at"]);
  assert_eq!(settled["sides"], 2);
  assert_eq!(settled["token"], initial["token"]);
  let after = app.capture("settled")?;
  assert!(monitor_distance(&paired, &after) < 0.2);
  let burst = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(burst["loading_paints"], json!({"primary":0,"reference":0}));
  let paints = burst["paints"].as_array().unwrap();
  let last = |side| paints.iter().rfind(|p| p["reference"] == side).unwrap();
  for side in [true, false] {
    assert_eq!(last(side)["visible"], seek(4, 1)["at"]);
    assert_eq!(last(side)["timing"]["presentation"]["surfaces"], 2);
  }
  assert_eq!(
    last(true)["timing"]["request"],
    last(false)["timing"]["request"]
  );
  for job in burst["renders"].as_array().unwrap() {
    assert_eq!(job["failed"], false);
    if job["cancelled"] == true {
      assert_eq!(job["obsolete"], true);
      assert!(
        paints
          .iter()
          .all(|p| p["timing"]["request"] != job["request"])
      );
    }
  }
  app.send(json!({"op":"compare","revision":null}))?;
  app.ready()?;
  app.send(json!({"op":"start_trace","capacity":128}))?;
  let fixed = app.wait(|v| v["trace"]["paints"].as_u64() > Some(0))?;
  // Read-only status requests must not pump frames in an idle viewer.
  for _ in 0..12 {
    assert_eq!(app.view()?["at"], fixed["at"]);
  }
  let idle = app.send(json!({"op":"finish_trace"}))?;
  ensure!(
    idle["paints"].as_array().unwrap().len() <= 4,
    "idle redraw loop"
  );
  app.send(json!({"op":"start_trace","capacity":2}))?;
  for t in [2, 6, 3, 8] {
    app.send(seek(t, 1))?;
    app.ready()?;
  }
  app.wait(|v| v["trace"]["discarded"].as_u64().is_some_and(|n| n > 0))?;
  let tail = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(tail["paints"].as_array().unwrap().len(), 2);
  assert_eq!(tail["renders"].as_array().unwrap().len(), 2);
  assert!(tail["discarded_renders"].as_u64().unwrap() >= 2);
  assert_eq!(tail["renders"][1]["at"], seek(8, 1)["at"]);
  assert_eq!(tail["renders"][1]["presentation"]["surfaces"], 1);
  assert_eq!(
    tail["renders"][1]["request"],
    tail["paints"][1]["timing"]["request"]
  );
  assert_eq!(tail["paints"][1]["visible"], seek(8, 1)["at"]);
  assert_eq!(app.ready()?["token"], initial["token"]);
  assert!(before == docs());
  app.quit()
}

#[path = "trace/clock.rs"]
mod clock;
#[path = "trace/performance.rs"]
mod performance;

#[test]
fn audio_starvation_parks_both_panes_and_a_seek_cancels_the_wait() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = fixture_path(&tmp)?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let docs = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let before = docs();
  let out = capture_directory("audio-gap")?;
  let app = Hidden::open(&dir, &project, 1170, 770, &out)?;
  let initial = app.ready()?;
  let block = |blocked| app.send(json!({"op":"delay_audio_test","blocked":blocked}));
  assert!(block(true).is_err());
  app.send(json!({"op":"compare","revision":initial["base"]}))?;
  app.wait(|v| v["ready"] == true && v["sides"] == 2)?;
  app.send(json!({"op":"start_trace"}))?;
  app.send(json!({"op":"play"}))?;
  let playing = app.wait(|v| v["audio_clock"] == true && v["at"] != initial["at"])?;
  let park = |n| -> Result<Value> {
    block(true)?;
    let state = app.wait(|v| v["audio_buffering"] == true && v["ready"] == true)?;
    assert_eq!(state["clock_generation"], playing["clock_generation"]);
    assert_eq!(state["at"], state["shown_at"]);
    assert_eq!(state["a_at"], state["at"]);
    assert_eq!(state["sides"], 2);
    assert_eq!(state["audio_queued"], 0);
    assert_eq!(state["audio_rebuffers"], n);
    assert!(state["audio_warning"].is_null());
    assert_eq!(state["playing"], true);
    Ok(state)
  };
  let stalled = park(1)?;
  app.capture("waiting")?;
  // A connected source may take longer than the device clock watchdog
  // to return samples. Silence must not take over the two pictures.
  thread::sleep(Duration::from_millis(3300));
  let held = app.ready()?;
  assert_eq!(held["at"], stalled["at"]);
  assert_eq!(held["audio_clock"], true);
  assert_eq!(held["audio_buffering"], true);
  assert!(held["audio_warning"].is_null());
  assert_eq!(held["clock_generation"], stalled["clock_generation"]);
  block(false)?;
  let resumed = app.wait(|v| v["audio_buffering"] == false && v["at"] != stalled["at"])?;
  assert_eq!(resumed["audio_clock"], true);
  assert_eq!(resumed["clock_generation"], playing["clock_generation"]);
  assert_eq!(resumed["audio_rebuffers"], 1);
  assert!(resumed["audio_queued"].as_u64() > Some(0));
  assert!(resumed["audio_warning"].is_null());
  let second = park(2)?;
  app.send(seek(5, 1))?;
  let moved = app.wait(|v| {
    v["audio_clock"] == true
      && v["audio_queued"].as_u64() > Some(0)
      && v["at"] != second["at"]
      && v["at"] != seek(5, 1)["at"]
  })?;
  assert_ne!(moved["clock_generation"], playing["clock_generation"]);
  assert_eq!(moved["audio_rebuffers"], 0);
  assert_eq!(moved["audio_buffering"], false);
  assert!(moved["audio_warning"].is_null());
  app.send(json!({"op":"pause"}))?;
  let paused = app.ready()?;
  assert_eq!(paused["playing"], false);
  assert_eq!(paused["token"], initial["token"]);
  app.capture("recovered")?;
  let log = app.send(json!({"op":"finish_trace"}))?;
  let frames = log["paints"].as_array().unwrap();
  for side in [false, true] {
    assert!(frames.iter().any(|p| p["reference"] == side
      && p["audio_buffering"] == true
      && p["audio_rebuffers"] == 1
      && p["visible"] == stalled["at"]));
    assert!(frames.iter().any(|p| p["reference"] == side
      && p["audio_buffering"] == false
      && p["audio_rebuffers"] == 1
      && p["audio"] == true));
  }
  assert!(before == docs());
  app.quit()
}

#[test]
fn a_silent_stall_keeps_the_requested_pair_and_seeks_can_interrupt_it() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = fixture_path(&tmp)?;
  let out = capture_directory("picture-gap")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let files = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let original = files();
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.send(json!({"op":"mute","muted":true}))?;
  app.ready()?;
  app.send(json!({"op":"start_trace","capacity":1024}))?;
  let block = |blocked: bool| app.send(json!({"op":"delay_video_test","blocked":blocked}));
  let park = |n: u64| -> Result<_> {
    block(true)?;
    let v = app.wait(|v| v["video_buffering"] == true && v["video_rebuffers"] == n)?;
    assert_eq!(v["playing"], true);
    assert_eq!(v["ready"], false);
    assert_eq!(v["audio_buffering"], false);
    assert_eq!(v["audio_clock"], false);
    assert_eq!(v["sides"], 2);
    Ok(v)
  };
  app.send(json!({"op":"play"}))?;
  let start = app.wait(|v| v["playing"] == true && v["at"] != seek(0, 1)["at"])?;
  let stalled = park(1)?;
  for side in ["shown_a_at", "shown_b_at"] {
    assert_eq!(stalled[side], stalled["shown_at"]);
    assert_ne!(stalled[side], stalled["at"]);
  }
  app.readback("stalled")?;
  thread::sleep(Duration::from_millis(260));
  assert_eq!(app.view()?["at"], stalled["at"]);
  block(false)?;
  let renewed = app.wait(|v| v["video_buffering"] == false && v["at"] != stalled["at"])?;
  assert_eq!(renewed["video_rebuffers"], 1);
  assert_eq!(renewed["clock_generation"], start["clock_generation"]);
  park(2)?;
  app.send(seek(6, 1))?;
  let moved = app.wait(|v| {
    v["playing"] == true && v["video_buffering"] == false && v["at"] != seek(6, 1)["at"]
  })?;
  assert_eq!(moved["video_rebuffers"], 0);
  assert_ne!(moved["clock_generation"], start["clock_generation"]);
  park(1)?;
  app.send(json!({"op":"pause"}))?;
  let stopped = app.ready()?;
  assert_eq!(stopped["video_buffering"], false);
  assert_eq!(stopped["shown_at"], stopped["at"]);
  app.capture("recovered")?;
  let trace = app.send(json!({"op":"finish_trace"}))?;
  let paints = trace["paints"].as_array().unwrap();
  for side in [true, false] {
    assert!(paints.iter().any(|p| p["reference"] == side
      && p["video_buffering"] == true
      && p["target"] == stalled["at"]
      && p["video_rebuffers"] == 1));
  }
  assert!(original == files());
  app.quit()
}

#[test]
fn starting_playback_waits_for_the_first_pair_and_can_be_cancelled() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = fixture_path(&tmp)?;
  let out = capture_directory("first-motion")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let files = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let original = files();
  let app = Hidden::open(&dir, &project, 1210, 820, &out)?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  let hold = |blocked| app.send(json!({"op":"delay_video_test","blocked":blocked}));
  for muted in [true, false] {
    app.send(json!({"op":"mute","muted":muted}))?;
    app.send(seek(1, 1))?;
    app.ready()?;
    let key = if muted { "silent" } else { "audible" };
    app.send(json!({"op":"start_trace","capacity":512}))?;
    hold(true)?;
    app.send(json!({"op":"play"}))?;
    thread::sleep(Duration::from_millis(190));
    let frozen = app.view()?;
    assert_eq!(frozen["playing"], true);
    assert_eq!(frozen["audio_clock"], !muted);
    assert_eq!(frozen["at"], seek(1, 1)["at"], "{key}");
    assert_eq!(frozen["shown_at"], frozen["at"]);
    assert_eq!(frozen["video_rebuffers"], 0);
    assert_eq!(frozen["video_buffering"], true);
    assert_eq!(frozen["audio_peak"], 0.);
    // Keep PNG conversion outside the 500 ms startup deadline. A
    // slow readback can otherwise turn this into the timeout case.
    let release = hold(false)?;
    assert_eq!(release["preparing_playback"], true, "{key}");
    assert_eq!(release["at"], frozen["at"]);
    let moved = app
      .wait(|v| v["playing"] == true && v["at"] != frozen["at"] && v["at"] != seek(25, 24)["at"])?;
    assert_eq!(moved["clock_generation"], frozen["clock_generation"]);
    app.send(json!({"op":"pause"}))?;
    app.ready()?;
    let trace = app.send(json!({"op":"finish_trace"}))?;
    for reference in [true, false] {
      let first = trace["paints"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["reference"] == reference && p["playing"] == true)
        .filter_map(|p| p["slot"].as_u64())
        .find(|&n| n > 24);
      assert_eq!(first, Some(25), "{key}, side A {reference}");
    }

    // In a separate run, keep frames back even after the grace period.
    // The audio clock keeps running while a silent player waits for video.
    app.send(seek(1, 1))?;
    app.ready()?;
    hold(true)?;
    app.send(json!({"op":"play"}))?;
    let waiting = app.wait(|v| v["preparing_playback"] == true && v["video_buffering"] == true)?;
    app.readback(key)?;
    let late = app.wait(|v| {
      v["preparing_playback"] == false
        && if muted {
          v["video_rebuffers"] == 1 && v["video_buffering"] == true
        } else {
          v["audio_peak"].as_f64() > Some(0.) && v["at"] != waiting["at"]
        }
    })?;
    assert_eq!(late["shown_at"], waiting["shown_at"]);
    assert_eq!(late["shown_a_at"], late["shown_b_at"]);
    assert_eq!(late["audio_clock"], !muted);
    assert_eq!(late["video_buffering"], muted);
    assert_eq!(late["ready"], false);
    hold(false)?;
    let resumed =
      app.wait(|v| v["ready"] == true && v["playing"] == true && v["at"] != late["at"])?;
    assert_eq!(resumed["clock_generation"], waiting["clock_generation"]);
    assert_eq!(resumed["shown_a_at"], resumed["at"]);
    assert_eq!(resumed["shown_b_at"], resumed["at"]);
    app.send(json!({"op":"pause"}))?;
    app.ready()?;
  }
  app.send(seek(4, 1))?;
  app.ready()?;
  hold(true)?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["video_buffering"] == true)?;
  app.send(json!({"op":"pause"}))?;
  let parked = app.ready()?;
  assert_eq!(parked["playing"], false);
  assert_eq!(parked["at"], seek(4, 1)["at"]);
  assert_eq!(parked["video_buffering"], false);
  hold(true)?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["video_buffering"] == true)?;
  app.send(seek(6, 1))?;
  let after = app.wait(|v| {
    v["playing"] == true && v["at"] != seek(6, 1)["at"] && v["audio_peak"].as_f64() > Some(0.)
  })?;
  assert_eq!(after["video_rebuffers"], 0);
  app.send(json!({"op":"pause"}))?;
  assert_eq!(files(), original);
  app.quit()
}
