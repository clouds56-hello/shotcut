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
