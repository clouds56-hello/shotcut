use super::*;

fn range(id: &str, file: &str, start: u64, end: u64) -> Value {
  let mut input = create(id);
  input["source_file"] = json!(file);
  input["start_ms"] = json!(start);
  input["end_ms"] = json!(end);
  input
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn file_review_holds_the_group_across_filtering_background_edits_and_new_clips() {
  let (_dir, root) = folder();
  let originals = project_fixtures(&root);
  for name in ["a.mp4", "b.mp4", "blank.mp4"] {
    fs::copy(root.join("media/sample.mp4"), root.join("media").join(name)).unwrap();
  }
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  let review = json!({"op":"files","action":"review_clips"});
  let end = json!({"op":"files","action":"end_review"});
  let files = json!({"op":"files","action":"open"});
  let visible = json!({"op":"clips","visible":true});
  v.reject(review.clone());
  v.reject(end.clone());
  v.change(json!({"op":"view","source_tape":false}));
  v.change(json!({"op":"filter","usage":"used","query":"middle","score":4,"decision":"new"}));
  v.change(json!({"op":"seek","clip_id":"middle","source_ms":1480}));
  v.change(json!({"op":"marks","action":"set","start_ms":1160,"end_ms":1800}));
  let original = v.state.clone();

  v.change(json!({"op":"files","action":"open","source_file":"blank.mp4","source_ms":640}));
  v.change(json!({"op":"files","action":"filter","usage":"unused","scope":"clipped"}));
  v.reject(review.clone());
  v.reject(json!({"op":"files","action":"review_clips","scope":"current"}));
  v.reject(json!({"op":"files","action":"review_clips","scope":"wrong"}));
  v.change(range("left", "a.mp4", 200, 800));
  v.change(range("right", "b.mp4", 400, 1200));
  v.change(range("alt", "b.mp4", 1600, 1800));
  assert_eq!(v.state["files"]["visible_clip_count"], 3);
  assert_eq!(v.state["source_ms"], 640);
  let before = v.watch_cursor();
  v.change(review.clone());
  let group = v.state["view"]["file_review"].clone();
  assert_ne!(before["view"], v.watch_cursor()["view"]);
  assert_eq!(group["file_count"], 2);
  assert_eq!(group["clip_count"], 3);
  assert_eq!(group["scope"], "visible");
  assert_eq!(v.state["visible_count"], 3);
  assert_eq!(v.state["view"]["query"], "");
  assert_eq!(v.state["view"]["source_tape"], true);
  assert_eq!(v.state["view"]["layout"]["source_tape"], false);
  assert_eq!(v.state["duration_ms"], 1600);
  assert_eq!(v.state["tape_ms"], 0);
  assert!(v.state["range"].is_null());
  v.change(json!({"op":"seek","tape_ms":600}));
  assert_eq!(v.state["clip_id"], "right");
  assert_eq!(v.state["source_ms"], 400);
  v.change(
    json!({"op":"project","action":"replace","sequence_id":"second","background":true,
    "shots":[{"shot_id":"turn","clip_id":"right","start_ms":440,"end_ms":960}]}),
  );
  assert_eq!(v.state["files"]["visible_clip_count"], 1);
  assert_eq!(v.state["view"]["file_review"], group);
  assert_eq!(v.state["visible_count"], 3);
  assert_eq!(v.state["tape_ms"], 600);
  v.change(json!({"op":"filter","usage":"used"}));
  assert_eq!(v.call(visible.clone())["data"]["total"], 1);
  assert_eq!(v.state["clip_id"], "right");
  v.change(json!({"op":"filter"}));
  assert_eq!(v.state["visible_count"], 3);

  v.change(files);
  v.reject(end.clone());
  v.change(json!({"op":"files","action":"filter","usage":"all","scope":"all"}));
  v.change(range("member", "b.mp4", 1800, 2040));
  v.change(range("outsider", "blank.mp4", 0, 400));
  assert_eq!(v.state["files"]["visible_clip_count"], 8);
  assert_eq!(v.state["view"]["file_review"]["clip_count"], 4);
  let pool = v.call(json!({"op":"files","action":"list"}));
  let members: Vec<_> = pool["data"]["files"]
    .as_array()
    .unwrap()
    .iter()
    .filter(|file| file["in_review"] == true)
    .map(|file| file["source_file"].as_str().unwrap())
    .collect();
  assert_eq!(members, ["a.mp4", "b.mp4"]);
  v.change(json!({"op":"files","action":"clips"}));
  assert_eq!(v.call(visible)["data"]["total"], 4);
  assert_eq!(v.state["duration_ms"], 1840);
  assert_eq!(v.state["tape_ms"], 600);
  v.change(end);
  assert!(v.state["view"]["file_review"].is_null());
  for key in ["clip_id", "source_ms", "visible_count", "range"] {
    assert_eq!(v.state[key], original[key], "{key}");
  }
  for key in ["query", "score", "usage", "decision", "source_tape"] {
    assert_eq!(v.state["view"][key], original["view"][key], "{key}");
  }
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "clicks the measured controls inside a hidden GPUI scene"]
fn file_review_buttons_preserve_both_playheads_and_replace_the_group() {
  let (_dir, root) = folder();
  fixtures(&root);
  fs::copy(root.join("media/sample.mp4"), root.join("media/extra.mp4")).unwrap();
  let mut v = Viewer::launch(&root);
  let click = |button: &str| json!({"op":"files","action":"test_click","button":button,"row":1});
  let open = json!({"op":"files","action":"open"});
  v.change(json!({"op":"seek","clip_id":"intro","source_ms":360}));
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":1480}));
  v.change(json!({"op":"marks","action":"set","start_ms":200,"end_ms":1840}));
  v.change(json!({"op":"view","zoom":"clip","media_pool":true,"inspector":true}));
  let recording = v.state.clone();
  v.change(range("extra", "extra.mp4", 800, 1240));
  v.change(json!({"op":"files","action":"filter","query":"extra"}));
  v.change(click("review_visible"));
  assert_eq!(v.state["clip_id"], "extra");
  assert_eq!(v.state["visible_count"], 1);
  v.change(json!({"op":"files","action":"filter","query":""}));
  v.change(open.clone());
  assert_eq!(v.state["range"], recording["range"]);
  assert_eq!(v.state["view"]["viewport"], recording["view"]["viewport"]);
  assert_eq!(v.state["source_ms"], 1480);
  v.change(click("review_current"));
  assert_eq!(v.state["view"]["file_review"]["scope"], "current");
  assert_eq!(v.state["visible_count"], 3);
  assert_eq!(v.state["source_ms"], 1480);
  assert_eq!(v.state["clip_id"], "middle");
  v.change(click("end_review"));
  assert!(v.state["view"]["file_review"].is_null());
  assert_eq!(v.state["visible_count"], 4);
  assert_eq!(v.state["clip_id"], "intro");
  assert_eq!(v.state["source_ms"], 360);
  v.change(open);
  v.change(json!({"op":"files","action":"filter","scope":"unclipped"}));
  v.reject(click("review_visible"));
  v.change(click("review_current"));
  assert_eq!(v.state["clip_id"], "middle");
  v.change(json!({"op":"reload"}));
  assert!(v.state["view"]["file_review"].is_null());
  assert_eq!(v.state["visible_count"], 4);
  assert_eq!(v.state["clip_id"], "intro");
  assert_eq!(v.state["source_ms"], 360);
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn file_review_jumps_between_recordings_in_filtered_clip_order() {
  let (_dir, root) = folder();
  project_fixtures(&root);
  for name in ["a.mp4", "b.mp4"] {
    fs::copy(root.join("media/sample.mp4"), root.join("media").join(name)).unwrap();
  }
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  let prev = json!({"op":"transport","action":"previous_recording"});
  let next = json!({"op":"transport","action":"next_recording"});
  let zoom = json!({"op":"view","zoom":"recording"});
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4"}));
  v.reject(next.clone());
  v.reject(zoom.clone());
  for (id, name, start) in [
    ("a1", "a.mp4", 200),
    ("a2", "a.mp4", 600),
    ("b", "b.mp4", 440),
  ] {
    v.change(range(id, name, start, start + 400));
  }
  v.change(json!({"op":"files","action":"review_clips"}));
  assert_eq!(v.state["recording"]["section_count"], 3);
  v.reject(prev.clone());
  v.change(json!({"op":"seek","clip_id":"outro","source_ms":2320}));
  #[cfg(feature = "visual-tests")]
  {
    let click = |button: &str| json!({"op":"files","action":"test_click","button":button,"row":1});
    v.reject(click("previous_recording"));
    v.change(click("next_recording"));
    assert_eq!(v.state["clip_id"], "a1");
    v.change(click("zoom_recording"));
    assert_eq!(v.state["view"]["viewport"], json!(2900..3900));
    v.change(click("fit_tape"));
    assert_eq!(v.state["view"]["viewport_span_ms"], v.state["duration_ms"]);
    assert_eq!(v.state["clip_id"], "a1");
    v.change(click("previous_recording"));
    assert_eq!(v.state["clip_id"], "intro");
  }
  let before = v.watch_cursor();
  v.change(next.clone());
  assert_ne!(v.watch_cursor()["playback"], before["playback"]);
  assert_eq!(
    v.state["recording"],
    json!({
      "source_file":"a.mp4","first_clip_id":"a1","previous_clip_id":"intro",
      "next_clip_id":"b","section":2,"section_count":3,"tape_range":(3000..3800)
    })
  );
  assert_eq!(v.state["source_ms"], 200);
  assert_eq!(v.state["tape_ms"], 3000);
  v.change(zoom.clone());
  assert_eq!(v.state["view"]["viewport"], json!(2900..3900));
  assert_eq!(v.state["tape_ms"], 3000);
  v.change(json!({"op":"transport","action":"next"}));
  assert_eq!(v.state["clip_id"], "a2");
  v.change(next.clone());
  assert_eq!(v.state["clip_id"], "b");
  assert_eq!(v.state["source_ms"], 440);
  v.reject(next.clone());
  v.change(json!({"op":"filter","usage":"unused"}));
  assert_eq!(v.state["recording"]["section_count"], 2);
  v.change(prev.clone());
  assert_eq!(v.state["clip_id"], "a1");
  assert_eq!(v.state["tape_ms"], 0);
  v.reject(prev.clone());
  v.change(json!({"op":"view","source_tape":false}));
  v.change(next.clone());
  assert_eq!(v.state["clip_id"], "b");
  assert_eq!(v.state["view"]["source_tape"], false);
  v.reject(zoom.clone());
  v.change(json!({"op":"view","source_tape":true,"zoom":"recording"}));
  assert_eq!(v.state["view"]["viewport"], json!(200..1200));
  v.change(json!({"op":"files","action":"open","source_file":"b.mp4"}));
  v.change(json!({"op":"files","action":"review_clips","scope":"current"}));
  assert_eq!(v.state["view"]["file_review"]["source_file"], "b.mp4");
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert!(v.state["recording"].is_null());
  v.reject(zoom);
  v.reject(prev);
  v.reject(next);
  v.change(json!({"op":"project","action":"source","segment_id":"middle"}));
  assert!(v.state["view"]["file_review"].is_null());
  assert_eq!(v.state["clip_id"], "middle");
  assert_eq!(v.state["recording"]["section"], 1);
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn dense_tape_frames_a_recording_without_moving_the_playhead() {
  let (_dir, root) = folder();
  let originals = fixtures(&root);
  let mut clip: Value = serde_json::from_slice(&originals[0].1).unwrap();
  for take in 1..=4 {
    let file = format!("take-{take}.mp4");
    fs::copy(
      root.join("media/sample.mp4"),
      root.join("media").join(&file),
    )
    .unwrap();
    clip["source_file"] = json!(file);
    for i in 0..25 {
      let id = format!("part-{take}-{i}");
      clip["segment_id"] = json!(id);
      clip["start_ms"] = json!(i * 100);
      clip["end_ms"] = json!((i + 1) * 100);
      fs::write(
        root.join(format!("clips/{id}.json")),
        serde_json::to_vec(&clip).unwrap(),
      )
      .unwrap();
    }
  }
  let mut v = Viewer::launch(&root);
  let overview = json!({"op":"source_tape","action":"overview","offset":2,"limit":1});
  let frame = |n| json!({"op":"source_tape","action":"frame_recording","section":n});
  v.change(json!({"op":"view","source_tape":false}));
  v.reject(overview.clone());
  v.reject(frame(1));
  v.change(json!({"op":"view","source_tape":true,"zoom":"fit","waveforms":true}));
  v.change(json!({"op":"seek","clip_id":"intro","source_ms":400}));
  v.change(json!({"op":"marks","action":"set","start_ms":120,"end_ms":800}));
  let saved = v.state.clone();
  let page = v.call(overview.clone())["data"].take();
  assert_eq!(page["overview"], saved["view"]["tape_overview"]);
  assert_eq!(page["overview"]["detail"], "recordings");
  assert_eq!(page["overview"]["lane"], "recordings");
  assert_eq!(page["overview"]["visible_clips"], 103);
  assert_eq!(page["total"], 5);
  assert_eq!(
    page["sections"],
    json!([{
      "section":3,"source_file":"take-2.mp4","clip_count":25,"first_clip_id":"part-2-0",
      "tape_range":5500..8000,"visible":true
    }])
  );
  let samples = page["samples"].as_array().unwrap();
  assert!((5..=56).contains(&samples.len()));
  for sample in samples {
    let t = sample["tape_ms"].as_u64().unwrap();
    if t >= 3000 {
      let file = (t - 3000) / 2500 + 1;
      let source = (t - 3000) % 2500;
      assert_eq!(sample["section"], file + 1);
      assert_eq!(sample["source_ms"], source);
      assert_eq!(sample["clip_id"], format!("part-{file}-{}", source / 100));
    }
  }
  v.reject(frame(0));
  v.reject(frame(6));
  v.reject(json!({"op":"source_tape","action":"overview","limit":501}));
  v.reject(json!({"op":"source_tape","action":"frame_recording","section":2,"extra":true}));
  let before = v.watch_cursor();
  #[cfg(feature = "visual-tests")]
  let transport_y = play_button_y(&v, &v.capture());
  let result = v.change(frame(4));
  assert_eq!(result, v.state["view"]["tape_overview"]);
  assert_eq!(result["detail"], "clips");
  assert_eq!(result["lane"], "waveforms");
  let viewport = v.state["view"]["viewport"].clone();
  assert_eq!(viewport, json!(7687..10812));
  assert_ne!(v.watch_cursor()["view"], before["view"]);
  assert_eq!(v.watch_cursor()["timeline"], before["timeline"]);
  #[cfg(feature = "visual-tests")]
  {
    assert_eq!(play_button_y(&v, &v.capture()), transport_y);
    v.change(json!({"op":"view","zoom":"fit"}));
    v.change(json!({"op":"files","action":"test_click","button":"frame_recording","row":4}));
    assert_eq!(v.state["view"]["viewport"], viewport);
  }
  for field in ["tape_ms", "clip_id", "source_ms", "range", "recording"] {
    assert_eq!(v.state[field], saved[field], "{field}");
  }
  v.change(json!({"op":"filter","query":"intro"}));
  v.reject(frame(2));
  assert_eq!(v.call(overview.clone())["data"]["total"], 1);
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4"}));
  v.reject(overview);
  v.reject(frame(1));
  assert!(v.state["view"]["tape_overview"].is_null());
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn tape_skimming_is_independent_of_the_playhead_and_the_clip_list() {
  let (_dir, root) = folder();
  fixtures(&root);
  let mut v = Viewer::launch(&root);
  let skim = |ms| json!({"op":"source_tape","action":"skim","tape_ms":ms});
  let dismiss = json!({"op":"source_tape","action":"skim"});
  v.change(json!({"op":"view","source_tape":true,"media_pool":false,"skim":true}));
  v.change(json!({"op":"seek","tape_ms":320}));
  v.change(json!({"op":"marks","action":"set","start_ms":80,"end_ms":480}));
  let before = v.watch_cursor();
  let saved = v.state.clone();
  v.reject(skim(3000));
  v.change(skim(1000));
  let preview = &v.state["tape_skim"];
  assert_eq!(preview["section"], 1);
  assert_eq!(preview["clip_id"], "middle");
  assert_eq!(preview["tape_ms"], 1000);
  assert_eq!(preview["source_ms"], 1000);
  assert_eq!(preview["ready"], true);
  assert_eq!(preview["pinned"], true);
  assert_eq!(preview["pending"], false);
  let after = v.watch_cursor();
  assert_ne!(before["playback"], after["playback"]);
  assert_eq!(before["timeline"], after["timeline"]);
  // A skim temporarily replaces the zoomable picture with a fitted still.
  assert!(v.state["view"]["viewer_region"].is_null());
  for field in ["viewport", "tape_overview", "media_pool", "viewer_zoom"] {
    assert_eq!(v.state["view"][field], saved["view"][field], "{field}");
  }
  for field in ["tape_ms", "clip_id", "source_ms", "range", "recording"] {
    assert_eq!(v.state[field], saved[field], "{field}");
  }
  v.change(skim(2999));
  assert_eq!(v.state["tape_skim"]["clip_id"], "outro");
  v.change(dismiss);
  assert!(v.state["tape_skim"].is_null());
  assert_eq!(before["playback"], v.watch_cursor()["playback"]);
  assert_eq!(
    saved["view"]["viewer_region"],
    v.state["view"]["viewer_region"]
  );

  #[cfg(feature = "visual-tests")]
  {
    let pointer = |anchor: f32| json!({"op":"source_tape","action":"test_pointer","anchor":anchor});
    let click = |button: &str| json!({"op":"files","action":"test_click","button":button,"row":1});
    v.change(pointer(0.8));
    assert_eq!(v.state["tape_skim"]["displayed_tape_ms"], 2400);
    assert_eq!(v.state["tape_skim"]["pinned"], false);
    assert_eq!(v.state["tape_ms"], 320);
    v.change(json!({"op":"source_tape","action":"test_pointer"}));
    assert!(v.state["tape_skim"].is_null());
    v.change(skim(1400));
    v.change(pointer(0.9));
    assert_eq!(v.state["tape_skim"]["source_ms"], 1400);
    v.change(click("end_tape_skim"));
    assert!(v.state["tape_skim"].is_null());
    assert_eq!(v.state["range"], saved["range"]);
    v.change(skim(1880));
    v.change(click("open_tape_skim"));
    assert!(v.state["tape_skim"].is_null());
    assert_eq!(v.state["tape_ms"], 1880);
    assert_eq!(v.state["clip_id"], "middle");
    v.change(json!({"op":"source_tape","action":"test_pointer","anchor":0.8,"click":true}));
    assert!(v.state["tape_skim"].is_null());
    assert_eq!(v.state["tape_ms"], 2400);
  }
  v.change(skim(640));
  v.change(json!({"op":"seek","tape_ms":400}));
  assert!(v.state["tape_skim"].is_null());
  v.change(skim(840));
  v.change(json!({"op":"view","skim":false}));
  assert!(v.state["tape_skim"].is_null());
  v.reject(skim(400));
  v.change(json!({"op":"view","skim":true}));
  v.change(skim(1000));
  v.change(json!({"op":"filter","query":"intro"}));
  assert!(v.state["tape_skim"].is_null());
  v.reject(skim(1000));
  v.change(skim(0));
  v.change(json!({"op":"view","source_tape":false}));
  assert!(v.state["tape_skim"].is_null());
  v.reject(skim(400));
}
