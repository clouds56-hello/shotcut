use super::*;

fn add_file(root: &Path, name: &str) {
  fs::copy(root.join("media/sample.mp4"), root.join("media").join(name)).unwrap();
}

fn tape(enabled: bool) -> Value {
  json!({"op":"view","file_tape":enabled,"skim":true})
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn file_tape_indexes_whole_files_without_creating_clips_or_moving_marks() {
  let (_dir, root) = folder();
  let originals = fixtures(&root);
  add_file(&root, "a.mp4");
  add_file(&root, "z.mp4");
  fs::write(root.join("media/broken.mp4"), b"invalid movie").unwrap();
  let mut v = Viewer::launch(&root);
  let list = json!({"op":"files","action":"list","visible":true});
  let filter = |scope: &str| json!({"op":"files","action":"filter","scope":scope,"query":""});
  let seek = |ms: u64| json!({"op":"seek","tape_ms":ms});
  let skim = |ms: u64| json!({"op":"files","action":"skim","tape_ms":ms});
  let go = json!({"op":"files","action":"open"});
  v.reject(tape(true));
  v.change(json!({"op":"seek","clip_id":"middle","source_ms":1640}));
  v.change(json!({"op":"files","action":"match"}));
  v.reject(seek(0));
  v.reject(skim(50));
  v.change(filter("unclipped"));
  assert_eq!(v.state["files"]["visible_clip_count"], 0);
  let before = v.watch_cursor();
  v.change(tape(true));
  assert_ne!(before["view"], v.watch_cursor()["view"]);
  let summary = v.state["files"]["tape"].clone();
  assert_eq!(summary["status"], "ready");
  assert_eq!(summary["file_count"], 2);
  assert_eq!(summary["duration_ms"], 6000);
  assert_eq!(summary["skipped_count"], 1);
  assert!(summary["section"].is_null() && summary["tape_ms"].is_null());
  assert_eq!(v.state["source_ms"], 1640);
  assert!(v.state["tape_ms"].is_null() && v.state["clip_id"].is_null());
  assert_eq!(v.state["view"]["source_tape"], false);
  let id = summary["id"].clone();
  assert_eq!(id, v.state["view"]["file_tape_id"]);
  let files = v.call(list.clone())["data"]["files"].take();
  assert_eq!(files[0]["tape_range"], json!(0..3000));
  assert!(files[1]["tape_range"].is_null());
  assert_eq!(files[2]["tape_range"], json!(3000..6000));
  v.reject(seek(6001));
  v.reject(skim(6000));
  v.reject(json!({"op":"seek","source_ms":20,"tape_ms":100}));
  v.reject(json!({"op":"files","action":"skim","source_file":"a.mp4","tape_ms":100}));
  v.change(json!({"op":"seek","tape_ms":600,"if_file_tape":id}));
  assert_eq!(v.state["files"]["source_file"], "a.mp4");
  assert_eq!(v.state["source_ms"], 600);
  v.change(json!({"op":"marks","action":"set","start_ms":120,"end_ms":880}));
  let saved = v.state.clone();
  let reference = v.call(json!({"op":"reference"}))["data"].take();
  let before = v.watch_cursor();
  v.change(skim(3000));
  assert_ne!(v.watch_cursor()["playback"], before["playback"]);
  assert_eq!(v.state["files"]["skim"]["source_file"], "z.mp4");
  assert_eq!(v.state["files"]["skim"]["source_ms"], 0);
  assert_eq!(v.state["files"]["tape"]["skim_ms"], 3000);
  assert_eq!(v.state["files"]["tape"]["skim_section"], 2);
  assert_eq!(v.state["files"]["tape"]["section"], 1);
  assert_eq!(v.state["files"]["tape"]["tape_ms"], 600);
  assert_eq!(v.state["range"], saved["range"]);
  assert_eq!(v.call(json!({"op":"reference"}))["data"], reference);
  v.change(json!({"op":"files","action":"skim"}));
  assert!(v.state["files"]["tape"]["skim_section"].is_null());
  v.change(seek(3000));
  assert_eq!(v.state["files"]["tape"]["section"], 2);
  assert_eq!(v.state["source_ms"], 0);
  assert!(v.state["range"].is_null());
  v.change(json!({"op":"transport","action":"step_back"}));
  assert_eq!(v.state["files"]["source_file"], "a.mp4");
  assert_eq!(v.state["source_ms"], 2960);
  assert_eq!(v.state["range"], saved["range"]);
  v.change(json!({"op":"transport","action":"step_forward"}));
  assert_eq!(v.state["files"]["tape"]["tape_ms"], 3000);
  v.change(filter("marked"));
  assert_eq!(v.state["files"]["tape"]["duration_ms"], 3000);
  assert_eq!(v.state["files"]["source_file"], "z.mp4");
  assert!(v.state["files"]["tape"]["tape_ms"].is_null());
  v.reject(json!({"op":"seek","tape_ms":100,"if_file_tape":id}));
  v.change(seek(480));
  assert_eq!(v.state["source_ms"], 480);
  assert_eq!(v.state["range"], saved["range"]);
  v.change(json!({"op":"marks","action":"clear"}));
  assert_eq!(v.state["files"]["tape"]["status"], "empty");
  v.reject(seek(0));
  v.change(filter("unclipped"));
  add_file(&root, "new.mp4");
  v.change(json!({"op":"files","action":"refresh"}));
  assert_eq!(v.state["files"]["tape"]["file_count"], 3);
  assert_eq!(v.state["source_ms"], 480);
  v.change(json!({"op":"files","action":"clips"}));
  assert_eq!(v.state["clip_id"], "middle");
  assert_eq!(v.state["source_ms"], 1640);
  assert_eq!(v.state["clip_count"], 3);
  assert!(v.state["files"]["tape"].is_null());
  v.change(go);
  assert_eq!(v.state["files"]["tape"]["tape_ms"], 480);
  v.change(tape(false));
  assert!(v.state["files"]["tape"].is_null());
  assert_eq!(v.state["source_ms"], 480);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "exercises pointer events only inside the hidden scene"]
fn file_tape_hit_tests_use_the_same_clock_with_the_pool_hidden() {
  let (_dir, root) = folder();
  fixtures(&root);
  add_file(&root, "z.mp4");
  let mut v = Viewer::launch(&root);
  let toggle = json!({"op":"files","action":"test_click","button":"file_tape","row":1});
  let hover = json!({"op":"files","action":"test_tape_pointer","anchor":0.75});
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":480}));
  v.change(json!({"op":"view","media_pool":false,"skim":true}));
  v.reject(hover.clone());
  v.change(toggle.clone());
  assert_eq!(v.state["view"]["file_tape"], true);
  v.change(hover.clone());
  assert_eq!(v.state["files"]["tape"]["skim_ms"], 4500);
  assert_eq!(v.state["files"]["skim"]["source_file"], "z.mp4");
  assert_eq!(v.state["files"]["skim"]["source_ms"], 1500);
  assert_eq!(v.state["files"]["skim"]["pinned"], false);
  assert_eq!(v.state["source_ms"], 480);
  v.change(json!({"op":"files","action":"test_tape_pointer"}));
  assert!(v.state["files"]["skim"].is_null());
  v.change(json!({"op":"files","action":"test_tape_pointer","anchor":0.75,"click":true}));
  assert_eq!(v.state["files"]["source_file"], "z.mp4");
  assert_eq!(v.state["source_ms"], 1500);
  assert!(v.state["files"]["skim"].is_null());
  v.change(toggle);
  v.reject(hover);
}

// Wait for an observed position on the incoming recording. A timer alone
// would miss both an unintended pause at the cut and a change of direction.
fn cross(v: &mut Viewer, reverse: bool) {
  let start = if reverse { 3360 } else { 2640 };
  let action = if reverse { "reverse" } else { "play" };
  let target = if reverse { "a.mp4" } else { "z.mp4" };
  v.change(json!({"op":"seek","tape_ms":start}));
  // Put the next cut exactly at the visible edge before crossing it.
  let left = if reverse { 3000 } else { 2000 };
  v.change(json!({"op":"files","action":"tape_view","start_ms":left,"span_ms":1000}));
  let playing = v.call(json!({"op":"transport","action":action}));
  let deadline = Instant::now() + Duration::from_secs(7);
  loop {
    let state = v.call(json!({"op":"state"}))["state"].take();
    let time = state["files"]["tape"]["tape_ms"].as_u64();
    if state["files"]["source_file"] == target
      && state["playing"] == true
      && time.is_some_and(|ms| if reverse { ms < 2950 } else { ms > 3050 })
    {
      assert_eq!(state["rate"].as_f64(), Some(if reverse { -1. } else { 1. }));
      break;
    }
    assert!(
      Instant::now() < deadline,
      "No playback across {action} boundary at {time:?}"
    );
    thread::sleep(Duration::from_millis(25));
  }
  let pause = v.call(json!({"op":"transport","action":"pause"}));
  let revision = pause["state"]["revision"].as_u64().unwrap();
  assert_eq!(revision, playing["state"]["revision"].as_u64().unwrap() + 1);
  v.wait_for(revision);
  assert_eq!(v.state["files"]["source_file"], target);
  assert_eq!(v.state["files"]["dimensions"], json!([160, 90]));
  assert_eq!(v.state["view"]["viewport"], json!(0..3000));
  let tape = &v.state["files"]["tape"];
  let left = tape["viewport"]["start"].as_u64().unwrap();
  let right = tape["viewport"]["end"].as_u64().unwrap();
  assert_eq!(right - left, 1000);
  assert!((left..=right).contains(&tape["tape_ms"].as_u64().unwrap()));
  assert_eq!(v.state["range"].is_null(), !reverse);
}

#[test]
#[ignore = "plays synthetic recordings in the hidden viewer"]
fn file_tape_handoffs_follow_filtered_recordings_in_both_directions() {
  let (_dir, root) = folder();
  fixtures(&root);
  add_file(&root, "a.mp4");
  add_file(&root, "z.mp4");
  let mut v = Viewer::launch(&root);
  v.change(json!({"op":"files","action":"open","source_file":"a.mp4"}));
  v.change(json!({"op":"files","action":"filter","scope":"unclipped"}));
  v.change(tape(true));
  v.change(json!({"op":"marks","action":"set","start_ms":200,"end_ms":1240}));
  cross(&mut v, false);
  cross(&mut v, true);
  let end = v.change(json!({"op":"seek","tape_ms":6000}));
  assert!(end.is_null());
  assert_eq!(v.state["files"]["source_file"], "z.mp4");
  assert_eq!(v.state["source_ms"], 3000);
  let playing = v.call(json!({"op":"transport","action":"play"}));
  assert_eq!(playing["state"]["files"]["source_file"], "a.mp4");
  let pause = v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(pause["state"]["revision"].as_u64().unwrap());
  assert_eq!(v.state["files"]["tape"]["section"], 1);
  assert_eq!(v.state["range"], json!(200..1240));
}

#[test]
#[ignore = "checks the two independent time rulers in a hidden viewer"]
fn file_tape_view_frames_other_recordings_without_seeking_or_changing_the_source_ruler() {
  let (_dir, root) = folder();
  fixtures(&root);
  for name in ["a.mp4", "b.mp4", "z.mp4"] {
    add_file(&root, name);
  }
  let mut v = Viewer::launch(&root);
  v.change(json!({"op":"files","action":"open","source_file":"a.mp4","source_ms":440}));
  let focus = json!({"op":"files","action":"tape_view","source_file":"sample.mp4"});
  let zoom = |action: &str| json!({"op":"files","action":"tape_view","zoom":action});
  v.reject(focus.clone());
  v.change(tape(true));
  v.change(json!({"op":"marks","action":"set","start_ms":120,"end_ms":880}));
  let original = v.state.clone();
  let stable = |s: &Value| {
    assert_eq!(s["files"]["source_file"], original["files"]["source_file"]);
    assert_eq!(s["source_ms"], original["source_ms"]);
    assert_eq!(s["range"], original["range"]);
    assert_eq!(s["view"]["viewport"], original["view"]["viewport"]);
    assert_eq!(s["view"]["file_tape_id"], original["view"]["file_tape_id"]);
  };
  let before = v.watch_cursor();
  v.change(focus.clone());
  let after = v.watch_cursor();
  assert_ne!(before["view"], after["view"]);
  assert_eq!(before["playback"], after["playback"]);
  let framed = json!(5625..9375);
  assert_eq!(v.state["files"]["tape"]["viewport"], framed);
  assert_eq!(v.state["files"]["tape"]["visible_files"], 3);
  stable(&v.state);
  v.reject(zoom("clip"));
  v.reject(json!({"op":"files","action":"tape_view","source_file":"missing.mp4"}));
  v.reject(json!({"op":"files","action":"tape_view","source_file":"b.mp4","zoom":"in"}));
  v.reject(json!({"op":"files","action":"tape_view","start_ms":12000}));
  v.reject(json!({"op":"files","action":"tape_view","start_ms":1,"span_ms":0}));
  v.change(json!({"op":"files","action":"tape_view","start_ms":4200,"span_ms":2000}));
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(4200..6200));
  v.change(zoom("center"));
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(0..2000));
  v.change(zoom("recording"));
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(0..3750));
  v.change(zoom("in"));
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(220..2095));
  v.change(zoom("out"));
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(0..3750));
  v.change(zoom("fit"));
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(0..12000));
  stable(&v.state);
  #[cfg(feature = "visual-tests")]
  {
    for mode in ["list", "grid"] {
      v.change(json!({"op":"view","file_mode":mode}));
      v.change(json!({"op":"files","action":"test_click","button":"frame_file","row":3}));
      assert_eq!(v.state["files"]["tape"]["viewport"], framed);
      stable(&v.state);
      v.change(
        json!({"op":"files","action":"test_ruler","file_tape":true,"anchor":0.5,"pinch":1.0}),
      );
      let viewport = &v.state["files"]["tape"]["viewport"];
      assert_eq!(
        viewport["end"].as_u64().unwrap() - viewport["start"].as_u64().unwrap(),
        1875
      );
      stable(&v.state);
      v.change(zoom("fit"));
    }
  }
  v.change(focus.clone());
  v.change(json!({"op":"files","action":"filter","scope":"unclipped"}));
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(0..9000));
  v.reject(focus);
  v.change(tape(false));
  v.reject(zoom("center"));
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn preload_manual_clip_and_file_selection_works_without_autoplay() {
  let (_dir, root) = folder();
  fixtures(&root);
  add_file(&root, "z.mp4");
  let mut v = Viewer::launch(&root);
  v.change(json!({"op":"view","source_tape":false}));
  v.change(json!({"op":"seek","clip_id":"intro","source_ms":120}));
  let wait = |v: &Viewer| {
    let state = until(v, |s| s["preload"]["ready"] == true);
    assert_eq!(state["handoff_pending"], false);
    assert_eq!(state["playing"], false);
    assert_eq!(state["revision"], v.state["revision"]);
  };
  wait(&v);
  v.change(json!({"op":"transport","action":"next"}));
  assert_eq!(v.state["preload"]["used"], true);
  assert_eq!(v.state["clip_id"], "middle");
  assert_eq!(v.state["source_ms"], 1000);
  wait(&v);
  v.change(json!({"op":"seek","clip_id":"outro","source_ms":2440}));
  assert_eq!(v.state["source_ms"], 2440);
  assert_eq!(v.state["playing"], false);
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4"}));
  wait(&v);
  v.change(json!({"op":"transport","action":"next"}));
  assert_eq!(v.state["files"]["source_file"], "z.mp4");
  assert_eq!(v.state["source_ms"], 0);
  assert_eq!(v.state["preload"]["used"], true);
  assert_eq!(v.state["playing"], false);
}

fn wait_for_both(v: &Viewer) {
  let state = until(v, |s| {
    s["preload"]["previous"] == "ready" && s["preload"]["next"] == "ready"
  });
  assert_eq!(state["preload"]["ready"], true);
  assert_eq!(state["handoff_pending"], false);
  assert_eq!(state["playing"], false);
  assert_eq!(state["revision"], v.state["revision"]);
}

#[test]
#[ignore = "prepares both manual directions in a hidden native viewer"]
fn preload_manual_previous_uses_the_first_frame_and_follows_file_order() {
  let (_dir, root) = folder();
  fixtures(&root);
  add_file(&root, "a.mp4");
  add_file(&root, "z.mp4");
  let mut v = Viewer::launch(&root);
  let previous = json!({"op":"transport","action":"previous"});
  let next = json!({"op":"transport","action":"next"});
  for continuous in [false, true] {
    v.change(json!({"op":"view","source_tape":continuous}));
    v.change(json!({"op":"seek","clip_id":"middle","source_ms":1560}));
    let before = v.watch_cursor();
    wait_for_both(&v);
    assert_eq!(before, v.watch_cursor());
    v.change(previous.clone());
    assert_eq!(v.state["preload"]["used"], true);
    assert_eq!(v.state["source_ms"], 0);
    assert_eq!(v.state["clip_id"], "intro");
    assert_eq!(v.state["playing"], false);
    assert!(v.state["preload"]["previous"].is_null());
    until(&v, |s| s["preload"]["next"] == "ready");
    v.change(next.clone());
    assert_eq!(v.state["preload"]["used"], true);
    assert_eq!(v.state["clip_id"], "middle");
    assert_eq!(v.state["source_ms"], 1000);
    assert_eq!(v.state["playing"], false);
    // The outgoing player was parked on the entry frame. Return before
    // another seek or a background file open could have finished.
    for (action, back, ms) in [("previous", "next", 0), ("next", "previous", 1000)] {
      let reply = v.call(json!({"op":"transport","action":action}));
      assert_eq!(reply["state"]["preload"]["used"], true);
      assert_eq!(reply["state"]["preload"][back], "ready");
      assert_eq!(reply["state"]["source_ms"], ms);
      v.wait_for(reply["state"]["revision"].as_u64().unwrap());
    }
  }
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4"}));
  wait_for_both(&v);
  v.change(json!({"op":"files","action":"sort","by":"name","direction":"desc"}));
  wait_for_both(&v);
  v.change(previous.clone());
  assert_eq!(v.state["files"]["source_file"], "z.mp4");
  assert_eq!(v.state["source_ms"], 0);
  assert_eq!(v.state["preload"]["used"], true);
  assert!(v.state["preload"]["previous"].is_null());

  v.change(json!({"op":"files","action":"filter","scope":"unclipped"}));
  until(&v, |s| s["preload"]["next"] == "ready");
  v.change(next);
  assert_eq!(v.state["files"]["source_file"], "a.mp4");
  assert_eq!(v.state["preload"]["used"], true);
  assert!(v.state["preload"]["next"].is_null());
  assert_eq!(v.state["preload"]["previous"], "ready");
  v.change(previous);
  assert_eq!(v.state["files"]["source_file"], "z.mp4");
  assert_eq!(v.state["preload"]["used"], true);
  assert_eq!(v.state["playing"], false);
}

#[test]
#[ignore = "a failed speculative open must leave the current and opposite recordings usable"]
fn preload_skips_a_broken_neighbor_without_blocking_the_other_direction() {
  let (_dir, root) = folder();
  fixtures(&root);
  add_file(&root, "a.mp4");
  fs::write(root.join("media/z.mp4"), b"broken").unwrap();
  let mut v = Viewer::launch(&root);
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4"}));
  let s = until(&v, |s| {
    s["preload"]["next"] == "failed" && s["preload"]["previous"] == "ready"
  });
  assert_eq!(s["files"]["source_file"], "sample.mp4");
  assert_eq!(s["revision"], v.state["revision"]);
  v.change(json!({"op":"transport","action":"previous"}));
  assert_eq!(v.state["files"]["source_file"], "a.mp4");
  assert_eq!(v.state["preload"]["used"], true);
  assert_eq!(v.state["playing"], false);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks both native transport buttons in the hidden GPUI scene"]
fn preload_indicators_distinguish_native_buttons_without_changing_navigation() {
  let (_dir, root) = folder();
  fixtures(&root);
  let mut v = Viewer::launch(&root);
  v.change(json!({"op":"seek","clip_id":"middle","source_ms":1200}));
  wait_for_both(&v);
  assert_eq!(v.state["view"]["preload_indicators"], true);
  let visible = v.capture();
  v.change(json!({"op":"view","preload_indicators":false}));
  assert_eq!(v.state["view"]["preload_indicators"], false);
  let hidden = v.capture();
  // Find the two blue underlines removed by the toggle, on the same row.
  let count = (0..visible.height())
    .map(|y| {
      (0..visible.width())
        .filter(|&x| {
          let [r, g, b] = visible.get_pixel(x, y).0;
          r.abs_diff(70) < 18
            && g.abs_diff(159) < 20
            && b > 229
            && visible.get_pixel(x, y) != hidden.get_pixel(x, y)
        })
        .count()
    })
    .max()
    .unwrap();
  assert!(count >= 20, "Only {count} blue pixels on a single row");
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  v.change(click("previous-clip"));
  assert_eq!(v.state["preload"]["used"], true);
  assert_eq!(v.state["clip_id"], "intro");
  until(&v, |s| s["preload"]["next"] == "ready");
  v.change(click("next-clip"));
  assert_eq!(v.state["preload"]["used"], true);
  assert_eq!(v.state["clip_id"], "middle");
  assert_eq!(v.state["playing"], false);
}

#[test]
#[ignore = "steps between prepared recordings and clips in an inactive offscreen viewer"]
fn preload_frame_steps_and_restart_resolve_the_requested_edge_after_a_swap() {
  let (_dir, root) = folder();
  fixtures(&root);
  add_file(&root, "a.mp4");
  let mut v = Viewer::launch(&root);
  let back = json!({"op":"transport","action":"step_back"});
  let forward = json!({"op":"transport","action":"step_forward"});
  v.change(json!({"op":"view","source_tape":true}));
  v.change(json!({"op":"seek","clip_id":"outro","source_ms":2000}));
  until(&v, |s| s["preload"]["previous"] == "ready");
  v.change(back.clone());
  assert_eq!(v.state["clip_id"], "middle");
  assert_eq!(v.state["preload"]["used"], true);
  assert_eq!(v.state["source_ms"], 1960);
  v.change(forward.clone());
  assert_eq!(v.state["clip_id"], "outro");
  assert_eq!(v.state["source_ms"], 2000);

  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":0}));
  v.change(tape(true));
  until(&v, |s| s["preload"]["previous"] == "ready");
  v.change(back);
  assert_eq!(v.state["files"]["source_file"], "a.mp4");
  assert_eq!(v.state["preload"]["used"], true);
  assert_eq!(v.state["source_ms"], 2960);
  v.change(forward);
  assert_eq!(v.state["files"]["source_file"], "sample.mp4");
  assert_eq!(v.state["source_ms"], 0);
  v.change(json!({"op":"seek","tape_ms":6000}));
  until(&v, |s| s["preload"]["previous"] == "ready");
  v.call(json!({"op":"transport","action":"play"}));
  let playing = until(&v, |s| {
    s["files"]["source_file"] == "a.mp4"
      && s["playing"] == true
      && s["source_ms"].as_u64().is_some_and(|t| t > 0)
  });
  assert_eq!(playing["preload"]["used"], true);
  let pause = v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(pause["state"]["revision"].as_u64().unwrap());
}
