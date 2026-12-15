use super::*;

fn monitor(v: &Viewer) -> &Value {
  &v.state["view"]["source_monitor"]
}

#[test]
#[ignore = "controls both viewer projections without changing playback, focus or the edit"]
fn source_monitor_changes_are_independent_and_atomic() {
  let (_dir, mut v) = setup();
  assert_eq!(
    v.call(json!({"op":"capabilities"}))["data"]["source_monitor"],
    json!(["zoom", "center", "guides", "markers"])
  );
  assert!(monitor(&v).is_null());
  let configure = json!({"op":"view", "source_monitor":{"zoom":4., "center":[1.,0.],
    "guides":{"aspect":"9:16","thirds":true}}, "viewer_guides":{"center":true},
    "viewer_tools":true,"viewer_zoom":2.,"viewer_center":[0.25,0.75]});
  v.reject(configure.clone());
  v.change(source("match"));
  v.change(source("mark_match"));
  let before = v.state.clone();
  let cursor = v.watch_cursor();
  v.change(configure.clone());
  assert_ne!(cursor["view"], v.watch_cursor()["view"]);
  assert_eq!(v.state["view"]["viewer_tools_target"], "timeline");
  let source_view = monitor(&v).clone();
  assert_eq!(source_view["zoom"], 4.);
  assert_eq!(source_view["center"], json!([1., 0.]));
  assert_eq!(source_view["guides"]["thirds"], true);
  assert!(source_view["region"][0].as_f64().unwrap() > 0.35);
  assert!(source_view["region"][1].as_f64().unwrap() < 0.001);
  assert!(source_view["region"][2].as_f64().unwrap() > 0.999);
  assert!(source_view["guide_region"][0].as_f64().unwrap() > 0.3);
  assert_eq!(v.state["view"]["viewer_zoom"], 2.);
  assert_eq!(v.state["view"]["viewer_center"], json!([0.25, 0.75]));
  assert_eq!(v.state["view"]["viewer_guides"]["thirds"], false);
  assert_ne!(v.state["view"]["viewer_region"], source_view["region"]);
  for key in [
    "tape_ms",
    "source_ms",
    "source_viewer",
    "edit",
    "effects",
    "timeline_marks",
    "source_matches",
  ] {
    assert_eq!(v.state[key], before[key], "{key}");
  }
  for bad in [
    json!({"op":"view","viewer_tools":false,"source_monitor":{"zoom":0.99}}),
    json!({"op":"view","viewer_zoom":1.,"source_monitor":{"center":[0.,1.05]}}),
    json!({"op":"view","viewer_zoom":9.,"source_monitor":{"zoom":1.}}),
    json!({"op":"view","video_height":1,"source_monitor":{"zoom":1.}}),
    json!({"op":"view","viewer_tools":false,"source_monitor":{"guides":{"aspect":"4:3"}}}),
    json!({"op":"view","viewer_zoom":3.,"source_monitor":{"unknown":true}}),
    json!({"op":"view","cinema":true,"source_monitor":{"zoom":1.}}),
  ] {
    v.reject(bad);
  }
  assert_eq!(
    v.call(json!({"op":"state"}))["state"]["view"],
    v.state["view"]
  );
  v.change(json!({"op":"effects","action":"view","view":"framing_follow"}));
  assert!(v.state["view"]["viewer_guide_region"].is_null());
  assert_eq!(monitor(&v)["guide_region"], source_view["guide_region"]);
  v.change(clip("intro", 280));
  assert!(monitor(&v)["region"].is_null());
  assert!(monitor(&v)["guide_region"].is_null());
  v.reject(configure.clone());
  v.change(source("load_skim"));
  assert_eq!(monitor(&v), &source_view);
  v.change(source("hide"));
  assert!(monitor(&v)["region"].is_null());
  v.reject(configure);
  v.change(source("show"));
  assert_eq!(monitor(&v), &source_view);
  v.change(source("close"));
  assert!(monitor(&v).is_null());
  v.change(source("match"));
  assert_eq!(monitor(&v)["zoom"], 1.);
  assert_eq!(monitor(&v)["guides"]["enabled"], false);
  assert_eq!(v.state["view"]["viewer_zoom"], 2.);
}

#[test]
#[ignore = "measures guides in portrait source and landscape timeline coordinates"]
fn source_monitor_uses_the_recording_aspect_even_when_the_edit_is_landscape() {
  let (_dir, mut v) = setup_with(|root| {
    let ffmpeg = env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
    let status = Command::new(ffmpeg)
      .args([
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=90x160:r=25:d=1",
        "-an",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-g",
        "1",
      ])
      .arg(root.join("media/portrait.mp4"))
      .status()
      .unwrap();
    assert!(status.success());
  });
  v.change(
    json!({"op":"source_viewer","action":"load","source_file":"portrait.mp4","source_ms":240}),
  );
  v.change(json!({"op":"view","viewer_guides":{"aspect":"1:1"},
    "source_monitor":{"guides":{"aspect":"1:1"},"zoom":2.,"center":[0.,0.]}}));
  let check = |region: &Value, expected: [f64; 4]| {
    for (i, value) in expected.into_iter().enumerate() {
      assert!(
        (region[i].as_f64().unwrap() - value).abs() < 0.001,
        "{region}"
      );
    }
  };
  check(&monitor(&v)["guide_region"], [0., 0.21875, 1., 0.78125]);
  check(
    &v.state["view"]["viewer_guide_region"],
    [0.21875, 0., 0.78125, 1.],
  );
  assert_eq!(v.state["view"]["viewer_zoom"], 1.);
  v.change(source("match"));
  check(&monitor(&v)["guide_region"], [0.21875, 0., 0.78125, 1.]);
  assert_eq!(monitor(&v)["zoom"], 2.);
}

#[test]
#[ignore = "uses the source player's own frame clock and file marker numbering"]
fn source_monitor_markers_use_the_loaded_recording() {
  let (_dir, mut v) = setup_with(|root| {
    for (name, time) in [("intro", 200), ("middle", 1240)] {
      let path = root.join(format!("clips/{name}.json"));
      let mut clip: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
      clip["time_points"] = json!([{"time_ms":time,"description":"Turn"},
        {"time_ms":time+80,"end_ms":time+200,"description":"Glide"}]);
      fs::write(path, serde_json::to_vec(&clip).unwrap()).unwrap();
    }
  });
  v.change(source("match"));
  v.change(json!({"op":"view","source_monitor":{"markers":true}}));
  v.change(seek(1250));
  assert_eq!(monitor(&v)["marker"]["description"], "Turn");
  assert!(monitor(&v)["marker"]["file_marker"].is_null());
  assert_eq!(v.state["view"]["viewer_markers"], false);
  assert!(v.state["view"]["viewer_marker"].is_null());
  v.change(seek(1280));
  assert!(monitor(&v)["marker"].is_null());
  v.change(seek(1370));
  assert_eq!(monitor(&v)["marker"]["description"], "Glide");
  v.change(
    json!({"op":"source_viewer","action":"load","source_file":"sample.mp4","source_ms":1240}),
  );
  assert_eq!(monitor(&v)["marker"]["clip_id"], "middle");
  assert_eq!(monitor(&v)["marker"]["file_marker"], 3);
  v.change(seek(200));
  assert_eq!(monitor(&v)["marker"]["clip_id"], "intro");
  assert_eq!(monitor(&v)["marker"]["file_marker"], 1);
  v.change(clip("middle", 1250));
  assert!(monitor(&v)["marker"].is_null());
  assert_eq!(v.state["tape_ms"], 120);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks the actual split picture before and after independent monitor changes"]
fn source_monitor_preserves_the_other_picture_during_zoom_and_skim() {
  let (_dir, mut v) = setup();
  v.change(source("match"));
  v.change(json!({"op":"source_viewer","action":"focus","viewer":"source"}));
  v.change(json!({"op":"view","media_pool":false,"inspector":false,"viewer_tools":true}));
  let fit = v.capture();
  let (width, height) = fit.dimensions();
  // With both panels hidden, the two pictures fill the top of the window
  // symmetrically. Use interior pixels to exclude the controls and divider.
  let changed = |a: &image::RgbImage, b: &image::RgbImage| {
    let mut counts = [0, 0];
    for y in height / 4..height * 2 / 5 {
      for x in width / 20..width * 19 / 20 {
        let left = a.get_pixel(x, y).0;
        let right = b.get_pixel(x, y).0;
        if (0..3).any(|c| left[c].abs_diff(right[c]) > 10) {
          counts[usize::from(x >= width / 2)] += 1;
        }
      }
    }
    counts
  };
  v.change(json!({"op":"view","source_monitor":{"zoom":3.5,"center":[0.7,0.4]}}));
  let source_detail = v.capture();
  let [left, right] = changed(&fit, &source_detail);
  assert!(
    left > 1000 && right == 0,
    "Source zoom changed {left} left and {right} right pixels"
  );
  v.change(json!({"op":"view","viewer_zoom":2.25}));
  let both = v.capture();
  let [left, right] = changed(&source_detail, &both);
  assert!(
    right > 1000 && left == 0,
    "Timeline zoom changed {left} left and {right} right pixels"
  );
  v.change(clip("intro", 240));
  assert!(v.state["view"]["viewer_tools_target"].is_null());
  assert_eq!(changed(&both, &v.capture())[1], 0);
  v.change(json!({"op":"media_pool","action":"skim"}));
  assert_eq!(v.state["view"]["viewer_tools_target"], "source");
  assert_eq!(changed(&both, &v.capture()), [0, 0]);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "dispatches wheel, pinch, pan, reset and guide controls on each picture"]
fn source_monitor_routes_pointer_and_keys_to_the_intended_picture() {
  let (_dir, mut v) = setup();
  let press = |id: &str| json!({"op":"test_monitor","control":id});
  let drag =
    |control: &str, drag_px: i16| json!({"op":"test_monitor","control":control,"drag_px":drag_px});
  v.change(source("match"));
  v.change(json!({"op":"view","media_pool":false,"inspector":false}));
  let before = v.state.clone();
  v.change(press("source-zoom"));
  assert_eq!(v.state["view"]["viewer_tools_target"], "source");
  v.change(press("viewer-4x"));
  assert_eq!(monitor(&v)["zoom"], 4.);
  assert_eq!(v.state["view"]["viewer_zoom"], 1.);
  v.change(press("key-viewer-guides"));
  assert_eq!(monitor(&v)["guides"]["thirds"], true);
  assert_eq!(v.state["view"]["viewer_guides"]["enabled"], false);
  v.change(press("viewer-markers"));
  assert_eq!(monitor(&v)["markers"], true);
  v.change(press("timeline-zoom"));
  assert_eq!(v.state["view"]["viewer_tools_target"], "timeline");
  v.change(press("viewer-in"));
  assert_eq!(v.state["view"]["viewer_zoom"], 2.);
  v.change(press("key-viewer-fit"));
  assert_eq!(v.state["view"]["viewer_zoom"], 1.);
  assert_eq!(monitor(&v)["zoom"], 4.);
  v.change(press("key-switch-viewer"));
  v.change(press("key-viewer-fit"));
  assert_eq!(monitor(&v)["zoom"], 1.);
  v.change(press("pinch-primary-picture"));
  assert_eq!(v.state["view"]["viewer_zoom"], 2.);
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  let right = v.state["view"]["viewer_center"].clone();
  assert!(right[0].as_f64().unwrap() > 0.5);
  v.change(press("scroll-source-picture"));
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  assert_eq!(monitor(&v)["zoom"], 2.);
  let left = monitor(&v)["center"].clone();
  assert!(left[0].as_f64().unwrap() > 0.5);
  v.change(drag("cancel-source-pan", 40));
  assert_eq!(monitor(&v)["center"], left);
  v.change(drag("source-picture", 40));
  assert!(monitor(&v)["center"][0].as_f64().unwrap() < left[0].as_f64().unwrap());
  assert_eq!(v.state["view"]["viewer_center"], right);
  let panned = monitor(&v).clone();
  v.change(drag("primary-picture", -42));
  assert_ne!(v.state["view"]["viewer_center"], right);
  assert_eq!(monitor(&v), &panned);
  v.change(press("key-viewer-tools"));
  assert_eq!(v.state["view"]["viewer_tools"], false);
  assert_eq!(
    v.state["source_viewer"]["source_ms"],
    before["source_viewer"]["source_ms"]
  );
  assert_eq!(v.state["source_viewer"]["playing"], false);
  for key in ["tape_ms", "source_ms", "timeline_marks", "edit", "effects"] {
    assert_eq!(v.state[key], before[key], "{key}");
  }
}
