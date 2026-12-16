use super::*;

fn resolution(mode: &str) -> Value {
  json!({"op":"view","playback_resolution":mode})
}

#[test]
#[ignore = "reopens a hidden editor with a local playback setting"]
fn playback_resolution_survives_resume_without_modifying_the_edit() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  let before = documents(&root);
  v.change(json!({"op":"seek","tape_ms":320}));
  let original = v.timeline();
  let caps = v.call(json!({"op":"capabilities"}));
  assert_eq!(
    caps["data"]["playback_resolution"],
    json!(["auto", "full", "half", "quarter"])
  );
  assert_eq!(v.state["view"]["playback_resolution"], "auto");
  v.reject(json!({"op":"view","playback_options":true,"timeline_options":true,"playback_resolution":"quarter"}));
  v.reject(json!({"op":"view","playback_resolution":"half","audio_height":2}));
  let cursor = v.watch_cursor();
  v.change(resolution("quarter"));
  let next = v.watch_cursor();
  assert_ne!(next["view"], cursor["view"]);
  assert_ne!(next["playback"], cursor["playback"]);
  assert_eq!(next["timeline"], cursor["timeline"]);
  assert_eq!(v.state["playback_preview"]["image"], json!([1920, 1080]));
  assert_eq!(v.state["playback_preview"]["forward_width"], 480);
  assert_eq!(v.state["playback_preview"]["reverse_width"], 480);
  assert_eq!(v.state["tape_ms"], 320);
  assert_eq!(v.timeline(), original);
  let saved = snapshot(&v);
  assert_eq!(saved["layout"]["playback_resolution"], "quarter");
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["view"]["playback_resolution"], "quarter");
  assert_eq!(v.state["playback_preview"]["image"], json!([1920, 1080]));
  assert_eq!(v.state["tape_ms"], 320);
  v.change(sequence("second"));
  assert_eq!(v.state["view"]["playback_resolution"], "quarter");
  v.change(sequence("first"));
  v.change(json!({"op":"cut","action":"compare","incoming_shot":2}));
  v.change(json!({"op":"cut","action":"step","side":"incoming","forward":true}));
  let proposed = v.state["cut"].clone();
  assert_eq!(proposed["adjusted"], true);
  v.change(resolution("half"));
  assert_eq!(v.state["cut"], proposed);
  assert_eq!(v.state["playback_preview"]["kind"], "cut");
  v.change(json!({"op":"cut","action":"reset"}));
  v.change(json!({"op":"cut","action":"single"}));
  assert_eq!(v.state["playback_preview"]["image"], json!([1920, 1080]));
  assert_eq!(v.state["playback_preview"]["forward_width"], 960);
  v.change(resolution("auto"));
  assert_eq!(v.state["tape_ms"], 320);
  assert_eq!(v.timeline(), original);
  assert_eq!(documents(&root), before);
}

fn pause(v: &mut Viewer) {
  let p = v.call(json!({"op":"transport","action":"pause"}));
  let requested = &p["state"];
  v.wait_for(requested["revision"].as_u64().unwrap());
  assert_eq!(v.state["tape_ms"], requested["tape_ms"]);
  assert_eq!(v.state["playback_stats"], requested["playback_stats"]);
  assert_eq!(v.state["playback_preview"]["image"], json!([1920, 1080]));
}

#[test]
#[ignore = "plays a transition loop and a paired preview in an offscreen project"]
fn playback_resolution_switches_in_motion_and_pauses_both_pictures_at_full_size() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(json!({"op":"transition","action":"set","from":"first-shot-id","to":"cutaway","kind":"dissolve","duration_ms":160}));
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"seek","tape_ms":180}));
  let edit = v.timeline();
  v.change(resolution("quarter"));
  v.change(json!({"op":"view","inspector":false,"media_pool":false}));
  let looping = v.call(json!({"op":"effects","action":"loop_join","padding_ms":200}));
  let span = &looping["state"]["effects"]["loop"];
  assert!(span.is_object());
  let low = until(&v, |s| {
    s["playback_stats"]["presented"].as_u64().unwrap_or(0) >= 4
  });
  assert_eq!(low["playback_preview"]["image"], json!([480, 270]));
  #[cfg(feature = "visual-tests")]
  {
    let wait = || v.call(json!({"op":"wait","rendered":true}))["state"].clone();
    assert_eq!(wait()["playing"], true);
    v.call(json!({"op":"test_monitor","control":"preview-rate"}));
    let opened = wait();
    assert_eq!(opened["view"]["playback_options"], true);
    assert_eq!(opened["playing"], true);
    assert_eq!(opened["effects"]["loop"], *span);
    let reject = Viewer::request(
      &v.socket,
      &json!({"op":"test_monitor","control":"seek-playback-gap"}),
    );
    assert_eq!(reject["ok"], false);
    v.call(json!({"op":"test_monitor","control":"playback-half"}));
  }
  #[cfg(not(feature = "visual-tests"))]
  v.call(resolution("half"));
  let half = until(&v, |s| {
    s["playback_stats"]["presented"].as_u64().unwrap_or(0) >= 4
  });
  assert_eq!(half["playback_preview"]["image"], json!([960, 540]));
  assert_eq!(half["effects"]["loop"], *span);
  pause(&mut v);
  assert_eq!(v.state["playback_stats"]["width"], 960);
  assert_eq!(v.timeline(), edit);
  v.change(json!({"op":"transition","action":"set_curve","from":"first-shot-id","to":"cutaway","curve":"ease_in"}));
  v.change(json!({"op":"edit","action":"compare_timeline"}));
  v.change(json!({"op":"seek","tape_ms":0}));
  v.change(resolution("quarter"));
  v.call(json!({"op":"transport","action":"play"}));
  let pair = until(&v, |s| {
    s["playback_stats"]["presented"].as_u64().unwrap_or(0) >= 3
  });
  for key in ["image", "reference_image"] {
    assert_eq!(pair["playback_preview"][key], json!([480, 270]));
  }
  pause(&mut v);
  assert_eq!(
    v.state["playback_preview"]["reference_image"],
    json!([1920, 1080])
  );
  assert_eq!(v.state["playback_stats"]["width"], 480);
  let stats = v.state["playback_stats"].clone();
  v.change(json!({"op":"transport","action":"seek_gap"}));
  assert_eq!(v.state["tape_ms"], stats["gap_after_ms"]);
  assert_eq!(v.state["playback_stats"], stats);
  assert_eq!(
    v.state["playback_preview"]["reference_image"],
    json!([1920, 1080])
  );
  v.change(resolution("auto"));
  assert_eq!(v.state["playback_preview"]["forward_width"], 640);
  assert_eq!(
    v.state["playback_preview"]["reference_image"],
    json!([1280, 720])
  );
}

#[test]
#[cfg(feature = "visual-tests")]
#[ignore = "clicks the actual playback settings in a compact hidden editor"]
fn playback_resolution_buttons_and_close_controls_are_reachable() {
  let (_dir, root) = fixture();
  narrow_session(&root);
  let mut v = Viewer::launch_with(&root, ARGS);
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  v.change(json!({"op":"project","action":"focus"}));
  v.change(json!({"op":"view","timeline_options":true,"mixer":true}));
  v.change(click("sequence-frame-rate"));
  assert_eq!(v.state["view"]["timeline_options"], false);
  assert_eq!(v.state["view"]["playback_options"], true);
  for (mode, width) in [
    ("full", 1920),
    ("half", 960),
    ("quarter", 480),
    ("auto", 960),
  ] {
    v.change(click(&format!("playback-{mode}")));
    assert_eq!(v.state["view"]["playback_resolution"], mode);
    assert_eq!(v.state["playback_preview"]["forward_width"], width);
  }
  v.change(click("key-escape"));
  assert_eq!(v.state["view"]["playback_options"], false);
  v.change(json!({"op":"view","playback_options":true}));
  v.change(click("close-playback-options"));
  assert_eq!(v.state["view"]["playback_options"], false);
  assert_eq!(v.state["view"]["mixer"], true);
}

#[test]
#[ignore = "reviews the longest gap of a local run in a hidden compact timeline"]
fn playback_gap_jumps_to_the_measured_frame_and_keeps_the_report() {
  let (_dir, root) = fixture();
  narrow_session(&root);
  let mut v = Viewer::launch_with(&root, ARGS);
  let cmd = json!({"op":"transport","action":"seek_gap"});
  let caps = v.call(json!({"op":"capabilities"}));
  assert!(
    caps["data"]["transport_actions"]
      .as_array()
      .unwrap()
      .contains(&json!("seek_gap"))
  );
  v.change(json!({"op":"view","playback_options":true,"playback_resolution":"quarter"}));
  v.change(json!({"op":"seek","tape_ms":133}));
  let original = v.timeline();
  v.reject(cmd.clone());
  v.call(json!({"op":"transport","action":"play"}));
  finished(&mut v);
  let stats = v.state["playback_stats"].clone();
  let target = stats["gap_after_ms"].as_u64().unwrap();
  assert!(target >= 133 && target < v.state["tape_ms"].as_u64().unwrap());
  assert_eq!(v.state["playback_preview"]["gap_target_ms"], target);
  #[cfg(feature = "visual-tests")]
  v.change(json!({"op":"test_monitor","control":"seek-playback-gap"}));
  #[cfg(not(feature = "visual-tests"))]
  v.change(cmd.clone());
  assert_eq!(v.state["tape_ms"], target);
  assert_eq!(v.state["playback_stats"], stats);
  assert_eq!(v.state["playback_preview"]["image"], json!([1920, 1080]));
  assert_eq!(v.timeline(), original);
  v.change(json!({"op":"seek","tape_ms":0}));
  assert!(v.state["playback_preview"]["gap_target_ms"].is_null());
  v.reject(cmd);
}
