use super::*;

fn open(root: &Path) -> Viewer {
  let mut v = Viewer::launch_with(
    root,
    &["--project", "workspace/project.cutproj", "--resume"],
  );
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"seek","tape_ms":235}));
  v
}

fn setup() -> (tempfile::TempDir, PathBuf, Viewer) {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  documents::migrate(&root);
  narrow_session(&root);
  let v = open(&root);
  (folder, root, v)
}

fn edit(v: &Viewer) -> Value {
  v.call(json!({"op":"transition","action":"inspect"}))["data"].take()
}

fn set(kind: &str, ms: u64) -> Value {
  json!({"op":"transition","action":"set","from":"first-shot-id","to":"cutaway","kind":kind,"duration_ms":ms})
}

#[test]
#[ignore = "uses an offscreen project and local media"]
fn transition_edits_expose_limits_dry_run_history_and_background_targets() {
  let (_dir, root, mut v) = setup();
  let before = v.timeline();
  let position = v.state["tape_ms"].clone();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  let point = edit(&v);
  assert_eq!(point["from"], "first-shot-id");
  assert_eq!(point["max_duration_ms"], 319);
  assert_eq!(point["max_duration_frames"], 9);
  assert_eq!(point["center_ms"], 320);
  for bad in [
    set("dissolve", 320),
    set("cut", 100),
    set("fade", 0),
    json!({"op":"transition","action":"inspect","from":"cutaway"}),
    json!({"op":"transition","action":"select","from":"first-shot-id","to":"second-shot-id"}),
    json!({"op":"transition","action":"set","from":"first-shot-id","to":"cutaway","kind":"dissolve","duration_frames":4,"duration_ms":133}),
    json!({"op":"transition","action":"set","from":"first-shot-id","to":"cutaway","kind":"dissolve","duration_frames":u64::MAX}),
  ] {
    v.reject(bad);
  }
  let plan = v.call(json!({"op":"transition","action":"standard","dry_run":true}));
  assert_eq!(plan["data"]["transition"]["duration_ms"], 319);
  assert_eq!(plan["data"]["transition"]["timeline_delta_ms"], -319);
  assert_eq!(v.timeline(), before);
  let mut cmd = json!({"op":"transition","action":"set","from":"first-shot-id","to":"cutaway",
    "kind":"blur","duration_frames":4,"if_effects":before["effects_id"],"inspect":true,"dry_run":true});
  let predicted = v.call(cmd.clone())["data"].take();
  assert_eq!(predicted["transition"]["duration_ms"], 133);
  assert_eq!(v.state["tape_ms"], position);
  cmd["dry_run"] = json!(false);
  let applied = v.change(cmd.clone());
  v.reject(cmd);
  assert_eq!(v.state["tape_ms"], 254);
  assert_eq!(v.state["view"]["inspector_section"], "transition");
  assert_eq!(applied["transition"], predicted["transition"]);
  assert_eq!(applied["effects_id"], predicted["effects_id"]);
  assert_eq!(applied["duration_ms"], 1227);
  let written = v.timeline();
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  v.change(json!({"op":"transition","action":"set","from":"cutaway","to":"second-shot-id","kind":"fade","duration_ms":400}));
  assert_eq!(edit(&v)["max_duration_ms"], 199);
  // The next dissolve begins at 387 ms, although its center is at 587 ms.
  // A midpoint-only search would play the first one at this position.
  v.change(json!({"op":"seek","tape_ms":388}));
  assert_eq!(edit(&v)["from"], "cutaway");
  let playing = v.call(json!({"op":"effects","action":"loop_join","padding_ms":25}));
  assert_eq!(
    playing["state"]["effects"]["loop"],
    json!({"start":362,"end":812})
  );
  let pause = v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(pause["state"]["revision"].as_u64().unwrap());
  v.change(json!({"op":"seek","tape_ms":254}));
  v.reject(set("whip", 200));
  let unchanged = v.timeline();
  assert_eq!(v.change(set("blur", 133))["changed"], false);
  assert_eq!(v.timeline(), unchanged);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), written);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"redo"}));
  assert_eq!(v.timeline(), written);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  let foreground = v.timeline();
  let foreground_time = v.state["tape_ms"].clone();
  v.reject(json!({"op":"transition","action":"inspect"}));
  let mut bg = set("whip", 170);
  bg["target_sequence"] = json!("first");
  bg["inspect"] = json!(true);
  v.reject(bg.clone());
  bg["inspect"] = json!(false);
  v.change(bg);
  let query = v.call(
    json!({"op":"transition","action":"inspect","target_sequence":"first",
    "from":"first-shot-id","to":"cutaway"}),
  );
  assert_eq!(query["data"]["duration_ms"], 170);
  assert_eq!(query["data"]["kind"], "whip");
  assert_eq!(v.timeline(), foreground);
  assert_eq!(v.state["tape_ms"], foreground_time);
  v.change(json!({"op":"edit","action":"save","target_sequence":"first"}));
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let v = open(&root);
  assert_eq!(edit(&v)["kind"], "whip");
  assert_eq!(edit(&v)["duration_ms"], 170);
}

#[cfg(feature = "visual-tests")]
fn click(id: &str) -> Value {
  json!({"op":"test_monitor","control":id})
}

#[cfg(feature = "visual-tests")]
fn prepare(v: &mut Viewer) {
  v.change(json!({"op":"view","media_pool":false,"inspector":true,"inspector_width":250,"video_height":64}));
}

#[test]
#[cfg(feature = "visual-tests")]
#[ignore = "operates real GPUI controls in a hidden window"]
fn transition_edits_inspector_keyboard_frames_navigation_and_cancel() {
  let (_dir, _root, mut v) = setup();
  prepare(&mut v);
  let pristine = v.timeline();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  v.change(json!({"op":"source_viewer","action":"match"}));
  v.change(click("key-switch-viewer"));
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  v.change(click("key-transition"));
  assert_eq!(v.timeline(), pristine);
  v.change(json!({"op":"source_viewer","action":"hide"}));
  v.change(click("transition-select"));
  assert_eq!(v.state["view"]["inspector_section"], "transition");
  assert_eq!(v.state["tape_ms"], 320);
  assert_eq!(v.timeline(), pristine);
  v.change(click("key-transition"));
  assert_eq!(edit(&v)["kind"], "dissolve");
  assert_eq!(edit(&v)["duration_ms"], 319);
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  let current = v.timeline();
  v.change(click("transition-frames"));
  v.change(click("transition:10"));
  assert_eq!(v.state["view"]["transition_input"]["valid"], false);
  v.change(click("key-enter"));
  assert_eq!(v.timeline(), current);
  v.change(click("key-escape"));
  v.change(click("transition-frames"));
  v.change(click("transition:6"));
  let info =
    v.call(json!({"op":"effects","action":"inspect"}))["data"]["inspector"]["transition"].take();
  assert_eq!(info["preview"], true);
  assert_eq!(info["duration_ms"], 200);
  v.reject(set("whip", 111));
  assert_eq!(v.timeline(), current);
  v.change(click("key-enter"));
  assert_eq!(edit(&v)["duration_ms"], 200);
  v.change(click("transition-ms"));
  v.change(click("transition:159"));
  v.change(click("key-up"));
  v.change(click("key-enter"));
  assert_eq!(edit(&v)["duration_ms"], 160);
  for kind in ["whip", "fade", "blur", "dissolve"] {
    v.change(click(&format!("transition-{kind}")));
    assert_eq!(edit(&v)["kind"], kind);
    assert_eq!(edit(&v)["duration_ms"], 160);
    assert_eq!(v.state["tape_ms"], 240);
  }
  for (edge, time) in [("start", 160), ("middle", 240), ("end", 320)] {
    v.change(click(&format!("transition-go-{edge}")));
    assert_eq!(v.state["tape_ms"], time);
    assert_eq!(edit(&v)["from"], "first-shot-id");
  }
  v.change(click("transition-next"));
  assert_eq!(edit(&v)["from"], "cutaway");
  v.call(click("transition-loop"));
  let looped = until(&v, |s| {
    s["playing"] == true
      && s["effects"]["loop"].is_object()
      && s["rendered_revision"] == s["revision"]
  });
  assert_eq!(looped["effects"]["loop"]["start"], 0);
  assert_eq!(
    edit(&v)["from"],
    "cutaway",
    "pre-roll changed the active edit"
  );
  let inspector = v.call(json!({"op":"effects","action":"inspect"}));
  assert_eq!(
    inspector["data"]["inspector"]["transition"]["from"],
    "cutaway"
  );
  let stopped = v.call(click("transition-loop"));
  v.wait_for(stopped["state"]["revision"].as_u64().unwrap());
  assert_eq!(v.state["tape_ms"], 760);
  assert!(v.state["effects"]["loop"].is_null());
  v.change(click("transition-previous"));
  assert_eq!(edit(&v)["from"], "first-shot-id");
  v.change(click("transition-cut"));
  assert_eq!(v.timeline(), pristine);
  assert_eq!(v.state["tape_ms"], 320);
  v.change(click("double-transition-select"));
  assert_eq!(edit(&v)["kind"], "dissolve");
}

#[test]
#[cfg(feature = "visual-tests")]
#[ignore = "checks the preview pixels of a hidden editable timeline"]
fn transition_edits_native_handles_share_the_program_frame_without_changing_history() {
  let (_dir, _root, mut v) = setup();
  prepare(&mut v);
  v.change(json!({"op":"transition","action":"select"}));
  v.change(click("transition-dissolve"));
  let before = v.timeline();
  let time = v.state["tape_ms"].clone();
  let center = |v: &Viewer| image::imageops::crop_imm(&v.capture(), 194, 102, 160, 78).to_image();
  let prior = center(&v);
  for (id, dx) in [
    ("transition-start", 45),
    ("transition-end", -45),
    ("transition-duration", -72),
  ] {
    let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
    let drag = json!({"op":"test_monitor","control":id,"drag_px":dx,"down":true});
    for confirm in [false, true] {
      v.change(drag.clone());
      let pending = v.state["effects"]["transition_drag"].clone();
      let duration = pending["duration_ms"].as_u64().unwrap();
      assert!((1..319).contains(&duration), "{pending}");
      assert_eq!(v.state["tape_ms"], time);
      assert_eq!(v.timeline(), before);
      assert_eq!(v.state["edit"]["history"]["head"], head);
      v.reject(set("cut", 0));
      let shown = center(&v);
      assert_ne!(prior.as_raw(), shown.as_raw(), "preview did not change");
      if confirm {
        v.change(json!({"op":"test_monitor","control":id,"down":false}));
        assert_eq!(v.state["tape_ms"], pending["center_ms"]);
        assert_eq!(edit(&v)["duration_ms"], duration);
        assert_eq!(v.state["edit"]["history"]["head"], head + 1);
        assert!(shown == center(&v), "commit differs from preview");
        v.change(json!({"op":"undo"}));
        v.change(
          json!({"op":"transition","action":"select","from":"first-shot-id","to":"cutaway"}),
        );
      } else {
        v.change(click("key-escape"));
        assert!(prior == center(&v));
      }
      assert_eq!(v.timeline(), before);
    }
  }
}

#[test]
#[ignore = "checks fixed edits on an isolated project with original media"]
fn transition_edits_alignment_keeps_trims_and_beat_and_reopens_with_history() {
  let (_folder, root, mut v) = setup();
  let original = v.timeline();
  let music = v.state["music"].clone();
  let limits = json!({"overlap":319, "start":599, "center":400, "end":200});
  assert_eq!(edit(&v)["limits_ms"], limits);
  let mut set_fixed = set("dissolve", 200);
  set_fixed["alignment"] = json!("center");
  set_fixed["inspect"] = json!(true);
  let mut plan = set_fixed.clone();
  plan["dry_run"] = json!(true);
  let estimate = v.call(plan)["data"].take();
  assert_eq!(estimate["duration_ms"], 1360);
  assert_eq!(estimate["transition"]["timeline_delta_ms"], 0);
  assert_eq!(v.timeline(), original);
  let applied = v.change(set_fixed);
  assert_eq!(applied["transition"], estimate["transition"]);
  let centered = v.timeline();
  assert_eq!(centered["shots"][0]["retained_output"], json!(0..320));
  assert_eq!(centered["shots"][1]["retained_output"], json!(320..920));
  assert_eq!(v.state["music"], music);
  let at = |v: &Viewer, time| {
    v.call(json!({"op":"effects","action":"sample","time_ms":time}))["data"].take()
  };
  for (mode, start, middle, end) in [
    ("center", 220, 320, 420),
    ("start", 320, 420, 520),
    ("end", 120, 220, 320),
  ] {
    let mut request =
      json!({"op":"transition","action":"align","alignment":mode,"inspect":true,"dry_run":true});
    let predicted = v.call(request.clone())["data"].take();
    request["dry_run"] = json!(false);
    let write = v.change(request);
    assert_eq!(write["transition"], predicted["transition"]);
    let point = edit(&v);
    assert_eq!(point["limits_ms"], limits);
    assert_eq!(point["alignment"], mode);
    assert_eq!(point["start_ms"], start);
    assert_eq!(point["center_ms"], middle);
    assert_eq!(point["end_ms"], end);
    assert_eq!(point["cut_ms"], 320);
    let snap = v.call(json!({"op":"timeline_snap","tape_ms":315}));
    assert_eq!(
      snap["data"]["snap_target"],
      json!({"target":"cut","tape_ms":320,"number":2})
    );
    assert_eq!(v.state["tape_ms"], middle);
    let t = v.timeline();
    assert_eq!(t["duration_ms"], 1360);
    for row in 0..3 {
      for field in ["start_ms", "end_ms", "shot_id"] {
        assert_eq!(t["shots"][row][field], original["shots"][row][field]);
      }
    }
    assert_eq!(t["shots"][2], original["shots"][2]);
    let a = at(&v, middle);
    assert_eq!(a["progress"], 0.5);
    assert_eq!(a["first"]["source_ms"], (1000 + middle) as f64);
    assert_eq!(a["second"]["source_ms"], (middle - 120) as f64);
    assert_eq!(a["second"]["shot_ms"], (middle - 320).max(0));
    assert_eq!(at(&v, end)["transition"], "cut");
    assert_eq!(v.state["music"], music);
    let place = v.call(
      json!({"op":"music","action":"place","shot_id":"cutaway","source_ms":100,"dry_run":true}),
    );
    assert_eq!(place["data"]["tape_ms"], 320);
    for (time, expected) in [(319, 0..320), (320, 320..920)] {
      v.change(json!({"op":"seek","tape_ms":time}));
      v.change(json!({"op":"timeline_marks","action":"shot"}));
      assert_eq!(
        v.state["timeline_marks"]["range"],
        json!(expected),
        "{mode} at {time}"
      );
    }
    v.change(json!({"op":"timeline_marks","action":"clear"}));
  }
  let saved = v.timeline();
  // This frame is inside the incoming handle. A change of alignment must
  // keep output time even though that handle will no longer be in use.
  v.change(json!({"op":"seek","tape_ms":232}));
  v.change(json!({"op":"transition","action":"align","alignment":"start"}));
  assert_eq!(v.state["tape_ms"], 232);
  assert_eq!(v.state["music"], music);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), saved);
  v.reject(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":100}]}));
  v.reject(json!({"op":"speed","action":"set_curve","shot_id":"cutaway","speed":{"rate":2}}));
  v.reject(
    json!({"op":"effects","action":"replace","recipe":{"transitions":[
      {"from":"first-shot-id","to":"cutaway","kind":"dissolve","duration_ms":201,"alignment":"end"}
    ]}}),
  );
  assert_eq!(v.timeline(), saved);
  v.change(json!({"op":"transition","action":"standard","alignment":"start","inspect":true}));
  assert_eq!(edit(&v)["duration_ms"], 599);
  v.reject(json!({"op":"transition","action":"align","alignment":"end"}));
  let fit = v.change(
    json!({"op":"transition","action":"align","alignment":"end","fit":true,"inspect":true}),
  );
  assert_eq!(fit["transition"]["duration_ms"], 200);
  assert_eq!(v.timeline(), saved);
  v.change(json!({"op":"transition","action":"align","alignment":"overlap","inspect":true}));
  assert_eq!(v.timeline()["duration_ms"], 1160);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), saved);
  v.change(json!({"op":"edit","action":"save"}));
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let v = open(&root);
  assert_eq!(v.timeline(), saved);
  assert_eq!(edit(&v)["alignment"], "end");
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks fixed cut buttons and handles on a narrow hidden timeline"]
fn transition_edits_alignment_buttons_resize_and_preview_only_the_moving_edges() {
  let (_folder, _root, mut v) = setup();
  prepare(&mut v);
  v.change(click("transition-select"));
  v.change(click("align-center"));
  assert_eq!(edit(&v)["duration_ms"], 400);
  v.change(click("align-end"));
  assert_eq!(edit(&v)["duration_ms"], 200);
  let center = |v: &Viewer| image::imageops::crop_imm(&v.capture(), 194, 102, 160, 78).to_image();
  for (mode, grip, dx) in [
    ("start", "transition-end", -19),
    ("end", "transition-start", 19),
    ("center", "transition-start", 19),
  ] {
    v.change(click(&format!("align-{mode}")));
    let point = edit(&v);
    assert_eq!(point["alignment"], mode);
    let original = v.timeline();
    v.change(json!({"op":"test_monitor","control":grip,"drag_px":dx,"down":true}));
    let pending = v.state["effects"]["transition_drag"].clone();
    assert_eq!(pending["timeline_delta_ms"], 0);
    assert_eq!(pending["cut_ms"], 320);
    assert_eq!(pending["alignment"], mode);
    assert_eq!(v.timeline(), original);
    let frame = center(&v);
    v.change(json!({"op":"test_monitor","control":grip,"down":false}));
    assert_eq!(v.timeline()["duration_ms"], 1360);
    assert_eq!(edit(&v)["duration_ms"], pending["duration_ms"]);
    assert_eq!(v.state["tape_ms"], pending["center_ms"]);
    assert!(center(&v) == frame, "{mode} frame changed on release");
    v.change(json!({"op":"undo"}));
    assert_eq!(v.timeline(), original);
    v.change(json!({"op":"transition","action":"select","from":"first-shot-id","to":"cutaway"}));
  }
  v.change(click("align-overlap"));
  assert_eq!(v.timeline()["duration_ms"], 1160);
  v.change(click("transition-cut"));
  assert_eq!(v.timeline()["duration_ms"], 1360);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks the selected transition boundary against the hidden Program viewer"]
fn transition_edits_follow_the_selected_edge_during_drag_and_entry() {
  let (_folder, _root, mut v) = setup();
  prepare(&mut v);
  v.reject(json!({"op":"transition","action":"standard","at":"end"}));
  v.reject(json!({"op":"transition","action":"select","at":"unknown"}));
  v.change(
    json!({"op":"transition","action":"standard","alignment":"center","inspect":true,"at":"end"}),
  );
  assert_eq!(v.state["tape_ms"], 520);
  let original = v.timeline();
  let picture = |v: &Viewer| image::imageops::crop_imm(&v.capture(), 194, 102, 160, 78).to_image();
  let first = picture(&v);
  for cancel in [true, false] {
    v.change(json!({"op":"test_monitor","control":"transition-end","drag_px":-25,"down":true}));
    let proposed = v.state["effects"]["transition_drag"].clone();
    assert_eq!(proposed["preview_ms"], proposed["end_ms"]);
    let end = proposed["end_ms"].as_u64().unwrap();
    assert!((321..520).contains(&end));
    assert_eq!(v.state["tape_ms"], 520);
    assert_eq!(v.timeline(), original);
    let shown = picture(&v);
    if cancel {
      v.change(click("key-escape"));
      assert_eq!(v.state["tape_ms"], 520);
      assert!(picture(&v) == first);
      assert_eq!(v.timeline(), original);
    } else {
      v.change(json!({"op":"test_monitor","control":"transition-end","down":false}));
      assert_eq!(v.state["tape_ms"], end);
      assert!(picture(&v) == shown);
    }
  }
  v.change(json!({"op":"transition","action":"select","at":"start"}));
  assert_eq!(v.state["tape_ms"], edit(&v)["start_ms"]);
  v.change(click("transition-ms"));
  v.change(click("transition:124"));
  let input = v.call(json!({"op":"effects","action":"inspect"}));
  assert_eq!(input["data"]["inspector"]["transition"]["preview_ms"], 258);
  let shown = picture(&v);
  v.change(click("key-enter"));
  assert_eq!(v.state["tape_ms"], 258);
  assert!(picture(&v) == shown);
  v.change(click("transition-go-end"));
  assert_eq!(v.state["tape_ms"], 382);
  v.change(click("transition-frames"));
  v.change(click("transition:6"));
  v.change(click("key-enter"));
  assert_eq!(v.state["tape_ms"], 420);
}

fn full_edges(v: &mut Viewer) {
  v.change(json!({"op":"trim","shots":[
    {"shot_id":"first-shot-id","end_ms":2000},{"shot_id":"cutaway","start_ms":0}
  ]}));
  v.change(json!({"op":"transition","action":"select","from":"first-shot-id","to":"cutaway"}));
}

#[test]
#[ignore = "checks both source edges and a transition as a single revision"]
fn transition_trim_saves_one_revision_and_previews_without_replacing_the_mix() {
  let (_folder, root, mut v) = setup();
  let before = v.timeline();
  let music = v.state["music"].clone();
  let history = v.state["edit"]["history"].clone();
  let request = json!({"op":"transition","action":"preview_trim","alignment":"center","duration_frames":15,"at":"start"});
  let mut fixed = set("dissolve", 500);
  fixed["alignment"] = json!("center");
  v.reject(fixed.clone());
  fixed["trim"] = json!(true);
  fixed["if_timeline"] = before["timeline_id"].clone();
  fixed["dry_run"] = json!(true);
  let plan = v.call(fixed.clone())["data"].take();
  assert_eq!(plan["duration_ms"], 1310);
  assert_eq!(plan["transition"]["trim"]["incoming"]["after_ms"], 250);
  assert_eq!(plan["transition"]["trim"]["outgoing"]["after_ms"], 1320);
  assert_eq!(plan["transition"]["timeline_delta_ms"], -50);
  assert!(edit(&v)["trim_limits_ms"]["center"].as_u64().unwrap() >= 500);
  let stage = v.change(request.clone());
  assert_eq!(stage["trim"], plan["transition"]["trim"]);
  assert_eq!(stage["preview_ms"], 70);
  assert_eq!(stage["soundtrack_change"], "score");
  assert_eq!(plan["transition"]["soundtrack_change"], "score");
  assert_eq!(stage["valid"], true);
  assert_eq!(stage, v.state["effects"]["transition_trim"]);
  assert_eq!(v.state["edit"]["history"], history);
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["music"], music);
  v.reject(set("cut", 0));
  v.reject(json!({"op":"transition","action":"commit_trim","if_timeline":"stale"}));
  v.change(json!({"op":"transition","action":"cancel_trim"}));
  assert_eq!(v.state["edit"]["history"], history);
  assert_eq!(v.timeline(), before);
  v.reject(json!({"op":"transition","action":"commit_trim"}));
  v.change(request);
  let commit =
    v.change(json!({"op":"transition","action":"commit_trim","if_timeline":before["timeline_id"]}));
  assert_eq!(commit["transition"], plan["transition"]);
  assert!(v.state["effects"]["transition_trim"].is_null());
  assert_eq!(v.state["tape_ms"], 70);
  assert_ne!(v.state["music"], music);
  let changed = v.timeline();
  assert_eq!(changed["duration_ms"], 1310);
  assert_eq!(changed["shots"][1]["start_ms"], 250);
  assert_eq!(
    v.state["edit"]["history"]["head"],
    history["head"].as_u64().unwrap() + 1
  );
  let review = v.call(json!({"op":"effects","action":"inspect"}));
  let changes = review["data"]["history"][0]["changes"].to_string();
  assert!(
    changes.contains("Center on cut") && changes.contains("Trim 02"),
    "{changes}"
  );
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["music"], music);
  v.change(json!({"op":"redo"}));
  assert_eq!(v.timeline(), changed);
  v.change(json!({"op":"edit","action":"save"}));
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let v = open(&root);
  assert_eq!(v.timeline(), changed);
}

#[test]
#[ignore = "checks the active and parked timelines against the same trim plan"]
fn transition_trim_updates_a_parked_cut_without_changing_the_active_tab() {
  let (_folder, _root, mut v) = setup();
  full_edges(&mut v);
  let before = v.timeline();
  assert_eq!(
    edit(&v)["handles_ms"],
    json!({"outgoing_tail_ms":0,"incoming_head_ms":0})
  );
  let mut req = set("whip", 400);
  req["alignment"] = json!("center");
  req["trim"] = json!(true);
  req["dry_run"] = json!(true);
  req["if_timeline"] = before["timeline_id"].clone();
  let expected = v.call(req.clone())["data"].take();
  v.change(json!({"op":"transition","action":"preview_trim","alignment":"center"}));
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  let active = v.timeline();
  assert!(v.state["effects"]["transition_trim"].is_null());
  v.reject(json!({"op":"transition","action":"commit_trim"}));
  v.reject(json!({"op":"transition","action":"preview_trim","target_sequence":"first","alignment":"center"}));
  let parked =
    |v: &Viewer| v.call(json!({"op":"timeline","target_sequence":"first"}))["data"].take();
  assert_eq!(parked(&v), before);
  req["target_sequence"] = json!("first");
  let plan = v.call(req.clone())["data"].take();
  assert_eq!(plan["transition"], expected["transition"]);
  req["dry_run"] = json!(false);
  let written = v.change(req.clone());
  v.reject(req);
  assert_eq!(written["transition"], plan["transition"]);
  assert_eq!(written["duration_ms"], 1840);
  let updated = parked(&v);
  assert_eq!(updated["shots"][0]["end_ms"], 1800);
  assert_eq!(updated["shots"][1]["start_ms"], 200);
  assert_eq!(updated["timeline_id"], written["timeline_id"]);
  for result in [expected, plan, written] {
    assert_eq!(result["prior_timeline_id"], before["timeline_id"]);
    assert_eq!(result["timeline_id"], updated["timeline_id"]);
  }
  assert_eq!(v.timeline(), active);
  v.change(json!({"op":"undo","target_sequence":"first"}));
  assert_eq!(parked(&v), before);
  assert_eq!(v.timeline(), active);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks the narrow native trim panel and its Program frames"]
fn transition_trim_hidden_inspector_requires_confirmation_and_matches_program() {
  let (_folder, _root, mut v) = setup();
  prepare(&mut v);
  v.change(
    json!({"op":"transition","action":"preview_trim","alignment":"center","duration_frames":15}),
  );
  assert_eq!(
    v.state["effects"]["transition_trim"]["soundtrack_change"],
    "score"
  );
  v.change(click("transition-go-end"));
  assert_eq!(v.state["effects"]["transition_trim"]["preview_ms"], 570);
  v.change(click("trim-cancel"));
  full_edges(&mut v);
  let before = v.timeline();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  let picture = |v: &Viewer| image::imageops::crop_imm(&v.capture(), 194, 102, 160, 78).to_image();
  let first = picture(&v);
  v.change(click("align-center"));
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["effects"]["transition_trim"]["trim_limit_ms"], 799);
  v.change(click("trim-frames"));
  v.change(click("transition:28"));
  assert_eq!(v.state["effects"]["transition_trim"]["valid"], false);
  v.change(click("key-enter"));
  assert_eq!(v.timeline(), before);
  v.change(click("key-escape"));
  assert_eq!(v.state["edit"]["history"]["head"], head);
  assert!(v.state["effects"]["transition_trim"].is_null());
  assert!(picture(&v) == first);
  v.change(click("transition-trim"));
  v.change(click("trim-ms"));
  v.change(click("transition:400"));
  for (side, out_ms, in_ms) in [
    ("start", 1600, 0),
    ("end", 2000, 400),
    ("center", 1800, 200),
  ] {
    v.change(click(&format!("trim-align-{side}")));
    let plan = &v.state["effects"]["transition_trim"];
    assert_eq!(plan["trim"]["outgoing"]["after_ms"], out_ms);
    assert_eq!(plan["trim"]["incoming"]["after_ms"], in_ms);
    assert_eq!(plan["timeline_delta_ms"], -400);
    assert_eq!(v.timeline(), before);
  }
  for (at, ms) in [("start", 600), ("end", 1000), ("middle", 800)] {
    v.change(click(&format!("transition-go-{at}")));
    assert_eq!(v.state["effects"]["transition_trim"]["preview_ms"], ms);
    assert_eq!(v.state["tape_ms"], 1000);
  }
  let preview = picture(&v);
  assert!(preview != first);
  v.change(click("trim-apply"));
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  assert_eq!(v.state["tape_ms"], 800);
  assert_eq!(v.timeline()["duration_ms"], 1840);
  assert_eq!(edit(&v)["duration_ms"], 400);
  assert!(preview == picture(&v));
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), before);
  v.change(click("transition-trim"));
  v.change(click("trim-cancel"));
  assert!(v.state["effects"]["transition_trim"].is_null());
  assert_eq!(v.timeline(), before);
}

#[test]
#[ignore = "uses an isolated project with a saved soundtrack"]
fn transition_curve_preserves_source_clocks_mix_and_background_focus() {
  let (_dir, root, mut v) = setup();
  let shape = |curve: Value| json!({"op":"transition","action":"set_curve","curve":curve});
  v.reject(shape(json!("ease_in")));
  v.reject(json!({"op":"transition","action":"select","show_curve":true}));
  let mut base = set("dissolve", 240);
  base["alignment"] = json!("center");
  v.change(base.clone());
  assert_eq!(edit(&v)["curve"], "linear");
  let music = v.state["music"].clone();
  let before = v.timeline();
  let sample =
    |v: &Viewer| v.call(json!({"op":"effects","action":"sample","time_ms":320}))["data"].take();
  let plain = sample(&v);
  assert_eq!(plain["video_progress"], 0.5);
  for invalid in [
    json!("soft"),
    json!({"start_slope_pct":100}),
    json!({"start_slope_pct":301,"end_slope_pct":0}),
  ] {
    v.reject(shape(invalid));
  }
  let mut request = shape(json!("ease_in"));
  request["if_effects"] = before["effects_id"].clone();
  request["if_timeline"] = before["timeline_id"].clone();
  request["dry_run"] = json!(true);
  request["inspect"] = json!(true);
  let prediction = v.call(request.clone())["data"].take();
  assert_eq!(prediction["transition"]["timeline_delta_ms"], 0);
  assert_eq!(prediction["transition"]["curve"], "ease_in");
  assert_eq!(v.timeline(), before);
  request["dry_run"] = json!(false);
  let result = v.change(request.clone());
  assert_eq!(result["effects_id"], prediction["effects_id"]);
  assert_eq!(result["transition"], prediction["transition"]);
  v.reject(request);
  let after = sample(&v);
  assert_eq!(after["curve"], "ease_in");
  assert_eq!(after["progress"], 0.5);
  assert_eq!(after["video_progress"], 0.25);
  for side in ["first", "second"] {
    assert_eq!(plain[side], after[side]);
  }
  let overlap = v.call(json!({"op":"effects","action":"inspect"}))["data"]["overlap"].take();
  assert_eq!(overlap["progress"], 0.5);
  assert_eq!(overlap["video_progress"], 0.25);
  assert_eq!(v.state["music"], music);
  assert_eq!(v.state["tape_ms"], 320);
  assert_eq!(v.timeline()["duration_ms"], before["duration_ms"]);
  let idx = v.call(json!({"op":"edit_index","filter":"transitions"}));
  assert_eq!(idx["data"]["events"][0]["curve"], "ease_in");
  v.change(json!({"op":"transition","action":"align","alignment":"end","fit":true,"inspect":true}));
  assert_eq!(edit(&v)["curve"], "ease_in");
  base["kind"] = json!("blur");
  v.change(base.clone());
  assert_eq!(edit(&v)["curve"], "ease_in");
  let mut cut = set("cut", 0);
  cut["curve"] = json!("ease_in_out");
  v.reject(cut);
  v.change(set("cut", 0));
  assert_eq!(edit(&v)["curve"], "linear");
  v.change(json!({"op":"undo"}));
  assert_eq!(edit(&v)["curve"], "ease_in");
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  let visible = v.timeline();
  let time = v.state["tape_ms"].clone();
  let custom = json!({"start_slope_pct":75,"end_slope_pct":241});
  let mut change = shape(custom.clone());
  change["target_sequence"] = json!("first");
  change["from"] = json!("first-shot-id");
  change["to"] = json!("cutaway");
  change["inspect"] = json!(true);
  v.reject(change.clone());
  change["inspect"] = json!(false);
  v.change(change);
  assert_eq!(v.timeline(), visible);
  assert_eq!(v.state["tape_ms"], time);
  v.change(json!({"op":"edit","action":"save","target_sequence":"first"}));
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let mut reopened = open(&root);
  assert_eq!(edit(&reopened)["curve"], custom);
  base["curve"] = json!("linear");
  reopened.change(base);
  assert_eq!(edit(&reopened)["curve"], "linear");
}

#[test]
#[cfg(feature = "visual-tests")]
#[ignore = "checks real curve handles and preview frames in a hidden window"]
fn transition_curve_inspector_fits_above_music_and_commits_the_visible_program_frame() {
  let (_dir, _root, mut v) = setup();
  prepare(&mut v);
  v.change(json!({"op":"transition","action":"select"}));
  v.change(click("transition-dissolve"));
  v.change(click("transition-curve"));
  assert_eq!(v.state["view"]["transition_curve"], true);
  for (control, curve) in [
    ("transition-ease-in", "ease_in"),
    ("transition-ease-out", "ease_out"),
    ("transition-linear", "linear"),
    ("transition-ease-in-out", "ease_in_out"),
  ] {
    v.change(click(control));
    assert_eq!(edit(&v)["curve"], curve);
  }
  for (control, field) in [
    ("transition-go-start", "start_ms"),
    ("transition-go-middle", "center_ms"),
    ("transition-go-end", "end_ms"),
    ("transition-graph", "center_ms"),
  ] {
    v.change(click(control));
    assert_eq!(v.state["tape_ms"], edit(&v)[field]);
  }
  let picture = |v: &Viewer| image::imageops::crop_imm(&v.capture(), 194, 102, 160, 78).to_image();
  v.change(json!({"op":"seek","tape_ms":129}));
  v.change(click("transition-ease-in"));
  assert_eq!(v.state["tape_ms"], 129);
  v.change(click("transition-ease-in-out"));
  assert_eq!(v.state["tape_ms"], 129);
  // Borrow the processed picture only while the handle is down.
  let control = "transition-curve-start";
  let gesture = json!({"op":"test_monitor","control":control,"drag_px":-20,"down":true});
  v.change(gesture.clone());
  let program = picture(&v);
  v.change(click("key-escape"));
  v.change(json!({"op":"effects","action":"view","view":"source"}));
  let raw = picture(&v);
  assert!(raw != program);
  v.change(gesture);
  assert!(picture(&v) == program);
  v.change(click("key-escape"));
  assert!(picture(&v) == raw);
  assert_eq!(v.state["effects"]["view"], "source");
  v.change(json!({"op":"effects","action":"view","view":"program"}));
  for (control, dy, at, slope) in [
    (
      "transition-curve-start",
      -21,
      "first_third",
      "start_slope_pct",
    ),
    ("transition-curve-end", 26, "last_third", "end_slope_pct"),
  ] {
    v.change(json!({"op":"transition","action":"select","show_curve":true,"at":at}));
    let before = v.timeline();
    let time = v.state["tape_ms"].clone();
    let prior = picture(&v);
    let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
    for commit in [false, true] {
      v.change(json!({"op":"test_monitor","control":control,"drag_px":dy,"down":true}));
      let pending = v.state["effects"]["transition_drag"].clone();
      assert_eq!(pending["preview_ms"], time);
      assert_eq!(pending["timeline_delta_ms"], 0);
      assert!(pending["curve"][slope].as_u64().unwrap() > 0);
      assert_eq!(v.timeline(), before);
      assert_eq!(v.state["edit"]["history"]["head"], head);
      v.reject(set("cut", 0));
      let preview = picture(&v);
      assert!(preview != prior, "Video must change at the same time");
      if commit {
        v.change(json!({"op":"test_monitor","control":control,"down":false}));
        assert_eq!(v.state["tape_ms"], time);
        assert_eq!(edit(&v)["curve"], pending["curve"]);
        assert_eq!(v.state["edit"]["history"]["head"], head + 1);
        assert!(
          preview == picture(&v),
          "Program differs from the approved gesture"
        );
        v.change(json!({"op":"undo"}));
        assert_eq!(v.timeline(), before);
        v.change(json!({"op":"redo"}));
        assert_eq!(edit(&v)["curve"], pending["curve"]);
      } else {
        v.change(click("key-escape"));
        assert!(prior == picture(&v));
        assert_eq!(v.timeline(), before);
      }
    }
  }
  v.change(click("transition-curve"));
  assert_eq!(v.state["view"]["transition_curve"], false);
  v.change(click("transition-go-middle"));
  assert_eq!(v.state["window_active"], false);
  assert_eq!(v.state["window_visible"], false);
}

#[test]
#[cfg(feature = "visual-tests")]
#[ignore = "checks that a finished render leaves all three transition targets visible"]
fn transition_curve_keeps_its_controls_in_view_after_rendering() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  documents::migrate(&root);
  let mut v = open(&root);
  v.change(
    json!({"op":"view","media_pool":false,"inspector":true,"inspector_width":300,
    "curves":false,"video_height":90,"audio_height":36}),
  );
  v.change(json!({"op":"transition","action":"standard","alignment":"center","inspect":true}));
  v.change(click("transition-curve"));
  v.change(click("transition-go-start"));
  let controls = |v: &Viewer| {
    let frame = v.capture();
    image::imageops::crop_imm(&frame, frame.width() - 282, 165, 240, 155).to_image()
  };
  let before = controls(&v);
  v.change(json!({"op":"render","action":"frame","width":160,"output":"before.png"}));
  let deadline = Instant::now() + Duration::from_secs(20);
  loop {
    let info = v.call(json!({"op":"render","action":"status"}));
    if info["data"]["status"] == "completed" {
      break;
    }
    assert!(Instant::now() < deadline, "{info}");
    thread::sleep(Duration::from_millis(40));
  }
  assert!(
    before == controls(&v),
    "A render result moved the active controls"
  );
  v.change(click("transition-ease-in"));
  assert_eq!(edit(&v)["curve"], "ease_in");
  v.change(click("transition-go-end"));
  assert_eq!(v.state["tape_ms"], edit(&v)["end_ms"]);
  assert_eq!(v.state["window_visible"], false);
}

#[test]
#[ignore = "compares a saved blend and the working picture in a hidden project"]
fn transition_curve_comparison_reads_both_frozen_versions() {
  let (_dir, _root, mut v) = setup();
  let mut request = set("dissolve", 240);
  request["alignment"] = json!("center");
  v.change(request);
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"transition","action":"set_curve","curve":"ease_in","inspect":true}));
  v.change(json!({"op":"edit","action":"compare_timeline"}));
  v.change(json!({"op":"view","media_pool":false,"inspector":true,"inspector_section":"history"}));
  let frames =
    |v: &Viewer| v.call(json!({"op":"effects","action":"inspect"}))["data"]["comparison"].take();
  let pair = frames(&v);
  for side in ["a", "b"] {
    assert_eq!(pair[side]["tape_ms"], 320);
    assert_eq!(pair[side]["transition"]["kind"], "dissolve");
    assert_eq!(pair[side]["transition"]["duration_ms"], 240);
    assert_eq!(pair[side]["transition"]["progress"], 0.5);
  }
  assert_eq!(pair["a"]["transition"]["curve"], "linear");
  assert_eq!(pair["a"]["transition"]["video_progress"], 0.5);
  assert_eq!(pair["b"]["transition"]["curve"], "ease_in");
  assert_eq!(pair["b"]["transition"]["video_progress"], 0.25);
  v.change(
    json!({"op":"transition","action":"set_curve","target_sequence":"first",
    "from":"first-shot-id","to":"cutaway","curve":"ease_out"}),
  );
  assert_eq!(v.state["edit"]["comparison_outdated"], true);
  assert_eq!(frames(&v), pair);
  v.change(json!({"op":"seek","tape_ms":520}));
  let clear = frames(&v);
  for side in ["a", "b"] {
    assert_eq!(clear[side]["transition"], Value::Null);
  }
  v.change(json!({"op":"edit","action":"return"}));
  assert_eq!(edit(&v)["curve"], "ease_out");
}

#[test]
#[ignore = "uses an offscreen project and local media"]
fn preload_paused_jump_reuses_the_composited_entry_and_rejects_other_times() {
  let (_dir, _root, mut v) = setup();
  v.change(set("dissolve", 160));
  v.change(json!({"op":"seek","tape_ms":60}));
  let head = v.state["edit"]["history"]["head"].clone();
  let ready = until(&v, |s| s["preload"]["next_ready_ms"] == 240);
  assert_eq!(ready["settled"], true);
  assert_eq!(ready["playing"], false);
  assert_eq!(ready["revision"], v.state["revision"]);
  v.change(json!({"op":"transport","action":"next"}));
  assert_eq!(v.state["preload"]["used_picture"], true);
  assert_eq!(v.state["tape_ms"], 240);
  assert_eq!(v.state["shot_id"], "cutaway");
  until(&v, |s| s["preload"]["next_ready_ms"] == 760);
  v.change(json!({"op":"seek","tape_ms":840}));
  assert_eq!(v.state["preload"]["used_picture"], false);
  assert_eq!(v.state["tape_ms"], 840);
  assert_eq!(v.state["shot_id"], "second-shot-id");
  assert_eq!(v.state["edit"]["history"]["head"], head);
  v.change(json!({"op":"seek","tape_ms":0}));
  v.call(json!({"op":"transport","action":"play"}));
  let end = until(&v, |s| s["tape_ms"] == 1200 && s["playing"] == false);
  let meter = &end["playback_stats"];
  assert_eq!(meter["target_fps"], 30);
  assert_eq!(
    meter["presented"].as_u64().unwrap() + meter["skipped"].as_u64().unwrap(),
    36
  );
  assert!(meter["presented"].as_u64().unwrap() > 0);
  let stats = &end["preload"];
  assert_eq!(stats["started"], 2);
  assert_eq!(
    stats["hits"].as_u64().unwrap() + stats["late"].as_u64().unwrap(),
    2
  );
  let paused = v.call(json!({"op":"state"}));
  assert_eq!(paused["state"]["playback_stats"], *meter);
  v.wait_for(paused["state"]["revision"].as_u64().unwrap());
  v.change(json!({"op":"seek","tape_ms":240}));
  assert!(v.state["playback_stats"].is_null());
}
