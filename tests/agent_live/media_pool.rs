use super::*;

fn setup() -> (tempfile::TempDir, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  fs::copy(
    root.join("media/sample.mp4"),
    root.join("media/untouched.MOV"),
  )
  .unwrap();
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
