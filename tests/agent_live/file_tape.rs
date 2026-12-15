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
  assert_eq!(v.state["files"]["tape"]["tape_ms"], 600);
  assert_eq!(v.state["range"], saved["range"]);
  assert_eq!(v.call(json!({"op":"reference"}))["data"], reference);
  v.change(json!({"op":"files","action":"skim"}));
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
