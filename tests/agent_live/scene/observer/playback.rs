//! Check pacing, looping and live GPUI interaction on the same timeline.
use super::*;

#[test]
#[ignore = "checks continued transport while a hidden viewer changes perspective"]
fn observer_follows_playback_and_switches_perspective_without_a_seek() {
  let (_dir, _root, mut v) = fixture();
  scene(&mut v);
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  v.change(json!({"op":"seek","tape_ms":0}));
  v.change(json!({"op":"view","timeline_mode":"shot"}));
  let mut revision = v.state["revision"].as_u64().unwrap();
  for action in [
    json!({"op":"transport","action":"play"}),
    json!({"op":"view","perspective":"canvas"}),
    json!({"op":"view","perspective":"scene","observer":{"yaw_deg":65,"spread":true}}),
  ] {
    let r = v.call(action);
    revision += 1;
    assert_eq!(r["state"]["playing"], true);
    assert_eq!(r["state"]["revision"], revision);
  }
  let current = until(&v, |s| {
    s["view"]["observer"]["displayed"]["lens"]["yaw_deg"] == 65.0
      && s["tape_ms"].as_u64().is_some_and(|t| t >= 320)
  });
  assert_eq!(current["view"]["shot"]["number"], 2);
  assert_eq!(
    current["view"]["observer"]["displayed"]["at_ms"],
    current["tape_ms"]
  );
  let r = v.call(json!({"op":"view","perspective":"camera"}));
  assert_eq!(r["state"]["playing"], true);
  assert!(r["state"]["tape_ms"].as_u64() >= current["tape_ms"].as_u64());
  v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(revision + 2);
  check_edit(&v, &before, &history);
}

#[test]
#[ignore = "pauses an offscreen observer while a new picture replaces the previous one"]
fn observer_pause_during_a_seek_waits_for_the_requested_frame() {
  let (_dir, _root, mut v) = fixture();
  scene(&mut v);
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  for perspective in ["scene", "canvas"] {
    v.change(json!({"op":"view","perspective":perspective}));
    for at in [615, 147, 821] {
      // Pause can arrive while the previous picture is still on screen.
      // Both images have the same lens, but only the new sample can settle.
      let revision = v.state["revision"].as_u64().unwrap();
      v.call(json!({"op":"seek","tape_ms":at}));
      v.call(json!({"op":"transport","action":"pause"}));
      v.wait_for(revision + 2);
      let observer = &v.state["view"]["observer"];
      assert_eq!(v.state["tape_ms"], at);
      assert_eq!(observer["displayed"]["at_ms"], at, "{perspective}");
      assert_eq!(observer["frame_matches"], true);
      assert_eq!(observer["displayed"]["lens"]["perspective"], perspective);
    }
  }
  check_edit(&v, &before, &history);
}

#[test]
#[ignore = "checks real frames and a synchronized clock while each perspective plays across a cut"]
fn observer_plays_each_view_and_keeps_the_last_picture_inspectable() {
  let (_dir, _root, mut v) = fixture();
  scene(&mut v);
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  for perspective in ["camera", "canvas", "scene"] {
    v.change(json!({"op":"seek","tape_ms":256}));
    v.change(json!({"op":"view","timeline_mode":"shot","perspective":perspective}));
    let revision = v.state["revision"].as_u64().unwrap();
    v.call(json!({"op":"transport","action":"play"}));
    let playing = until(&v, |s| s["tape_ms"].as_u64().is_some_and(|t| t >= 360));
    assert_eq!(playing["playing"], true);
    assert_eq!(playing["view"]["perspective"], perspective);
    assert_eq!(playing["view"]["shot"]["number"], 2);
    assert_eq!(
      playing["view"]["shot"]["local_ms"].as_u64().unwrap() + 320,
      playing["tape_ms"]
    );
    if perspective != "camera" {
      let drawing = &playing["view"]["observer"]["displayed"];
      assert_eq!(drawing["lens"]["perspective"], perspective);
      assert_eq!(drawing["at_ms"], playing["tape_ms"]);
    }
    if perspective == "scene" {
      finished(&mut v);
      let clock = v.state["tape_ms"].clone();
      // The edit cursor can reach the exclusive end, where the last
      // picture and layer samples belong to the preceding millisecond.
      let end = clock.as_u64().unwrap();
      assert_eq!(v.state["view"]["observer"]["frame_matches"], true);
      assert_eq!(v.state["view"]["observer"]["displayed"]["at_ms"], end - 1);
      v.change(json!({"op":"view","observer":{"yaw_deg":-28}}));
      assert_eq!(v.state["view"]["observer"]["frame_matches"], true);
      assert_eq!(v.state["tape_ms"], clock);
      assert_eq!(
        v.state["view"]["observer"]["displayed"]["lens"]["yaw_deg"],
        -28.
      );
    } else {
      v.call(json!({"op":"transport","action":"pause"}));
      v.wait_for(revision + 2);
    }
    check_edit(&v, &before, &history);
  }
}

#[test]
#[ignore = "loops a shot across perspective changes without replacing pre-existing timeline marks"]
fn observer_repeats_one_shot_without_changing_the_cut_or_the_marked_range() {
  let (_dir, _root, mut v) = fixture();
  scene(&mut v);
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":80,"end_ms":300}));
  v.change(json!({"op":"view","timeline_mode":"shot","perspective":"scene"}));
  let marks = v.state["timeline_marks"].clone();
  let timeline = v.timeline();
  let history = v.state["edit"]["history"].clone();
  v.reject(json!({"op":"transport","action":"loop_shot","shot_id":"missing"}));
  let action = json!({"op":"transport","action":"loop_shot","shot_id":"cutaway"});
  let pass = v.call(action.clone());
  assert_eq!(pass["state"]["effects"]["loop"], json!(320..920));
  assert_eq!(pass["state"]["view"]["shot"]["looping"], true);
  if pass["state"]["view"]["observer"]["displayed"]["at_ms"] != pass["state"]["tape_ms"] {
    assert_eq!(pass["state"]["view"]["observer"]["frame_matches"], false);
  }
  until(&v, |s| s["tape_ms"].as_u64().is_some_and(|t| t > 670));
  let wrap = until(&v, |s| s["tape_ms"].as_u64().is_some_and(|t| t < 550));
  assert_eq!(wrap["view"]["shot"]["number"], 2);
  assert_eq!(wrap["view"]["observer"]["frame_matches"], true);
  assert_eq!(
    wrap["view"]["observer"]["displayed"]["at_ms"],
    wrap["tape_ms"]
  );
  v.call(action);
  for mode in ["canvas", "camera", "scene"] {
    let s = v.call(json!({"op":"view","perspective":mode}));
    assert_eq!(s["state"]["playing"], true);
    assert_eq!(s["state"]["effects"]["loop"], json!(320..920));
  }
  v.call(json!({"op":"view","observer":{"yaw_deg":41,"zoom":1.6}}));
  let live = until(&v, |s| {
    s["view"]["observer"]["displayed"]["lens"]["yaw_deg"] == 41.
  });
  assert_eq!(live["view"]["shot"]["looping"], true);
  assert_eq!(live["view"]["shot"]["number"], 2);
  let following = until(&v, |s| s["tape_ms"].as_u64().is_some_and(|t| t > 660));
  assert_eq!(following["view"]["observer"]["frame_matches"], true);
  let next = until(&v, |s| s["tape_ms"].as_u64().is_some_and(|t| t < 540));
  assert_eq!(
    next["view"]["observer"]["displayed"]["lens"]["yaw_deg"],
    41.
  );
  assert_eq!(next["view"]["observer"]["frame_matches"], true);
  v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(live["revision"].as_u64().unwrap() + 1);
  assert_eq!(v.state["view"]["shot"]["looping"], false);
  v.call(json!({"op":"test_monitor","control":"shot-loop"}));
  until(&v, |s| {
    s["view"]["shot"]["looping"] == true
      && s["playing"] == true
      && s["rendered_revision"] == s["revision"]
  });
  v.call(json!({"op":"test_monitor","control":"shot-loop"}));
  let stopped = until(&v, |s| s["playing"] == false);
  v.wait_for(stopped["revision"].as_u64().unwrap());
  assert_eq!(v.state["timeline_marks"], marks);
  check_edit(&v, &timeline, &history);
}

#[test]
#[ignore = "tracks the same hidden shot loop across projection and resolution changes"]
fn observer_shot_loop_keeps_the_camera_clock_and_honors_proxy_changes() {
  let (_dir, _root, mut v) = fixture();
  scene(&mut v);
  let timeline = v.timeline();
  let history = v.state["edit"]["history"].clone();
  let width = |s: &Value| s["playback_stats"]["width"].as_u64().unwrap();
  let presented = |s: &Value| s["playback_stats"]["presented"].as_u64().unwrap_or(0);
  assert_eq!(v.state["playback_preview"]["forward_width"], 960);
  v.call(json!({"op":"transport","action":"loop_shot","shot_id":"cutaway"}));
  let camera = until(&v, |s| presented(s) >= 4);
  assert_eq!(width(&camera), 640);
  for mode in ["scene", "canvas"] {
    let r = v.call(json!({"op":"view","perspective":mode}));
    assert!(presented(&r["state"]) >= presented(&camera));
    let projected = until(&v, |s| s["view"]["observer"]["frame_matches"] == true);
    assert_eq!(projected["view"]["shot"]["number"], 2);
    assert_eq!(projected["playback_preview"]["forward_width"], 640);
  }
  for (resolution, pixels) in [("half", 960), ("quarter", 480), ("auto", 640)] {
    let r = v.call(json!({"op":"view","playback_resolution":resolution}));
    assert_eq!(r["state"]["playing"], true);
    let s = until(&v, |s| {
      presented(s) >= 2 && s["view"]["observer"]["frame_matches"] == true
    });
    assert_eq!(s["view"]["shot"]["looping"], true);
    assert_eq!(width(&s), pixels);
    assert_eq!(s["playback_preview"]["forward_width"], pixels);
    for k in ["image", "reference_image"] {
      assert_eq!(s["playback_preview"][k][0], pixels);
    }
  }
  v.call(json!({"op":"view","perspective":"camera"}));
  let stop = v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(stop["state"]["revision"].as_u64().unwrap());
  assert_eq!(v.state["playback_preview"]["forward_width"], 960);
  assert_eq!(v.state["playback_preview"]["image"], json!([1280, 720]));
  assert!(v.state["playback_preview"]["reference_image"].is_null());
  assert_eq!(width(&v.state), 640);
  check_edit(&v, &timeline, &history);
}

#[test]
#[ignore = "operates the rendered observer during a running shot loop"]
fn observer_buttons_and_drags_leave_live_transport_running() {
  let (_dir, _root, mut v) = fixture();
  scene(&mut v);
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  v.change(json!({"op":"view","timeline_mode":"shot"}));
  let ready = |s: &Value, mode: &str| {
    s["playing"] == true
      && s["view"]["shot"]["looping"] == true
      && s["revision"] == s["rendered_revision"]
      && s["view"]["perspective"] == mode
      && (mode == "camera" || s["view"]["observer"]["frame_matches"] == true)
  };
  // A hidden window has no display ticks. Draw after each command so
  // the next gesture targets the live controls at the new revision.
  let inspect = |command: Value| {
    v.call(command);
    let painted = v.call(json!({"op":"wait","rendered":true}));
    assert_eq!(painted["state"]["playing"], true);
  };
  inspect(json!({"op":"transport","action":"loop_shot","shot_id":"cutaway"}));
  until(&v, |s| ready(s, "camera"));
  inspect(json!({"op":"test_monitor","control":"studio-canvas"}));
  until(&v, |s| ready(s, "canvas"));
  inspect(json!({"op":"test_monitor","control":"observer-picture","drag_px":57}));
  until(&v, |s| {
    ready(s, "canvas") && s["view"]["observer"]["pan"][0].as_f64().unwrap() > 0.
  });
  inspect(json!({"op":"test_monitor","control":"studio-scene"}));
  let original = until(&v, |s| ready(s, "scene"));
  let yaw = &original["view"]["observer"]["yaw_deg"];
  inspect(json!({"op":"test_monitor","control":"observer-picture","drag_px":-62}));
  let moved = until(&v, |s| {
    ready(s, "scene") && s["view"]["observer"]["yaw_deg"] != *yaw
  });
  inspect(json!({"op":"test_monitor","control":"observer-camera","drag_px":-162}));
  let inset = until(&v, |s| {
    ready(s, "scene") && s["view"]["observer"]["inset_position"][0].as_f64().unwrap() < 1.
  });
  assert_eq!(
    inset["view"]["observer"]["yaw_deg"],
    moved["view"]["observer"]["yaw_deg"]
  );
  assert_eq!(inset["view"]["shot"]["number"], 2);
  inspect(json!({"op":"test_monitor","control":"observer-camera"}));
  until(&v, |s| ready(s, "camera"));
  let pause = v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(pause["state"]["revision"].as_u64().unwrap());
  assert_eq!(v.state["view"]["shot"]["number"], 2);
  check_edit(&v, &before, &history);
}

#[test]
#[ignore = "dispatches both clicks to the same card position during playback"]
fn observer_double_click_enters_the_chosen_shot_and_keeps_playing() {
  let (_dir, _root, mut v) = fixture();
  scene(&mut v);
  let timeline = v.timeline();
  let history = v.state["edit"]["history"].clone();
  v.change(json!({"op":"view","timeline_mode":"shots","perspective":"scene"}));
  v.call(json!({"op":"transport","action":"loop_shot","shot_id":"first-shot-id"}));
  let live = v.call(json!({"op":"wait","rendered":true}));
  assert_eq!(live["state"]["view"]["shot"]["number"], 1);
  assert_eq!(live["state"]["playing"], true);
  v.call(json!({"op":"test_monitor","control":"double-shot-card-2"}));
  let selected = until(&v, |s| s["view"]["timeline_mode"] == "shot");
  assert_eq!(selected["view"]["shot"]["number"], 2);
  assert_eq!(selected["view"]["perspective"], "scene");
  assert_eq!(selected["playing"], true);
  let stop = v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(stop["state"]["revision"].as_u64().unwrap());
  check_edit(&v, &timeline, &history);
}
