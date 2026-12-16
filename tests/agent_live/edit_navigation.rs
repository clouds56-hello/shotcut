use super::*;

fn setup(narrow: bool) -> (tempfile::TempDir, Viewer) {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  if narrow {
    narrow_session(&root);
  }
  let mut v = Viewer::launch_with(&root, &["--project", "project.json", "--resume"]);
  assert!(v.state["edit_points"].is_null());
  v.reject(step(true));
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  (folder, v)
}

fn step(forward: bool) -> Value {
  json!({"op":"transport","action":if forward {"next_edit"} else {"previous_edit"}})
}

fn seek(at: u64) -> Value {
  json!({"op":"seek","tape_ms":at})
}

fn aligned() -> Value {
  json!({"op":"transition","action":"set","from":"first-shot-id","to":"cutaway",
    "kind":"dissolve","duration_ms":200,"alignment":"start"})
}

#[test]
#[ignore = "navigates both ends and ordinary edits in an isolated viewer"]
fn edit_points_skip_the_current_boundary_and_follow_v1_without_changing_the_edit() {
  let (_dir, mut v) = setup(true);
  let original = v.timeline();
  let actions = v.call(json!({"op":"capabilities"}))["data"]["transport_actions"].clone();
  for action in ["next_edit", "previous_edit", "next", "previous"] {
    assert!(actions.as_array().unwrap().contains(&json!(action)));
  }
  let first =
    json!({"target":"cut","tape_ms":320,"from_shot_id":"first-shot-id","to_shot_id":"cutaway"});
  assert_eq!(
    v.state["edit_points"]["current"],
    json!({"target":"start","tape_ms":0,"from_shot_id":null,"to_shot_id":"first-shot-id"})
  );
  assert!(v.state["edit_points"]["previous"].is_null());
  assert_eq!(v.state["edit_points"]["next"], first);
  v.reject(step(false));
  v.reject(json!({"op":"transport","action":"next_edit","if_timeline":"stale"}));
  v.change(seek(450));
  assert!(v.state["edit_points"]["current"].is_null());
  assert_eq!(v.state["edit_points"]["previous"], first);
  v.change(json!({"op":"view","snapping":false}));
  let before = v.watch_cursor();
  v.change(step(false));
  assert_eq!(v.state["tape_ms"], 320);
  assert_eq!(v.state["edit_points"]["current"], first);
  let after = v.watch_cursor();
  assert_ne!(before["playback"], after["playback"]);
  assert_eq!(before["timeline"], after["timeline"]);
  for (forward, at) in [(false, 0), (true, 320), (true, 920), (true, 1360)] {
    v.change(step(forward));
    assert_eq!(v.state["tape_ms"], at);
    assert_eq!(v.state["edit_points"]["current"]["tape_ms"], at);
  }
  assert_eq!(v.state["edit_points"]["current"]["target"], "end");
  assert!(v.state["edit_points"]["next"].is_null());
  v.reject(step(true));
  v.change(step(false));
  assert_eq!(v.state["tape_ms"], 920);
  assert_eq!(v.timeline(), original);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  v.change(seek(600));
  v.change(step(true));
  assert_eq!(v.state["tape_ms"], 840);
  v.change(step(false));
  assert_eq!(v.state["tape_ms"], 0);
}

#[test]
#[ignore = "compares exact edit jumps with the prepared shot during asymmetric dissolves"]
fn edit_points_have_their_own_preloaded_picture_when_the_incoming_shot_is_late() {
  let (_dir, mut v) = setup(false);
  v.change(aligned());
  v.change(seek(80));
  let cut = v.timeline();
  let before = v.watch_cursor();
  let warmed = until(&v, |s| {
    let p = &s["preload"];
    p["next_edit_ready_ms"] == 320 && p["next_ready_ms"] == 420 && p["previous_edit_ready_ms"] == 0
  });
  assert_eq!(warmed["revision"], v.state["revision"]);
  assert_eq!(v.watch_cursor(), before);
  let mut jump = step(true);
  jump["if_timeline"] = cut["timeline_id"].clone();
  v.change(jump);
  assert_eq!(v.state["tape_ms"], 320);
  assert_eq!(v.state["shot_id"], "first-shot-id");
  assert_eq!(v.state["edit_points"]["next"]["tape_ms"], 920);
  assert_eq!(v.state["preload"]["used_picture"], true);
  v.change(seek(80));
  until(&v, |s| s["preload"]["next_ready_ms"] == 420);
  v.change(json!({"op":"transport","action":"next"}));
  assert_eq!(v.state["tape_ms"], 420);
  assert_eq!(v.state["shot_id"], "cutaway");
  assert_eq!(v.state["preload"]["used_picture"], true);
  until(&v, |s| s["preload"]["previous_edit_ready_ms"] == 320);
  v.change(step(false));
  assert_eq!(v.state["tape_ms"], 320);
  assert_eq!(v.state["preload"]["used_picture"], true);
  v.change(step(true));
  assert_eq!(v.state["tape_ms"], 920);
  assert_eq!(v.timeline(), cut);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["edit_points"]["current"]["tape_ms"], 920);
}

#[test]
#[ignore = "reverses direction across clip entries in a hidden viewer with an asymmetric dissolve"]
fn previous_and_next_clip_can_return_to_the_same_picture_off_the_v1_boundary() {
  let (_folder, mut v) = setup(false);
  v.change(aligned());
  let timeline = v.timeline();
  v.change(seek(1120));
  let warm = until(&v, |s| s["preload"]["previous_ready_ms"] == 420);
  assert_eq!(warm["preload"]["previous_edit_ready_ms"], 920);
  let clip = |action| json!({"op":"transport","action":action});
  v.change(clip("previous"));
  assert_eq!(v.state["tape_ms"], 420);
  assert_eq!(v.state["preload"]["used_picture"], true);
  assert_eq!(v.state["edit_points"]["previous"]["tape_ms"], 320);
  until(&v, |s| s["preload"]["previous_ready_ms"] == 0);
  v.change(clip("previous"));
  assert_eq!(v.state["tape_ms"], 0);
  assert_eq!(v.state["preload"]["next_ready_ms"], 420);
  v.change(clip("next"));
  assert_eq!(v.state["tape_ms"], 420);
  assert_eq!(v.state["preload"]["used_picture"], true);
  until(&v, |s| s["preload"]["next_ready_ms"] == 920);
  v.change(clip("next"));
  assert_eq!(v.state["tape_ms"], 920);
  assert_eq!(v.state["preload"]["previous_ready_ms"], 420);
  v.change(clip("previous"));
  assert_eq!(v.state["tape_ms"], 420);
  assert_eq!(v.state["preload"]["used_picture"], true);
  assert_eq!(v.timeline(), timeline);
}

#[test]
#[ignore = "reviews two edits repeatedly and replaces the source in a disposable project"]
fn returning_to_an_edit_reuses_the_paused_picture_until_the_source_changes() {
  let (folder, mut v) = setup(false);
  v.change(aligned());
  v.change(seek(320));
  let timeline = v.timeline();
  v.change(step(true));
  assert_eq!(v.state["tape_ms"], 920);
  // No wait for a background decode between jumps. A hit must itself
  // become available on the next jump back across the transition.
  for (forward, at) in [(false, 320), (true, 920), (false, 320), (true, 920)] {
    let ready = if forward {
      "next_edit_ready_ms"
    } else {
      "previous_edit_ready_ms"
    };
    assert_eq!(v.state["preload"][ready], at);
    v.change(step(forward));
    assert_eq!(v.state["preload"]["used_picture"], true, "jump to {at}");
    assert_eq!(v.state["tape_ms"], at);
    assert_eq!(v.state["playing"], false);
  }
  assert_eq!(v.timeline(), timeline);
  assert_eq!(v.state["preload"]["previous_edit_ready_ms"], 320);
  // Same bytes and path, different file identity. Recheck at use time.
  let media = folder.path().join("media/sample.mp4");
  let replacement = folder.path().join("replacement.mp4");
  fs::copy(&media, &replacement).unwrap();
  fs::rename(replacement, media).unwrap();
  v.change(step(false));
  assert_eq!(v.state["tape_ms"], 320);
  assert_eq!(v.state["preload"]["used_picture"], false);
  assert_eq!(v.state["media"], "ready");
}

#[test]
#[ignore = "prepares off-grid marked pictures and checks source replacement in a hidden project"]
fn paired_marks_use_the_last_included_picture_and_recheck_the_recording() {
  let (folder, mut v) = setup(false);
  v.change(aligned());
  let timeline = v.timeline();
  let marks = |action: &str| json!({"op":"timeline_marks","action":action});
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":197,"end_ms":982}));
  v.change(marks("go_in"));
  assert_eq!(v.state["tape_ms"], 197);
  let warmed = until(&v, |s| s["preload"]["paired_mark_ready_ms"] == 966);
  assert_eq!(warmed["revision"], v.state["revision"]);
  assert_eq!(warmed["tape_ms"], 197);
  for (action, at, other) in [
    ("go_out", 966, 197),
    ("go_in", 197, 966),
    ("go_out", 966, 197),
  ] {
    v.change(marks(action));
    assert_eq!(v.state["tape_ms"], at);
    assert_eq!(v.state["preload"]["used_picture"], true);
    assert_eq!(v.state["preload"]["paired_mark_ready_ms"], other);
  }
  // Relinking the path invalidates only the predicted image. An ordinary
  // decode must still produce the exact requested picture.
  let media = folder.path().join("media/sample.mp4");
  let replacement = folder.path().join("relinked.mp4");
  fs::copy(&media, &replacement).unwrap();
  fs::rename(replacement, media).unwrap();
  v.change(marks("go_in"));
  assert_eq!(v.state["preload"]["used_picture"], false);
  assert_eq!(v.state["tape_ms"], 197);
  assert_eq!(v.timeline(), timeline);
}

#[test]
#[ignore = "alternates between real and implied mark pictures across a dissolve"]
fn paired_marks_follow_three_point_edits_and_do_not_extend_short_selections() {
  let (_folder, mut v) = setup(false);
  v.change(aligned());
  v.change(json!({"op":"source_viewer","action":"load","clip_id":"middle","source_ms":1120}));
  v.change(json!({"op":"source_viewer","action":"mark_all"}));
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":197,"end_ms":611}));
  v.change(json!({"op":"timeline_marks","action":"clear_out"}));
  assert_eq!(v.state["preview_marks"]["at_ms"], 1197);
  v.change(json!({"op":"timeline_marks","action":"go_in"}));
  v.change(json!({"op":"preview_marks","action":"go"}));
  assert_eq!(v.state["tape_ms"], 1166);
  assert_eq!(v.state["preload"]["paired_mark_ready_ms"], 197);
  v.change(json!({"op":"timeline_marks","action":"go_in"}));
  assert_eq!(v.state["preload"]["used_picture"], true);
  assert_eq!(v.state["preload"]["paired_mark_ready_ms"], 1166);
  v.change(json!({"op":"view","preview_marks":false}));
  v.change(json!({"op":"timeline_marks","action":"go_out"}));
  assert_eq!(v.state["preload"]["used_picture"], true);
  assert_eq!(v.state["tape_ms"], 1166);
  assert!(v.state["timeline_marks"]["out_ms"].is_null());
  assert_eq!(v.state["source_viewer"]["source_ms"], 1120);
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":311,"end_ms":333}));
  v.change(json!({"op":"timeline_marks","action":"go_out"}));
  assert_eq!(v.state["tape_ms"], 311);
  let ready = until(&v, |s| s["preload"]["next_edit_ready_ms"] == 320);
  assert!(ready["preload"]["paired_mark_ready_ms"].is_null());
}

#[cfg(feature = "visual-tests")]
fn press(control: &str) -> Value {
  json!({"op":"test_monitor","control":control})
}

#[cfg(feature = "visual-tests")]
fn sample(v: &Viewer) -> image::RgbImage {
  let frame = v.capture();
  let bottom = play_button_y(v, &frame) - 35;
  let mid = (85 + bottom) / 2;
  image::imageops::crop_imm(&frame, frame.width() / 2 - 160, mid - 72, 320, 144).to_image()
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "compares hidden monitor pixels for prepared pictures and direct off-grid seeks"]
fn paired_mark_pictures_match_direct_seeks_inside_and_after_the_dissolve() {
  let (_dir, mut v) = setup(false);
  v.change(aligned());
  v.change(json!({"op":"view","media_pool":false,"inspector":false}));
  v.change(seek(356));
  let first = sample(&v);
  v.change(seek(966));
  let last = sample(&v);
  assert!(first != last);
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":356,"end_ms":982}));
  v.change(json!({"op":"timeline_marks","action":"go_out"}));
  until(&v, |s| s["preload"]["paired_mark_ready_ms"] == 356);
  for (action, picture) in [("go_in", first), ("go_out", last)] {
    v.change(json!({"op":"timeline_marks","action":action}));
    assert_eq!(v.state["preload"]["used_picture"], true);
    assert!(
      sample(&v) == picture,
      "Prepared image differed for {action}"
    );
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "reads back the displayed picture after the previous viewer texture was released"]
fn adjacent_edit_returns_restore_distinct_monitor_pixels() {
  let (_dir, mut v) = setup(false);
  v.change(aligned());
  v.change(json!({"op":"view","media_pool":false,"inspector":false}));
  v.change(seek(320));
  let first = sample(&v);
  v.change(step(true));
  let second = sample(&v);
  assert!(first != second);
  for (forward, picture) in [(false, first), (true, second)] {
    v.change(step(forward));
    assert_eq!(v.state["preload"]["used_picture"], true);
    assert!(sample(&v) == picture, "Monitor pixels changed on return");
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "exercises actual timeline buttons in the narrow and dual viewers"]
fn keyboard_and_transport_share_the_same_edit_points_with_source_and_marks_untouched() {
  let (_dir, mut v) = setup(true);
  v.change(aligned());
  v.change(json!({"op":"view","inspector":true,"media_pool":true,"viewport_span_ms":1000}));
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":196,"end_ms":816}));
  v.change(seek(638));
  let original = v.timeline();
  v.change(press("key-up"));
  assert_eq!(v.state["tape_ms"], 320);
  v.change(press("next-edit"));
  assert_eq!(v.state["tape_ms"], 920);
  v.change(press("key-down"));
  assert_eq!(v.state["tape_ms"], 1360);
  v.change(press("previous-edit"));
  assert_eq!(v.state["tape_ms"], 920);
  v.change(json!({"op":"source_viewer","action":"load","clip_id":"intro","source_ms":80}));
  let parked = v.state["source_viewer"]["source_ms"].clone();
  v.change(press("previous-edit"));
  assert_eq!(v.state["tape_ms"], 320);
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  v.change(press("next-edit"));
  assert_eq!(v.state["source_viewer"]["source_ms"], parked);
  assert_eq!(v.state["tape_ms"], 920);
  assert_eq!(v.state["timeline_marks"]["range"], json!(196..816));
  assert_eq!(v.timeline(), original);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "runs the visible forward, reverse and stop buttons in an inactive window"]
fn timeline_shuttle_controls_play_both_directions_and_stop_at_the_viewed_frame() {
  let (_dir, mut v) = setup(false);
  v.change(json!({"op":"view","media_pool":false,"inspector":false}));
  v.change(json!({"op":"speed","action":"set_curve","shot_id":"cutaway","speed":{"rate":0.25}}));
  v.change(seek(1450));
  play_button_y(&v, &v.capture());
  let frame = v.state["tape_ms"].as_u64().unwrap();
  v.change(press("step-back"));
  assert!(v.state["tape_ms"].as_u64().unwrap() < frame);
  v.change(press("step-forward"));
  let cut = v.timeline();
  for (control, rate) in [("play-reverse", -1.), ("play-forward", 1.)] {
    v.change(seek(1450));
    v.call(press(control));
    until(&v, |s| {
      let at = s["tape_ms"].as_u64().unwrap();
      s["rate"].as_f64() == Some(rate) && if rate > 0. { at > 1450 } else { at < 1450 }
    });
    // Hidden viewers have no display ticks. Draw the playing state so
    // the click reaches the newly enabled Stop control.
    let playing = v.call(json!({"op":"wait","rendered":true}));
    assert_eq!(playing["state"]["playing"], true);
    let paused = v.call(press("stop-playback"));
    v.wait_for(paused["state"]["revision"].as_u64().unwrap());
    assert_eq!(v.state["playing"], false);
    assert!(
      (1..v.state["duration_ms"].as_u64().unwrap()).contains(&v.state["tape_ms"].as_u64().unwrap())
    );
  }
  assert_eq!(v.timeline(), cut);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks both sets of playback buttons against the independent clocks"]
fn dual_controls_apply_the_outer_buttons_to_their_own_clock() {
  let (_dir, mut v) = setup(true);
  v.change(seek(490));
  v.change(json!({"op":"view","media_pool":true,"inspector":true}));
  v.change(
    json!({"op":"source_viewer","action":"load","source_file":"sample.mp4","source_ms":1600}),
  );
  let original = v.timeline();
  let source = |action: &str| json!({"op":"source_viewer","action":action});
  for (command, edge) in [
    (press("source-start"), "start_ms"),
    (press("source-end"), "end_ms"),
    (source("go_start"), "start_ms"),
    (source("go_end"), "end_ms"),
  ] {
    v.change(command);
    assert_eq!(
      v.state["source_viewer"]["source_ms"],
      v.state["source_viewer"][edge]
    );
    assert_eq!(v.state["source_viewer"]["focus"], "source");
    assert_eq!(v.state["tape_ms"], 490);
  }
  for (key, rate) in [("source-reverse", -1.), ("source-play", 1.)] {
    v.change(json!({"op":"source_viewer","action":"seek","source_ms":1600}));
    v.call(press(key));
    until(&v, |s| {
      let source = &s["source_viewer"];
      let at = source["source_ms"].as_u64().unwrap();
      source["rate"].as_f64() == Some(rate) && if rate > 0. { at > 1600 } else { at < 1600 }
    });
    let playing = v.call(json!({"op":"wait","rendered":true}));
    assert_eq!(playing["state"]["source_viewer"]["playing"], true);
    let stop = v.call(press("source-stop"));
    v.wait_for(stop["state"]["revision"].as_u64().unwrap());
    assert_eq!(v.state["source_viewer"]["playing"], false);
    assert_eq!(v.state["tape_ms"], 490);
  }
  let parked = v.state["source_viewer"]["source_ms"].clone();
  v.change(press("next-edit"));
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  assert_eq!(v.state["tape_ms"], 920);
  assert_eq!(v.state["source_viewer"]["source_ms"], parked);
  assert_eq!(v.timeline(), original);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks frame readiness on the timeline ruler and playback settings in a hidden window"]
fn preload_indicators_follow_prepared_pictures_and_preserve_cache_hits_when_hidden() {
  let (_folder, mut v) = setup(true);
  v.change(aligned());
  let timeline = v.timeline();
  v.change(json!({"op":"view","playback_options":true,"media_pool":false,"inspector":false}));
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":197,"end_ms":982}));
  v.change(json!({"op":"timeline_marks","action":"go_in"}));
  assert_eq!(v.state["view"]["preload_indicators"], true);
  let cursor = v.watch_cursor();
  let ready = until(&v, |s| {
    s["preload"]["previous_edit_ready_ms"] == 0 && s["preload"]["next_ready_ms"] == 420
  });
  let preload = &ready["preload"];
  assert_eq!(preload["ready_ms"], json!([0, 320, 420, 966]));
  assert_eq!(preload["preparing_ms"], Value::Null);
  assert!(
    preload["first_ready_ms"].as_u64().unwrap() <= preload["first_picture_ms"].as_u64().unwrap()
  );
  assert_eq!(v.watch_cursor()["playback"], cursor["playback"]);
  // Compare the same ruler pixels with the indicators on and off.
  // Include the left edge at zero. The header icon and unrelated
  // blues in the footage cannot satisfy this check.
  let visible = v.capture();
  v.change(press("preload-indicators"));
  assert_eq!(v.state["view"]["preload_indicators"], false);
  let hidden = v.capture();
  let columns = |y| {
    (114..visible.width() - 18)
      .filter(|&x| {
        let [r, g, b] = visible.get_pixel(x, y).0;
        r.abs_diff(70) < 18
          && g.abs_diff(159) < 20
          && b > 229
          && hidden.get_pixel(x, y) != visible.get_pixel(x, y)
      })
      .collect::<Vec<_>>()
  };
  let pixels = (0..visible.height())
    .map(columns)
    .max_by_key(|xs| xs.len())
    .unwrap();
  for at in [0, 320, 420, 966] {
    let x = (114 + (visible.width() - 132) * at / 1360).clamp(119, visible.width() - 23);
    assert!(
      pixels.iter().filter(|p| p.abs_diff(x) <= 6).count() >= 7,
      "Missing {at} ms indicator near column {x}. Visible marks {pixels:?}"
    );
  }
  assert_eq!(v.state["preload"]["ready_ms"], preload["ready_ms"]);
  v.change(json!({"op":"timeline_marks","action":"go_out"}));
  assert_eq!(v.state["tape_ms"], 966);
  assert_eq!(v.state["preload"]["used_picture"], true);
  v.change(json!({"op":"view","preload_indicators":true}));
  assert_eq!(v.state["view"]["preload_indicators"], true);
  assert_eq!(v.timeline(), timeline);
}
