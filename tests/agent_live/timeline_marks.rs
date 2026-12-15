use super::*;

fn project() -> (tempfile::TempDir, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  narrow_session(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "project.json", "--resume"]);
  v.change(open("first"));
  (dir, v)
}

fn open(id: &str) -> Value {
  json!({"op":"project","action":"open","sequence_id":id})
}

fn action(name: &str) -> Value {
  json!({"op":"timeline_marks","action":name})
}

fn set(start: u64, end: u64) -> Value {
  json!({"op":"timeline_marks","action":"set","start_ms":start,"end_ms":end})
}

fn seek(ms: u64) -> Value {
  json!({"op":"seek","tape_ms":ms})
}

#[test]
#[ignore = "uses a private project to check marked playback across cuts, holds and a dissolve"]
fn output_edges_include_the_last_frame_without_selecting_the_next_shot() {
  let (_dir, mut v) = project();
  let caps = v.call(json!({"op":"capabilities"}));
  assert!(
    caps["data"]["timeline_marks_actions"]
      .as_array()
      .unwrap()
      .contains(&json!("adjust"))
  );
  let original = v.timeline();
  let cursor = v.watch_cursor();
  v.reject(set(120, 120));
  v.reject(set(0, 1361));
  v.reject(action("play"));
  v.change(set(32, 101));
  let m = &v.state["timeline_marks"];
  assert_eq!(m["range"], json!(32..101));
  assert_eq!(m["frames"], 4);
  assert_eq!(m["last_frame_ms"], 100);
  assert_eq!(m["duration_ms"], 69);
  assert_eq!(m, &v.call(action("state"))["data"]);
  let after = v.watch_cursor();
  assert_ne!(cursor["playback"], after["playback"]);
  assert_eq!(cursor["edit"], after["edit"]);
  assert_eq!(cursor["timeline"], after["timeline"]);
  v.change(set(66, 320));
  let play = v.call(action("play"));
  assert_eq!(play["data"]["playback"], "once");
  finished(&mut v);
  assert_eq!(v.state["tape_ms"], 300);
  assert_eq!(v.state["shot_id"], "first-shot-id");
  assert!(v.state["timeline_marks"]["playback"].is_null());
  v.change(set(200, 760));
  v.call(action("loop"));
  until(&v, |s| {
    s["tape_ms"].as_u64().is_some_and(|t| t >= 400) && s["timeline_marks"]["playback"] == "loop"
  });
  until(&v, |s| {
    s["tape_ms"].as_u64().is_some_and(|t| t < 320) && s["playing"] == true
  });
  let paused = v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(paused["state"]["revision"].as_u64().unwrap());
  assert_eq!(v.state["timeline_marks"]["range"], json!(200..760));
  assert_eq!(v.timeline(), original);
  v.change(
    json!({"op":"speed","action":"set_curve","shot_id":"first-shot-id",
    "speed":{"rate":2,"keyframes":[{"source_ms":1160,"hold_ms":300}]}}),
  );
  v.change(seek(133));
  v.change(action("in"));
  v.change(seek(266));
  v.change(action("out"));
  assert_eq!(v.state["timeline_marks"]["range"], json!(133..300));
  v.change(action("go_in"));
  assert_eq!(v.state["tape_ms"], 133);
  assert_eq!(v.state["source_ms"], 1160);
  v.change(action("go_out"));
  assert_eq!(v.state["tape_ms"], 266);
  assert_eq!(v.state["source_ms"], 1160);
  v.change(json!({"op":"transition","action":"set","from":"first-shot-id","to":"cutaway","kind":"dissolve","duration_ms":200}));
  v.change(seek(365));
  v.change(action("shot"));
  assert_eq!(v.state["timeline_marks"]["range"], json!(360..860));
  v.change(seek(355));
  v.change(action("shot"));
  assert_eq!(v.state["timeline_marks"]["range"], json!(0..360));
  v.change(action("clear"));
  assert!(v.state["timeline_marks"].is_null());
}

#[test]
#[ignore = "marks a background tab in a hidden project and checks focus, history and watch"]
fn marks_stay_on_their_own_timeline_without_mutating_an_edit() {
  let (_dir, mut v) = project();
  v.change(seek(520));
  v.change(action("shot"));
  assert_eq!(v.state["timeline_marks"]["range"], json!(320..920));
  v.change(open("second"));
  assert!(v.state["timeline_marks"].is_null());
  v.change(set(30, 200));
  let before = v.watch_cursor();
  let at = v.state["tape_ms"].clone();
  let original = v.state["edit"].clone();
  let background = |mut command: Value| {
    command["target_sequence"] = json!("first");
    command
  };
  for name in ["play", "loop", "go_in", "go_out", "zoom"] {
    v.reject(background(action(name)));
  }
  let mut stale = background(set(100, 1200));
  stale["if_timeline"] = json!("stale");
  v.reject(stale);
  let data = v.change(background(set(100, 1200)));
  assert_eq!(data["range"], json!(100..1200));
  assert_eq!(data["sequence_id"], "first");
  assert_eq!(v.call(background(action("state")))["data"], data);
  assert_eq!(v.state["timeline_marks"]["range"], json!(30..200));
  assert_eq!(v.state["tape_ms"], at);
  assert_eq!(v.state["edit"], original);
  let after = v.watch_cursor();
  assert_ne!(before["playback"], after["playback"]);
  assert_eq!(before["edit"], after["edit"]);
  v.change(background(
    json!({"op":"remove","shot_id":"second-shot-id"}),
  ));
  v.change(open("first"));
  assert_eq!(v.state["tape_ms"], 520);
  assert_eq!(v.state["timeline_marks"]["range"], json!(100..920));
  v.change(json!({"op":"project","action":"library"}));
  assert!(v.state["timeline_marks"].is_null());
  v.reject(action("in"));
  assert_eq!(
    v.call(background(action("state")))["data"]["range"],
    json!(100..920)
  );
  v.change(open("second"));
  assert_eq!(v.state["timeline_marks"]["range"], json!(30..200));
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "operates the real range handles and hotkeys in a narrow hidden window"]
fn ruler_grips_toolbar_and_shortcuts_share_one_output_selection() {
  let (_dir, mut v) = project();
  let click = |control| json!({"op":"test_monitor","control":control});
  let drag = |edge, delta_px, cancel| json!({"op":"marks","action":"test_drag","edge":edge,"delta_px":delta_px,"cancel":cancel});
  let original = v.timeline();
  v.change(seek(333));
  v.change(click("key-mark-in"));
  assert_eq!(v.state["timeline_marks"]["in_ms"], 333);
  assert!(v.state["timeline_marks"]["out_ms"].is_null());
  v.change(seek(866));
  v.change(click("timeline-out"));
  assert_eq!(v.state["timeline_marks"]["range"], json!(333..900));
  v.change(click("key-go-in"));
  assert_eq!(v.state["tape_ms"], 333);
  v.change(click("key-go-out"));
  assert_eq!(v.state["tape_ms"], 866);
  let original_range = v.state["timeline_marks"].clone();
  let frame = v.capture();
  // Find the amber rule at its expected timeline coordinates and inspect
  // the two independent grips above it, allowing for antialiasing.
  let amber = |x, y| {
    let [r, g, b] = frame.get_pixel(x, y).0;
    r > 210 && g.abs_diff(190) < 36 && b.abs_diff(99) < 35
  };
  let x = |ms| 114 + (frame.width() - 132) * ms / 1360;
  let (left, right) = (x(333u32), x(900u32));
  let rule = (20..frame.height())
    .find(|&y| (left..right).filter(|&x| amber(x, y)).count() > (right - left) as usize * 9 / 10)
    .expect("Marked range is missing from the ruler");
  for start in [left - 11, right + 1] {
    let count = (rule - 17..rule - 2)
      .map(|y| (start..start + 10).filter(|&x| amber(x, y)).count())
      .sum::<usize>();
    assert!(
      count > 75,
      "Missing handle near x={start}, y={rule}: {count}"
    );
  }
  v.change(drag("in", 100, true));
  assert_eq!(v.state["timeline_marks"], original_range);
  assert_eq!(v.state["tape_ms"], 866);
  v.change(drag("in", 100, false));
  // 100 px on the 688 px ruler adds 198 ms. The frame containing
  // 531 ms starts at 500 ms and the original Out stays at 900 ms.
  assert_eq!(v.state["timeline_marks"]["in_ms"], 500);
  assert_eq!(v.state["timeline_marks"]["out_ms"], 900);
  v.change(drag("out", -800, false));
  assert_eq!(v.state["timeline_marks"]["frames"], 1);
  assert_eq!(v.state["timeline_marks"]["in_ms"], v.state["tape_ms"]);
  v.change(click("timeline-range-zoom"));
  assert_eq!(v.state["view"]["viewport_span_ms"], 1000);
  v.change(click("fit-tape"));
  assert_eq!(v.state["view"]["viewport_span_ms"], 1360);
  v.change(click("key-zoom-selection"));
  assert_eq!(v.state["view"]["viewport_span_ms"], 1000);
  v.change(click("fit-tape"));
  v.change(click("key-clear-in"));
  assert!(v.state["timeline_marks"]["in_ms"].is_null());
  v.change(click("key-clear-out"));
  assert!(v.state["timeline_marks"].is_null());
  v.change(click("key-mark-shot"));
  assert_eq!(v.state["timeline_marks"]["range"], json!(320..920));
  v.change(click("key-clear-marks"));
  v.change(click("timeline-shot"));
  assert_eq!(v.state["timeline_marks"]["range"], json!(320..920));
  v.change(click("timeline-clear"));
  v.change(seek(100));
  v.change(click("timeline-in"));
  v.change(click("key-mark-out"));
  assert_eq!(v.state["timeline_marks"]["range"], json!(100..133));
  v.change(set(133, 860));
  for name in ["timeline-play", "key-around"] {
    v.call(click(name));
    until(&v, |s| s["timeline_marks"]["playback"] == "once");
    finished(&mut v);
    assert_eq!(v.state["tape_ms"], 833);
  }
  for name in ["timeline-loop", "key-loop"] {
    v.call(click(name));
    until(&v, |s| {
      s["timeline_marks"]["playback"] == "loop" && s["playing"] == true
    });
    let paused = v.call(json!({"op":"transport","action":"pause"}));
    v.wait_for(paused["state"]["revision"].as_u64().unwrap());
  }
  assert_eq!(v.timeline(), original);
}

#[test]
#[ignore = "watches a hidden A/B monitor wrap a short loop and a streaming loop"]
fn repeated_playback_keeps_both_versions_ready_and_preserves_their_own_marks() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  fixtures(&root);
  let mut v = Viewer::launch(&root);
  v.change(json!({"op":"sequence","shots":[{"segment_id":"intro"},{"segment_id":"middle"},{"segment_id":"outro"}]}));
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"move","segment_id":"middle","to_shot":1}));
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"edit","action":"return"}));
  v.change(json!({"op":"edit","action":"compare","a":1,"b":2}));
  v.change(set(150, 610));
  v.change(json!({"op":"edit","action":"switch","side":"a"}));
  assert!(v.state["timeline_marks"].is_null());
  for end in [1033, 2200] {
    v.change(set(233, end));
    v.call(action("loop"));
    until(&v, |s| {
      s["playing"] == true
        && !s["seeking"].as_bool().unwrap()
        && s["tape_ms"].as_u64().unwrap() > end - 360
    });
    let layout = if end == 1033 { "wipe" } else { "split" };
    let switched = v.call(json!({"op":"edit","action":"switch","layout":layout}));
    assert_eq!(switched["state"]["version_view"]["layout"], layout);
    if layout == "wipe" {
      v.call(json!({"op":"edit","action":"switch","wipe":{"position":0.35,"reversed":true}}));
    }
    until(&v, |s| {
      assert_eq!(s["seeking"], false);
      assert_eq!(s["playing"], true);
      assert_eq!(s["timeline_marks"]["playback"], "loop");
      for key in ["a", "b"] {
        assert_eq!(s["version_view"][key]["ready"], true);
        assert_eq!(s["version_view"][key]["tape_ms"], s["tape_ms"]);
      }
      let t = s["tape_ms"].as_u64().unwrap();
      assert!((233..end).contains(&t));
      t < 530
    });
    let pause = v.call(json!({"op":"transport","action":"pause"}));
    v.wait_for(pause["state"]["revision"].as_u64().unwrap());
  }
  v.change(json!({"op":"edit","action":"switch","side":"b"}));
  assert_eq!(v.state["timeline_marks"]["range"], json!(150..610));
  assert!(v.state["timeline_marks"]["playback"].is_null());
  v.call(action("play"));
  finished(&mut v);
  assert_eq!(v.state["tape_ms"], 600);
  v.change(json!({"op":"edit","action":"return"}));
  assert!(v.state["timeline_marks"].is_null());
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks the smallest hidden viewer with the mixer and a marked selection"]
fn mixer_shares_ruler_geometry_without_hiding_fit_or_range_controls() {
  let (_dir, mut v) = project();
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  v.change(json!({"op":"music","action":"remove"}));
  v.change(
    json!({"op":"view","mixer":true,"waveforms":false,"curves":false,"timeline_thumbnails":"none"}),
  );
  v.change(set(333, 900));
  v.change(click("timeline-range-zoom"));
  assert!(v.state["view"]["viewport_span_ms"].as_u64().unwrap() < 1360);
  v.change(click("fit-tape"));
  assert_eq!(v.state["view"]["viewport_span_ms"], 1360);
  v.change(json!({"op":"marks","action":"test_drag","edge":"in","delta_px":100,"cancel":false}));
  // The mixer uses 213px. The 475px ruler advances by 286ms, snapped to frame 18.
  assert_eq!(v.state["timeline_marks"]["in_ms"], 600);
  v.change(click("mute-a1"));
  assert_eq!(v.state["mixer"]["a1"]["muted"], true);
  assert_eq!(v.state["window_active"], false);
  assert_eq!(v.state["window_visible"], false);
}
