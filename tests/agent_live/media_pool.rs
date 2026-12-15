use super::*;
#[path = "media_pool/source_viewer.rs"]
mod source_viewer;

fn setup() -> (tempfile::TempDir, Viewer) {
  setup_with(|_| {})
}

fn setup_with(prepare: impl FnOnce(&Path)) -> (tempfile::TempDir, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  fs::copy(
    root.join("media/sample.mp4"),
    root.join("media/untouched.MOV"),
  )
  .unwrap();
  prepare(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"seek","tape_ms":120}));
  (dir, v)
}

fn shot(id: &str, time: u64) -> Value {
  json!({"op":"media_pool","action":"skim","shot_id":id,"tape_ms":time})
}

fn clip(id: &str, time: u64) -> Value {
  json!({"op":"media_pool","action":"skim","clip_id":id,"source_ms":time})
}

fn recording() -> Value {
  json!({"op":"media_pool","action":"skim","source_file":"untouched.MOV","source_ms":2040})
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "uses real secondary clicks on offscreen V1 cells"]
fn shot_context_menu_keeps_the_playhead_and_does_not_forward_clicks() {
  let (_dir, mut v) = setup();
  v.change(json!({"op":"view","zoom":"fit","library_mode":"list","library_query":"first"}));
  let before = v.timeline();
  let right = |id: &str| json!({"op":"media_pool","action":"test_menu","shot_id":id});
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  let menu = |id: &str| json!({"op":"media_pool","action":"menu","shot_id":id});
  v.reject(menu("missing"));
  v.change(right("cutaway"));
  assert_eq!(v.state["view"]["source_menu"]["shot_id"], "cutaway");
  assert_eq!(v.state["shot_id"], "first-shot-id");
  v.change(click("find-pool-clip"));
  assert!(v.state["view"]["source_menu"].is_null());
  assert_eq!(v.state["view"]["library_reveal"]["clip_id"], "intro");
  assert_eq!(v.state["tape_ms"], 120);
  v.change(click("pool-back"));
  for thumbnails in ["filmstrip", "head_tail", "none"] {
    v.change(json!({"op":"view","timeline_thumbnails":thumbnails}));
    v.change(right("second-shot-id"));
    assert_eq!(v.state["view"]["source_menu"]["shot_id"], "second-shot-id");
    v.change(click("find-pool-recording"));
    assert_eq!(v.state["view"]["library_reveal"]["clip_id"], "middle");
    assert_eq!(v.state["view"]["library_scope"], "files");
    v.change(click("pool-back"));
    assert_eq!(v.state["view"]["library_query"], "first");
  }
  v.change(right("first-shot-id"));
  v.change(click("key-escape"));
  assert!(v.state["view"]["source_menu"].is_null());
  v.change(right("cutaway"));
  v.change(click("key-up"));
  assert_eq!(v.state["view"]["source_menu"]["highlighted"], "files");
  v.change(click("key-down"));
  assert_eq!(v.state["view"]["source_menu"]["highlighted"], "clips");
  v.change(click("key-enter"));
  assert_eq!(v.state["view"]["library_reveal"]["clip_id"], "intro");
  v.change(click("pool-back"));
  v.change(menu("cutaway"));
  v.change(json!({"op":"media_pool","action":"menu"}));
  assert!(v.state["view"]["source_menu"].is_null());
  v.change(right("second-shot-id"));
  // A click outside should dismiss the menu without opening the source.
  v.change(click("studio-readout"));
  assert!(v.state["view"]["source_menu"].is_null());
  assert!(v.state["view"]["library_reveal"].is_null());
  let dismiss_on_v1 =
    json!({"op":"media_pool","action":"test_menu","shot_id":"second-shot-id","dismiss":true});
  v.reject(dismiss_on_v1.clone());
  v.change(right("first-shot-id"));
  v.change(dismiss_on_v1);
  assert!(v.state["view"]["source_menu"].is_null());
  assert_eq!(v.state["shot_id"], "first-shot-id");
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.timeline(), before);
  v.change(menu("cutaway"));
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  assert!(v.state["view"]["source_menu"].is_null());
}

#[test]
#[ignore = "locates a source without changing the active sequence"]
fn a_lookup_can_visit_both_libraries_and_return_to_the_previous_results() {
  let (_dir, mut v) = setup();
  let find = json!({"op":"media_pool","action":"reveal"});
  let back = json!({"op":"media_pool","action":"back"});
  v.reject(back.clone());
  v.reject(json!({"op":"media_pool","action":"reveal","shot_id":"unknown"}));
  v.reject(json!({"op":"media_pool","action":"reveal","destination":"bad"}));
  v.reject(json!({"op":"media_pool","action":"reveal","if_timeline":"obsolete"}));
  let initial = v.timeline();
  for mode in ["grid", "list", "index"] {
    v.change(
      json!({"op":"view","library_mode":mode, "library_scope":"files",
      "library_query":"untouched","media_pool":mode!="index"}),
    );
    if mode == "index" {
      v.change(json!({"op":"view","index_filter":"transitions"}));
    }
    let before = v.state.clone();
    v.change(find.clone());
    let view = &v.state["view"];
    assert_eq!(view["library_scope"], "all");
    assert_eq!(view["library_query"], "");
    assert_eq!(view["library_source_file"], "sample.mp4");
    assert_eq!(
      view["library_reveal"],
      json!({"clip_id":"middle","source_file":"sample.mp4","row":2})
    );
    assert_eq!(view["visible_panels"]["media_pool"], true);
    assert_eq!(
      v.call(json!({"op":"clips","pool":true}))["data"]["total"],
      3
    );
    v.change(json!({"op":"media_pool","action":"reveal","shot_id":"cutaway"}));
    assert_eq!(v.state["view"]["library_reveal"]["clip_id"], "intro");
    assert_eq!(v.state["view"]["library_reveal"]["row"], 1);
    v.change(json!({"op":"view","library_query":"outro"}));
    assert!(v.state["view"]["library_reveal"]["row"].is_null());
    v.change(
      json!({"op":"media_pool","action":"reveal","shot_id":"second-shot-id","destination":"files"}),
    );
    let view = &v.state["view"];
    assert_eq!(view["library_scope"], "files");
    assert!(view["library_source_file"].is_null());
    assert_eq!(view["library_reveal"]["row"], 1);
    assert_eq!(
      v.call(json!({"op":"files","action":"list","pool":true}))["data"]["total"],
      2
    );
    assert_eq!(v.state["tape_ms"], 120);
    assert_eq!(v.state["shot_id"], "first-shot-id");
    v.change(back.clone());
    for field in [
      "library_scope",
      "library_mode",
      "library_query",
      "library_source_file",
      "library_rows",
      "visible_panels",
      "index_filter",
      "viewport",
      "library_reveal",
    ] {
      assert_eq!(
        v.state["view"][field], before["view"][field],
        "{field} {mode}"
      );
    }
    assert_eq!(v.timeline(), initial);
    v.reject(back.clone());
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "exercises the source clocks, Back and the find shortcut in a hidden window"]
fn source_clock_and_overlap_inputs_find_clips_without_locking_the_monitor() {
  let (_dir, mut v) = setup();
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  v.change(json!({"op":"view","media_pool":false,"library_query":"cutaway"}));
  v.change(click("studio-readout"));
  assert_eq!(v.state["view"]["library_reveal"]["clip_id"], "middle");
  v.change(click("pool-destination"));
  assert_eq!(v.state["view"]["library_scope"], "files");
  v.change(click("pool-destination"));
  assert_eq!(v.state["view"]["library_scope"], "all");
  v.change(click("pool-back"));
  assert_eq!(v.state["view"]["library_query"], "cutaway");
  assert_eq!(v.state["view"]["visible_panels"]["media_pool"], false);
  v.change(click("shift-studio-readout"));
  assert_eq!(v.state["view"]["library_scope"], "files");
  v.change(json!({"op":"files","action":"test_click","button":"pool_clips","row":1}));
  assert_eq!(v.state["view"]["library_scope"], "all");
  assert_eq!(v.state["view"]["library_reveal"]["clip_id"], "middle");
  v.change(click("key-escape"));
  assert!(v.state["view"]["library_reveal"].is_null());
  v.change(click("key-find-source"));
  assert_eq!(v.state["view"]["library_reveal"]["clip_id"], "middle");
  v.change(click("key-escape"));
  v.change(
    json!({"op":"transition","action":"set","from":"first-shot-id",
    "to":"cutaway","kind":"dissolve","duration_ms":80}),
  );
  v.change(json!({"op":"seek","tape_ms":260}));
  let before = v.state.clone();
  for (button, clip) in [("shift-studio-b", "intro"), ("shift-studio-a", "middle")] {
    v.change(click(button));
    assert_eq!(v.state["view"]["library_reveal"]["clip_id"], clip);
    for field in ["tape_ms", "shot_id", "source_ms", "effects"] {
      assert_eq!(v.state[field], before[field], "{field}");
    }
  }
  v.change(click("pool-back"));
  v.change(click("studio-b"));
  v.change(click("key-find-source"));
  assert_eq!(v.state["view"]["library_reveal"]["clip_id"], "intro");
  assert_eq!(v.state["effects"]["view"], "source_incoming");
  assert_eq!(v.state["tape_ms"], 260);
}

#[test]
#[ignore = "samples a second media source in a paused offscreen sequence"]
fn previews_do_not_replace_the_edit_or_reassign_the_inspector() {
  let (_dir, mut v) = setup();
  v.change(json!({"op":"view","media_pool":false,"viewer_zoom":2.0,"inspector_section":"camera"}));
  let before = v.state.clone();
  let cursor = v.watch_cursor();
  let open = json!({"op":"media_pool","action":"open_skim"});
  v.reject(open.clone());
  v.reject(shot("cutaway", 319));
  v.reject(shot("first-shot-id", 320));
  v.reject(shot("missing", 0));
  v.reject(clip("middle", 2000));
  v.reject(clip("unknown", 0));
  v.reject(json!({"op":"media_pool","action":"skim","shot_id":"cutaway","source_ms":200}));
  v.reject(json!({"op":"media_pool","action":"skim","source_file":"missing","source_ms":200}));
  v.reject(json!({"op":"media_pool","action":"skim","source_file":"sample.mp4","clip_id":"intro","source_ms":200}));
  for (request, scope, source) in [
    (recording(), "files", 2040),
    (clip("outro", 2640), "all", 2640),
    (shot("second-shot-id", 1000), "in_cut", 1520),
  ] {
    v.change(request);
    let preview = &v.state["pool_skim"];
    assert_eq!(preview["scope"], scope, "{preview}");
    assert_eq!(preview["source_ms"], source);
    assert_eq!(preview["ready"], true);
    assert_eq!(preview["in_viewer"], true);
    assert_eq!(preview["pinned"], true);
    assert_eq!(preview["pending"], false);
    assert_eq!(preview["error"], false);
    assert!(v.state["files"]["skim"].is_null());
    assert!(v.state["tape_skim"].is_null());
    assert!(v.state["view"]["viewer_region"].is_null());
    for field in [
      "viewport",
      "media_pool",
      "viewer_zoom",
      "inspector_section",
      "library_scope",
    ] {
      assert_eq!(v.state["view"][field], before["view"][field], "{field}");
    }
    for field in [
      "tape_ms",
      "clip_id",
      "source_ms",
      "shot_id",
      "sequence_id",
      "range",
      "edit",
    ] {
      assert_eq!(v.state[field], before[field], "{field}");
    }
    let after = v.watch_cursor();
    assert_ne!(cursor["playback"], after["playback"]);
    assert_eq!(cursor["timeline"], after["timeline"]);
  }
  assert_eq!(v.state["pool_skim"]["shot_id"], "second-shot-id");
  assert_eq!(v.state["pool_skim"]["clip_id"], "middle");
  v.change(json!({"op":"media_pool","action":"skim"}));
  assert!(v.state["pool_skim"].is_null());
  assert_eq!(v.watch_cursor()["playback"], cursor["playback"]);
  assert_eq!(
    v.state["view"]["viewer_region"],
    before["view"]["viewer_region"]
  );
  v.change(recording());
  v.change(json!({"op":"view","skim":false}));
  assert!(v.state["pool_skim"].is_null());
  v.reject(recording());
  v.change(json!({"op":"view","skim":true}));
  v.change(clip("middle", 1200));
  v.change(json!({"op":"seek","tape_ms":520}));
  assert!(v.state["pool_skim"].is_null());
  v.change(clip("outro", 2800));
  v.change(open.clone());
  assert!(v.state["sequence_id"].is_null());
  assert!(v.state["pool_skim"].is_null());
  assert_eq!(v.state["clip_id"], "outro");
  assert_eq!(v.state["source_ms"], 2800);
  v.reject(recording());
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(v.state["tape_ms"], 520);
  v.change(recording());
  v.change(open);
  assert_eq!(v.state["files"]["source_file"], "untouched.MOV");
  assert_eq!(v.state["source_ms"], 2040);
  assert!(v.state["pool_skim"].is_null());
}

#[test]
#[ignore = "checks repeated clips, freezes and dissolves against the offscreen monitor"]
fn shot_preview_uses_the_placements_clock_and_its_own_overlap_input() {
  let (_dir, mut v) = setup();
  v.change(
    json!({"op":"speed","action":"set_curve","shot_id":"first-shot-id",
    "speed":{"rate":2,"keyframes":[{"source_ms":1160,"hold_ms":160}]}}),
  );
  v.change(
    json!({"op":"transition","action":"set","from":"first-shot-id",
    "to":"cutaway","kind":"dissolve","duration_ms":80}),
  );
  // The retime followed the source frame. Park on the new output clock.
  v.change(json!({"op":"seek","tape_ms":120}));
  let open = json!({"op":"media_pool","action":"open_skim"});
  for (time, expected) in [(40, 1080), (120, 1160), (200, 1160), (280, 1240)] {
    v.change(shot("first-shot-id", time));
    let p = &v.state["pool_skim"];
    assert_eq!(p["source_ms"], expected, "{p}");
    assert_eq!(p["displayed_tape_ms"], time);
    assert_eq!(v.state["tape_ms"], 120);
    if time == 200 {
      v.change(open.clone());
      assert_eq!(v.state["tape_ms"], 200);
      assert_eq!(v.state["source_ms"], 1160);
      v.change(json!({"op":"seek","tape_ms":120}));
    }
  }
  v.change(shot("cutaway", 260));
  assert_eq!(v.state["pool_skim"]["source_ms"], 220);
  v.change(open);
  assert_eq!(v.state["tape_ms"], 260);
  assert_eq!(v.state["shot_id"], "cutaway");
  assert_eq!(v.state["effects"]["view"], "source_incoming");
  assert!(v.state["pool_skim"].is_null());
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "moves a pointer across actual GPUI pool thumbnails in a hidden window"]
fn sequence_thumbnails_skim_and_restore_in_both_layouts() {
  let (_dir, mut v) = setup();
  let pointer =
    |anchor: f32| json!({"op":"media_pool","action":"test_pointer","row":1,"anchor":anchor});
  let leave = json!({"op":"media_pool","action":"test_pointer","row":1});
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  v.change(
    json!({"op":"view","media_pool":true,"media_pool_width":304,"library_mode":"grid","skim":true}),
  );
  for mode in ["grid", "list"] {
    for (scope, query, expected) in [
      ("files", "untouched", 1500),
      ("all", "outro", 2500),
      ("in_cut", "second-shot", 1660),
    ] {
      v.change(
        json!({"op":"view","library_mode":mode,"library_scope":scope,"library_query":query}),
      );
      v.call(json!({"op":"window_frame"}));
      v.change(pointer(0.5));
      let p = &v.state["pool_skim"];
      assert_eq!(p["scope"], scope, "{mode} {scope} {p}");
      assert_eq!(p["in_viewer"], true);
      assert_eq!(p["source_ms"], expected);
      assert_eq!(p["pinned"], false);
      assert_eq!(v.state["tape_ms"], 120);
      v.change(pointer(0.8));
      assert!(v.state["pool_skim"]["source_ms"].as_u64().unwrap() > expected);
      v.change(leave.clone());
      assert!(v.state["pool_skim"].is_null(), "{mode} {scope}");
      assert_eq!(v.state["tape_ms"], 120);
    }
  }
  v.change(click("key-s"));
  assert_eq!(v.state["view"]["skim"], false);
  v.change(pointer(0.5));
  assert!(v.state["pool_skim"].is_null());
  v.change(click("pool-skim"));
  assert_eq!(v.state["view"]["skim"], true);
  v.change(recording());
  v.change(pointer(0.5));
  assert_eq!(v.state["pool_skim"]["scope"], "files");
  v.change(leave);
  assert_eq!(v.state["pool_skim"]["pinned"], true);
  v.change(click("key-escape"));
  assert!(v.state["pool_skim"].is_null());
  assert_eq!(v.state["view"]["library_query"], "second-shot");
  v.change(json!({"op":"media_pool","action":"test_pointer","row":1,"anchor":0.5,"open":true}));
  assert_eq!(v.state["tape_ms"], 1140);
  assert_eq!(v.state["shot_id"], "second-shot-id");
  v.change(clip("outro", 2320));
  v.change(click("end-pool-skim"));
  assert!(v.state["pool_skim"].is_null());
  assert_eq!(v.state["tape_ms"], 1140);
  v.change(clip("outro", 2320));
  v.change(click("open-pool-skim"));
  assert_eq!(v.state["clip_id"], "outro");
  assert_eq!(v.state["source_ms"], 2320);
}
