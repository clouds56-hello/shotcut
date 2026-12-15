use super::*;
#[path = "source_viewer/matching.rs"]
mod matching;
#[path = "source_viewer/monitor.rs"]
mod monitor;

fn source(action: &str) -> Value {
  json!({"op":"source_viewer","action":action})
}

fn seek(ms: u64) -> Value {
  json!({"op":"source_viewer","action":"seek","source_ms":ms})
}

#[test]
#[ignore = "checks time entry on the independent source player"]
fn source_clock_seeks_are_explicit_and_bounded_by_the_loaded_clip() {
  let (_dir, mut v) = setup();
  let time = |s: &str| json!({"op":"source_viewer","action":"seek","source_time":s});
  assert_eq!(
    v.call(json!({"op":"capabilities"}))["data"]["source_viewer_seek"],
    json!(["source_ms", "source_time"])
  );
  v.reject(time("+500"));
  v.change(source("match"));
  v.change(source("in"));
  let before = v.state.clone();
  v.change(time("+500"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1620);
  assert_eq!(v.state["source_viewer"]["source_time"], "00:01.620");
  v.reject(source("seek"));
  v.reject(json!({"op":"source_viewer","action":"seek","source_ms":1100,"source_time":"1.5"}));
  v.reject(json!({"op":"seek","source_time":"1.5"}));
  v.reject(time("00:00:00:01"));
  v.reject(time("-621"));
  v.reject(time("2.001"));
  v.change(time("-0.020"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1600);
  v.change(time("00:02.000"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 2000);
  v.change(time("1.0"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1000);
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  assert_eq!(
    v.state["source_viewer"]["in_ms"],
    before["source_viewer"]["in_ms"]
  );
  for key in ["tape_ms", "source_ms", "timeline_marks", "edit"] {
    assert_eq!(v.state[key], before[key], "{key}");
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks that time entry only stops playback in the selected viewer"]
fn opening_a_clock_pauses_its_own_player() {
  let (_dir, mut v) = setup();
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  v.change(json!({"op":"source_viewer","action":"load","source_file":"untouched.MOV"}));
  v.change(source("mark_all"));
  v.change(source("loop"));
  v.change(click("program-clock"));
  v.change(click("clock:+1"));
  assert_eq!(v.state["view"]["clock_input"]["target_ms"], 133);
  assert_eq!(v.state["source_viewer"]["looping"], true);
  let at = v.state["source_viewer"]["source_ms"].clone();
  until(&v, |state| state["source_viewer"]["source_ms"] != at);
  v.change(click("source-clock"));
  assert_eq!(v.state["source_viewer"]["playing"], false);
  assert_eq!(
    v.state["view"]["clock_input"]["target_ms"],
    v.state["source_viewer"]["source_ms"]
  );
  v.change(click("key-escape"));
  assert_eq!(v.state["tape_ms"], 120);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "edits both viewer clocks and transfers text focus offscreen"]
fn dual_clocks_seek_only_the_addressed_picture() {
  let (_dir, mut v) = setup();
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  v.change(source("match"));
  v.change(source("mark_all"));
  v.change(json!({"op":"timeline_marks","action":"shot"}));
  let before = v.state.clone();
  v.change(click("source-clock"));
  v.change(click("clock:+500"));
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  assert_eq!(
    v.state["view"]["clock_input"],
    json!({"clock":"source","text":"+00:00.500","target_ms":1620,"valid":true})
  );
  assert_eq!(v.state["source_viewer"]["source_ms"], 1120);
  v.reject(seek(1000));
  v.reject(json!({"op":"transport","action":"step_forward"}));
  v.change(click("key-enter"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1620);
  assert_eq!(v.state["tape_ms"], 120);
  v.change(click("program-clock"));
  v.change(click("clock:+1"));
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  assert_eq!(
    v.state["view"]["clock_input"],
    json!({"clock":"timeline","text":"+00:00:00:01","target_ms":133,"valid":true})
  );
  v.change(click("key-enter"));
  assert_eq!(v.state["tape_ms"], 133);
  v.change(click("source-clock"));
  v.change(click("clock:999"));
  v.change(click("key-enter"));
  assert_eq!(v.state["view"]["clock_input"]["valid"], false);
  v.change(click("program-clock"));
  assert_eq!(v.state["view"]["clock_input"]["text"], "00:00:00:04");
  v.change(click("clock:25"));
  v.change(click("source-clock"));
  assert_eq!(v.state["view"]["clock_input"]["text"], "00:01.620");
  v.change(click("clock:-40"));
  v.change(click("key-escape"));
  assert!(v.state["view"]["clock_input"].is_null());
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  v.change(click("source-clock"));
  v.change(click("clock:1200"));
  v.change(click("focus-timeline"));
  assert_eq!(v.state["view"]["timecode_entry"], false);
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  assert_eq!(v.state["source_viewer"]["source_ms"], 1620);
  assert_eq!(
    v.state["source_viewer"]["range"],
    before["source_viewer"]["range"]
  );
  assert_eq!(v.state["tape_ms"], 133);
  assert_eq!(v.state["timeline_marks"], before["timeline_marks"]);
  assert_eq!(v.state["edit"], before["edit"]);
  v.change(click("key-enter"));
  assert_eq!(v.state["view"]["clock_input"]["clock"], "timeline");
  v.change(click("key-escape"));
  v.change(click("key-switch-viewer"));
  v.change(click("key-enter"));
  assert_eq!(v.state["view"]["clock_input"]["clock"], "source");
  v.change(click("key-escape"));
  v.change(clip("outro", 2320));
  v.reject(click("source-clock"));
  v.reject(json!({"op":"source_viewer","action":"seek","source_time":"-100"}));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1620);
}

#[test]
#[ignore = "checks independent native source and timeline transports on a hidden project"]
fn independent_frames_marks_and_playback() {
  let (_dir, mut v) = setup();
  v.change(json!({"op":"timeline_marks","action":"shot"}));
  let cursor = v.watch_cursor();
  let before = v.state.clone();
  assert!(before["source_viewer"].is_null());
  v.reject(source("play"));
  v.reject(source("load"));
  v.reject(json!({"op":"source_viewer","action":"load","source_file":"missing"}));
  v.reject(json!({"op":"source_viewer","action":"load","clip_id":"intro","source_ms":1110}));
  v.change(source("match"));
  let original = &v.state["source_viewer"];
  assert_eq!(original["visible"], true);
  assert_eq!(original["ready"], true);
  assert_eq!(original["clip_id"], "middle");
  assert_eq!(original["source_ms"], 1120);
  assert_eq!(original["end_ms"], 2000);
  assert_ne!(v.watch_cursor()["playback"], cursor["playback"]);
  v.reject(seek(999));
  v.reject(source("play_range"));
  v.change(source("in"));
  v.change(source("step_forward"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1160);
  v.change(source("step_back"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1120);
  v.change(seek(1563));
  v.change(source("out"));
  assert_eq!(
    v.state["source_viewer"]["range"],
    json!({"start_ms":1120,"end_ms":1600})
  );
  let selection = v.call(source("reference"));
  assert_eq!(selection["state"]["revision"], v.state["revision"]);
  assert_eq!(
    selection["data"],
    json!({
      "source_file":"sample.mp4","clip_id":"middle","start_ms":1120,"end_ms":1600
    })
  );
  v.change(source("hide"));
  v.reject(source("play"));
  assert_eq!(v.call(source("reference"))["data"], selection["data"]);
  v.change(source("show"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1563);
  v.change(source("play_range"));
  let played = until(&v, |state| {
    state["source_viewer"]["playing"] == false && state["source_viewer"]["pending"] == false
  });
  assert_eq!(played["source_viewer"]["source_ms"], 1600);
  v.change(source("clear"));
  assert!(v.state["source_viewer"]["range"].is_null());
  v.change(
    json!({"op":"source_viewer","action":"load","source_file":"untouched.MOV","source_ms":240}),
  );
  v.change(source("play"));
  until(&v, |s| {
    s["source_viewer"]["source_ms"]
      .as_u64()
      .is_some_and(|t| t > 320)
  });
  v.change(source("pause"));
  assert_eq!(v.state["source_viewer"]["playing"], false);
  assert_eq!(v.state["source_viewer"]["source_file"], "untouched.MOV");
  assert!(v.state["source_viewer"]["clip_id"].is_null());
  assert_eq!(
    v.call(source("reference"))["data"],
    json!({
      "source_file":"untouched.MOV","start_ms":0,"end_ms":3000
    })
  );
  for key in [
    "source_ms",
    "tape_ms",
    "timeline_marks",
    "shot_id",
    "effects",
    "edit",
    "sequence_id",
    "playing",
  ] {
    assert_eq!(v.state[key], before[key], "{key}");
  }
  assert_eq!(v.watch_cursor()["timeline"], cursor["timeline"]);
  let parked = v.state["source_viewer"].clone();
  v.change(json!({"op":"seek","tape_ms":500}));
  assert_eq!(v.state["source_viewer"], parked);
  v.change(source("match"));
  assert_eq!(v.state["source_viewer"]["clip_id"], "intro");
  assert_eq!(v.state["source_viewer"]["source_ms"], 380);
  v.change(source("close"));
  assert!(v.state["source_viewer"].is_null());
  assert_eq!(v.state["tape_ms"], 500);
}

#[test]
#[ignore = "keeps source selection separate from skimming, revision comparisons and tabs"]
fn a_skim_can_be_loaded_and_the_source_survives_ab() {
  let (_dir, mut v) = setup();
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":240}]}));
  v.change(json!({"op":"source_viewer","action":"load","clip_id":"intro","source_ms":80}));
  v.change(clip("outro", 2320));
  assert_eq!(v.state["pool_skim"]["in_source_viewer"], true);
  assert_eq!(v.state["source_viewer"]["source_ms"], 80);
  v.change(source("load_skim"));
  assert!(v.state["pool_skim"].is_null());
  assert_eq!(v.state["source_viewer"]["clip_id"], "outro");
  assert_eq!(v.state["source_viewer"]["source_ms"], 2320);
  v.change(source("in"));
  let loaded = v.state["source_viewer"].clone();
  v.change(recording());
  v.reject(source("reference"));
  v.reject(source("out"));
  v.change(json!({"op":"media_pool","action":"skim"}));
  assert_eq!(v.state["source_viewer"], loaded);
  v.change(json!({"op":"edit","action":"compare_timeline"}));
  assert_eq!(v.state["source_viewer"]["visible"], false);
  assert_eq!(v.state["version_view"]["layout"], "split");
  v.reject(source("match"));
  v.change(json!({"op":"edit","action":"return"}));
  assert_eq!(v.state["source_viewer"], loaded);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  assert_eq!(v.state["source_viewer"], loaded);
  v.change(json!({"op":"project","action":"library"}));
  assert_eq!(v.state["source_viewer"]["visible"], false);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(v.state["source_viewer"], loaded);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "uses the actual pool thumbnails, dual viewer controls and both scrub bars"]
fn measured_dual_viewer_gestures() {
  let (_dir, mut v) = setup();
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  let pointer = |kind: &str| json!({"op":"media_pool","action":"test_pointer","row":1,"anchor":0.5,"click":kind});
  v.change(json!({"op":"view","media_pool":true,"library_mode":"grid","library_scope":"in_cut","library_query":"second-shot","skim":true}));
  v.change(pointer("source"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1660);
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  assert_eq!(v.state["tape_ms"], 120);
  v.change(click("match-source-viewer"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1120);
  v.change(click("source-in"));
  v.change(click("source-step-forward"));
  v.change(click("source-out"));
  assert_eq!(
    v.state["source_viewer"]["range"],
    json!({"start_ms":1120,"end_ms":1200})
  );
  v.change(click("source-clear"));
  v.change(click("source-mute"));
  assert_eq!(v.state["source_viewer"]["muted"], true);
  v.change(json!({"op":"test_monitor","control":"source-ruler","drag_px":46}));
  assert!(v.state["source_viewer"]["source_ms"].as_u64().unwrap() > 1500);
  assert_eq!(v.state["tape_ms"], 120);
  let frame = v.state["source_viewer"]["source_ms"].clone();
  v.change(click("record-ruler"));
  assert_eq!(v.state["source_viewer"]["source_ms"], frame);
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  assert_eq!(v.state["tape_ms"], 680);
  v.change(click("key-match-viewer"));
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  assert_eq!(v.state["source_viewer"]["source_ms"], 560);
  v.change(json!({"op":"view","library_scope":"all","library_query":"outro"}));
  v.change(pointer("select"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 2500);
  v.change(
    json!({"op":"view","library_mode":"list","library_scope":"files","library_query":"untouched"}),
  );
  v.call(json!({"op":"window_frame"}));
  v.change(pointer("select"));
  assert_eq!(v.state["source_viewer"]["source_file"], "untouched.MOV");
  assert_eq!(v.state["source_viewer"]["source_ms"], 1500);
  v.change(clip("intro", 240));
  v.change(click("dismiss-source-skim"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1500);
  v.change(click("dual-viewer"));
  assert_eq!(v.state["source_viewer"]["visible"], false);
  v.change(click("key-dual-viewer"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1500);
  v.change(click("key-escape"));
  assert_eq!(v.state["source_viewer"]["hidden"], true);
  assert_eq!(v.state["tape_ms"], 680);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "dispatches viewer shortcuts after a click on each side of the edit page"]
fn viewer_shortcuts_follow_the_last_pane_without_moving_the_other() {
  let (_dir, mut v) = setup();
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  v.change(source("match"));
  let before = v.state.clone();
  v.change(click("source-ruler"));
  v.change(click("key-mark-in"));
  assert_eq!(v.state["timeline_marks"], before["timeline_marks"]);
  assert_eq!(v.state["source_viewer"]["in_ms"], 1480);
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  assert_eq!(v.state["tape_ms"], before["tape_ms"]);
  v.change(click("key-right"));
  v.change(click("key-right"));
  v.change(click("key-mark-out"));
  let range = json!({"start_ms":1480,"end_ms":1600});
  assert_eq!(v.state["source_viewer"]["range"], range);
  for (key, at) in [
    ("key-left", 1520),
    ("key-go-in", 1480),
    ("key-go-out", 1560),
    ("key-end", 2000),
    ("key-home", 1000),
  ] {
    v.change(click(key));
    assert_eq!(v.state["source_viewer"]["source_ms"], at, "{key}");
  }
  v.change(click("key-move-left"));
  v.change(click("key-delete"));
  for field in ["shot_id", "tape_ms", "timeline_marks", "edit"] {
    assert_eq!(v.state[field], before[field], "{field}");
  }
  v.change(click("key-switch-viewer"));
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  assert!(v.state["cut"].is_null());
  v.change(click("key-mark-in"));
  v.change(click("key-right"));
  v.change(click("key-mark-out"));
  let marks = v.state["timeline_marks"].clone();
  assert!(marks["in_ms"].is_number() && marks["out_ms"].is_number());
  assert_ne!(v.state["tape_ms"], before["tape_ms"]);
  assert_eq!(v.state["source_viewer"]["source_ms"], 1000);
  assert_eq!(v.state["source_viewer"]["range"], range);
  v.change(click("focus-source"));
  v.change(click("key-clear-in"));
  assert!(v.state["source_viewer"]["in_ms"].is_null());
  assert_eq!(v.state["source_viewer"]["out_ms"], 1600);
  v.change(click("key-clear-out"));
  assert!(v.state["source_viewer"]["range"].is_null());
  v.change(click("key-mark-shot"));
  assert_eq!(
    v.state["source_viewer"]["range"],
    json!({"start_ms":1000,"end_ms":2000})
  );
  v.change(click("key-clear-marks"));
  assert!(v.state["source_viewer"]["range"].is_null());
  // A shortcut that cannot run in Source must never fall through to the cut.
  v.change(click("key-go-out"));
  v.change(click("key-loop"));
  assert_eq!(v.state["timeline_marks"], marks);
  v.change(click("timeline-in"));
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  v.change(click("source-step-forward"));
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  v.change(click("focus-timeline"));
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  v.change(click("key-switch-viewer"));
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  v.change(click("key-compare-cut"));
  assert!(v.state["cut"].is_object());
  assert!(v.state["source_viewer"]["focus"].is_null());
  v.change(click("key-switch-viewer"));
  assert!(v.state["cut"].is_null());
  assert_eq!(v.state["source_viewer"]["focus"], "source");
}

#[test]
#[ignore = "checks explicit player targets and keyboard routing in a hidden session"]
fn agent_transport_does_not_reassign_the_keyboard() {
  let (_dir, mut v) = setup();
  let focus = |viewer: &str| json!({"op":"source_viewer","action":"focus","viewer":viewer});
  let load = |clip: &str| json!({"op":"source_viewer","action":"load","clip_id":clip});
  v.reject(focus("source"));
  v.change(load("outro"));
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  v.reject(focus("left"));
  let old = v.watch_cursor();
  v.change(focus("source"));
  let now = v.watch_cursor();
  assert_eq!(now["timeline"], old["timeline"]);
  assert_ne!(now["playback"], old["playback"]);
  let pane = v.state["source_viewer"].clone();
  v.change(json!({"op":"transport","action":"step_forward"}));
  assert_eq!(v.state["source_viewer"], pane);
  assert_ne!(v.state["tape_ms"], 120);
  v.change(load("middle"));
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  v.change(focus("timeline"));
  let timeline = v.state["tape_ms"].clone();
  v.reject(source("go_out"));
  v.reject(source("loop"));
  v.change(seek(1320));
  v.change(source("in"));
  v.change(seek(1640));
  v.change(source("out"));
  v.change(source("go_in"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1320);
  v.change(source("go_out"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1640);
  v.change(json!({"op":"source_viewer","action":"play_around","before_ms":160,"after_ms":160}));
  let restored = until(&v, |s| {
    s["source_viewer"]["play_around"].is_null() && s["source_viewer"]["ready"] == true
  });
  assert_eq!(restored["source_viewer"]["source_ms"], 1640);
  assert_eq!(restored["source_viewer"]["focus"], "timeline");
  assert_eq!(restored["tape_ms"], timeline);
  v.change(source("hide"));
  v.reject(focus("source"));
  v.change(source("show"));
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "routes GPUI actions, JKL and marked playback to the focused source"]
fn source_transport_shortcuts_use_the_native_recording_clock() {
  let (_dir, mut v) = setup();
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  v.change(
    json!({"op":"source_viewer","action":"load","source_file":"untouched.MOV","source_ms":1200}),
  );
  v.change(click("focus-source"));
  for (play, stop, forward) in [
    ("key-space", "key-space", true),
    ("key-reverse", "key-stop", false),
    ("key-forward", "key-stop", true),
  ] {
    v.change(seek(1200));
    v.change(click(play));
    until(&v, |s| {
      let pos = s["source_viewer"]["source_ms"].as_u64().unwrap();
      if forward { pos > 1240 } else { pos < 1160 }
    });
    v.change(click(stop));
    assert_eq!(v.state["source_viewer"]["playing"], false, "{stop}");
    assert_eq!(v.state["tape_ms"], 120);
  }
  v.change(seek(440));
  v.change(click("key-mark-in"));
  v.change(seek(960));
  v.change(click("key-mark-out"));
  v.change(click("key-loop"));
  let started = until(&v, |s| s["source_viewer"]["looping"] == true);
  assert_eq!(started["source_viewer"]["playing_range"], true);
  v.change(click("key-loop"));
  assert_eq!(v.state["source_viewer"]["playing"], false);
  v.change(click("key-around"));
  let played = until(&v, |s| {
    s["source_viewer"]["playing"] == false && s["source_viewer"]["ready"] == true
  });
  assert_eq!(played["source_viewer"]["source_ms"], 1000);
  assert_eq!(played["tape_ms"], 120);
  assert!(played["timeline_marks"].is_null());
}

#[test]
#[ignore = "plays a recording with embedded audio and a scored timeline in a hidden window"]
fn offscreen_source_and_program_advance_and_pause_independently() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  let ffmpeg = env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
  let with_sound = Command::new(ffmpeg)
    .current_dir(&root)
    .args([
      "-nostdin",
      "-v",
      "error",
      "-i",
      "media/sample.mp4",
      "-i",
      "score.wav",
    ])
    .args(["-c:v", "copy", "-c:a", "aac", "media/sound.mov"])
    .status()
    .unwrap();
  assert!(with_sound.success());
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"source_viewer","action":"load","source_file":"sound.mov"}));
  v.change(json!({"op":"source_viewer","action":"focus","viewer":"source"}));
  v.change(source("mark_all"));
  v.change(source("loop"));
  until(&v, |s| {
    s["source_viewer"]["source_ms"].as_u64().unwrap() > 120
  });
  v.call(json!({"op":"transport","action":"play"}));
  let both = until(&v, |s| {
    s["playing"] == true
      && s["tape_ms"].as_u64().unwrap() > 80
      && s["source_viewer"]["playing"] == true
  });
  assert_eq!(both["source_viewer"]["silent"], true);
  assert_eq!(both["source_viewer"]["focus"], "source");
  let pause = v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(pause["state"]["revision"].as_u64().unwrap());
  assert_eq!(v.state["source_viewer"]["silent"], false);
  let still = v.state["tape_ms"].clone();
  let time = v.state["source_viewer"]["source_ms"].clone();
  until(&v, |s| s["source_viewer"]["source_ms"] != time);
  v.change(source("pause"));
  assert_eq!(v.state["source_viewer"]["looping"], false);
  assert_eq!(v.state["source_viewer"]["playing"], false);
  assert_eq!(v.state["tape_ms"], still);
}
