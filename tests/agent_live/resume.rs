use super::*;

#[path = "resume/assets.rs"]
mod assets;
#[path = "resume/observer.rs"]
mod observer;
#[path = "resume/playback.rs"]
mod playback;
#[path = "resume/revision_comparison.rs"]
mod revision_comparison;

const ARGS: &[&str] = &["--project", "workspace/project.cutproj", "--resume"];

fn fixture() -> (tempfile::TempDir, PathBuf) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  let manifest = root.join("project.json");
  let mut doc: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
  doc["default_sequence_id"] = json!("first");
  fs::write(manifest, doc.to_string()).unwrap();
  documents::migrate(&root);
  (dir, root)
}

fn snapshot(v: &Viewer) -> Value {
  let r = v.call(json!({"op":"session"}));
  assert_eq!(r["state"]["revision"], v.state["revision"]);
  r["data"].clone()
}

fn close(v: Viewer, root: &Path) {
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
}

fn reopen(v: Viewer, root: &Path, session: &Value, args: &[&str]) -> Viewer {
  close(v, root);
  // Offscreen instances must never write a session. Feed a snapshot to
  // the real startup path exactly as the writer would after a close.
  let path = root.join("clips/.clip-review/session.json");
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  let bytes = serde_json::to_vec_pretty(session).unwrap();
  fs::write(&path, &bytes).unwrap();
  let v = Viewer::launch_with(root, args);
  assert_eq!(fs::read(path).unwrap(), bytes);
  v
}

fn sequence(id: &str) -> Value {
  json!({"op":"project","action":"open","sequence_id":id})
}

fn monitor(mode: &str) -> Value {
  json!({"op":"effects","action":"view","view":mode})
}

fn documents(root: &Path) -> Vec<Vec<u8>> {
  ["project.cutproj", "first.cut", "second.cut"]
    .map(|file| fs::read(root.join("workspace").join(file)).unwrap())
    .into()
}

#[test]
#[ignore = "restores timeline preferences without altering a sequence"]
fn timeline_preferences_survive_a_reopen_and_default_on_in_older_sessions() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  let before = documents(&root);
  assert_eq!(v.state["view"]["timeline_reuse"], true);
  assert_eq!(v.state["view"]["snapping"], true);
  v.change(json!({"op":"view","timeline_reuse":false,"snapping":false}));
  v.change(sequence("second"));
  assert_eq!(v.state["view"]["snapping"], false);
  assert_eq!(v.state["view"]["timeline_reuse"], false);
  let mut saved = snapshot(&v);
  let v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["view"]["timeline_reuse"], false);
  assert_eq!(v.state["view"]["snapping"], false);
  assert_eq!(
    saved["layout"]
      .as_object_mut()
      .unwrap()
      .remove("disable_snapping"),
    Some(json!(true))
  );
  assert_eq!(
    saved["layout"]["tracks"]
      .as_object_mut()
      .unwrap()
      .remove("hide_reuse"),
    Some(json!(true))
  );
  let v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["view"]["timeline_reuse"], true);
  assert_eq!(v.state["view"]["snapping"], true);
  assert_eq!(documents(&root), before);
}

#[test]
#[ignore = "parks independent viewer modes and checks the restored frames in native viewers"]
fn monitor_follows_the_timeline_without_changing_the_working_edit() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  assert_eq!(
    v.call(json!({"op":"capabilities"}))["data"]["sequence_monitors"],
    true
  );
  let before = documents(&root);
  v.change(json!({"op":"seek","tape_ms":1040}));
  v.change(monitor("framing_follow"));
  v.change(json!({"op":"effects","action":"hold","down":true}));
  assert_eq!(v.state["effects"]["view"], "source_follow");
  assert_eq!(
    snapshot(&v)["workspace"]["monitors"]["first"],
    "framing_follow"
  );
  v.change(sequence("second"));
  assert_eq!(v.state["effects"]["view"], "program");
  assert_eq!(v.state["effects"]["holding"], false);
  v.change(monitor("source_follow"));
  v.change(json!({"op":"seek","tape_ms":180}));
  v.change(sequence("first"));
  assert_eq!(v.state["effects"]["view"], "framing_follow");
  assert_eq!(v.state["tape_ms"], 1040);
  assert_eq!(v.state["source_ms"], 1560);
  let cursor = v.watch_cursor();
  let target =
    json!({"op":"effects","action":"view","view":"source_incoming","target_sequence":"second"});
  for (field, value) in [
    ("details", json!(true)),
    ("dry_run", json!(true)),
    ("if_timeline", json!("stale")),
  ] {
    let mut invalid = target.clone();
    invalid[field] = value;
    v.reject(invalid);
  }
  assert_eq!(cursor["effects"], v.watch_cursor()["effects"]);
  let applied = v.change(target);
  assert_eq!(applied["background"], true);
  assert_eq!(applied["view"], "source_incoming");
  let after = v.watch_cursor();
  assert_ne!(cursor["effects"], after["effects"]);
  assert_eq!(cursor["timeline"], after["timeline"]);
  assert_eq!(cursor["playback"], after["playback"]);
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["tape_ms"], 1040);
  assert_eq!(v.state["effects"]["view"], "framing_follow");
  assert_eq!(v.state["edit"]["draft_sequences"], json!([]));
  let parked = v.call(json!({"op":"effects","action":"list","target_sequence":"second"}));
  assert_eq!(parked["data"]["view"], "source_incoming");
  let saved = snapshot(&v);
  assert_eq!(
    saved["workspace"]["monitors"],
    json!({"first":"framing_follow","second":"source_incoming"})
  );
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["effects"]["view"], "framing_follow");
  assert_eq!(v.state["effects"]["holding"], false);
  assert_eq!(v.state["source_ms"], 1560);
  let list = v.call(json!({"op":"project","action":"list"}));
  assert_eq!(list["data"]["sequences"][1]["open"], false);
  assert_eq!(list["data"]["sequences"][1]["monitor"], "source_incoming");
  v.change(sequence("second"));
  assert_eq!(v.state["tape_ms"], 180);
  assert_eq!(v.state["effects"]["view"], "source_incoming");
  v.change(json!({"op":"project","action":"reload"}));
  assert_eq!(v.state["effects"]["view"], "source_incoming");
  v.change(sequence("first"));
  assert_eq!(v.state["effects"]["view"], "framing_follow");
  let mut legacy = saved;
  let workspace = legacy["workspace"].as_object_mut().unwrap();
  workspace.remove("monitors");
  workspace.remove("clip_monitor");
  let v = reopen(v, &root, &legacy, ARGS);
  assert_eq!(v.state["effects"]["view"], "program");
  assert_eq!(v.state["tape_ms"], 1040);
  assert!(documents(&root) == before);
}

#[test]
#[ignore = "checks a saved incoming dissolve frame and a separate clip framing guide"]
fn locked_input_and_clip_monitor_survive_files_and_match_frame() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(
    json!({"op":"transition","action":"set","from":"first-shot-id","to":"cutaway",
    "kind":"dissolve","duration_ms":160}),
  );
  v.change(json!({"op":"seek","tape_ms":200}));
  v.change(monitor("framing_incoming"));
  assert_eq!(v.state["shot_id"], "cutaway");
  assert_eq!(v.state["source_ms"], 240);
  v.change(json!({"op":"project","action":"library"}));
  assert_eq!(v.state["effects"]["view"], "program");
  v.change(json!({"op":"seek","clip_id":"intro","source_ms":240}));
  v.change(monitor("framing"));
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":2100}));
  let saved = snapshot(&v);
  assert_eq!(saved["workspace"]["clip_monitor"], "framing");
  let mut v = reopen(v, &root, &saved, ARGS);
  v.change(sequence("first"));
  assert_eq!(v.state["effects"]["view"], "framing_incoming");
  assert_eq!(v.state["effects"]["input"], "incoming");
  assert_eq!(v.state["shot_id"], "cutaway");
  assert_eq!(v.state["source_ms"], 240);
  v.change(json!({"op":"project","action":"library"}));
  assert_eq!(v.state["effects"]["view"], "framing");
  assert_eq!(v.state["source_ms"], 240);
  v.change(json!({"op":"project","action":"match_frame","sequence_id":"first","clip_id":"intro","shot_id":"cutaway"}));
  assert_eq!(v.state["effects"]["view"], "source_incoming");
  assert_eq!(v.state["source_ms"], 240);
  v.change(json!({"op":"project","action":"library"}));
  assert_eq!(v.state["effects"]["view"], "framing");
  let saved = snapshot(&v);
  let v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["effects"]["view"], "framing");
  assert_eq!(v.state["effects"]["monitor"], true);
  assert_eq!(v.state["source_ms"], 240);
}

#[test]
#[ignore = "reopens a marked source alongside another shot and rejects a replacement file"]
fn source_viewer_restores_its_frame_and_marks_with_the_working_timeline() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(json!({"op":"seek","tape_ms":560}));
  v.change(json!({"op":"source_viewer","action":"load","clip_id":"outro","source_ms":2200}));
  v.change(json!({"op":"source_viewer","action":"in"}));
  v.change(json!({"op":"source_viewer","action":"seek","source_ms":2680}));
  v.change(json!({"op":"source_viewer","action":"out"}));
  v.change(json!({"op":"source_viewer","action":"mute","muted":true}));
  v.change(json!({"op":"source_viewer","action":"focus","viewer":"source"}));
  let original = v.state["source_viewer"].clone();
  let saved = snapshot(&v);
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["tape_ms"], 560);
  assert_eq!(v.state["source_viewer"], original);
  v.change(json!({"op":"source_viewer","action":"hide"}));
  let saved = snapshot(&v);
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["source_viewer"]["visible"], false);
  assert!(v.state["source_viewer"]["focus"].is_null());
  v.change(json!({"op":"source_viewer","action":"show"}));
  assert_eq!(v.state["source_viewer"], original);
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  let mut stale = snapshot(&v);
  stale["workspace"]["source_viewer"]
    .as_object_mut()
    .unwrap()
    .remove("focus");
  let v = reopen(v, &root, &stale, ARGS);
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  assert_eq!(v.state["source_viewer"]["range"], original["range"]);
  stale["workspace"]["source_viewer"]["source_file"] = json!("missing.mov");
  let v = reopen(v, &root, &stale, ARGS);
  assert_eq!(v.state["tape_ms"], 560);
  assert!(v.state["source_viewer"].is_null());
}

#[test]
#[ignore = "compares a timeline at the playhead, restores the working tab and resumes its comparison"]
fn timeline_comparison_preserves_position_and_never_uses_another_sequences_save() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  let quick = json!({"op":"edit","action":"compare_timeline"});
  let save = json!({"op":"edit","action":"save"});
  v.reject(quick.clone());
  v.change(save.clone());
  v.change(sequence("second"));
  v.change(save.clone());
  v.change(sequence("first"));
  v.reject(quick.clone());
  v.reject(json!({"op":"edit","action":"compare_timeline","reference":2}));
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  v.change(save);
  v.change(json!({"op":"seek","tape_ms":800}));
  v.change(monitor("framing_follow"));
  v.change(json!({"op":"timeline_marks","action":"shot"}));
  let marked = v.state["timeline_marks"].clone();
  let before = documents(&root);
  let history = v.state["edit"]["history"].clone();
  assert_eq!(v.state["edit"]["timeline_reference"], 1);
  assert_eq!(v.state["edit"]["current_version"], 3);
  v.reject(json!({"op":"edit","action":"compare_timeline","reference":3}));
  v.reject(json!({"op":"edit","action":"compare_timeline","if_timeline":"stale"}));
  v.change(quick.clone());
  let pair = &v.state["edit"]["comparison"];
  assert_eq!(pair["a"], 1);
  assert_eq!(pair["b"], 3);
  assert_eq!(pair["timeline"]["sequence_id"], "first");
  assert_eq!(pair["side"], "b");
  assert_eq!(pair["matching"], "source");
  assert_eq!(pair["layout"], "split");
  assert_eq!(v.state["effects"]["view"], "program");
  assert_eq!(v.state["version_view"]["a"]["tape_ms"], 1000);
  assert_eq!(v.state["version_view"]["b"]["tape_ms"], 800);
  for side in ["a", "b"] {
    assert_eq!(v.state["version_view"][side]["ready"], true);
    assert_eq!(v.state["version_view"][side]["source_ms"], 1520);
  }
  v.change(json!({"op":"seek","tape_ms":500}));
  let inspect = json!({"op":"effects","action":"inspect"});
  let readout = &v.call(inspect.clone())["data"]["comparison"];
  assert_eq!(readout["a"]["duration_ms"], 600);
  assert_eq!(readout["b"]["duration_ms"], 400);
  for side in ["a", "b"] {
    let frame = &v.state["version_view"][side];
    assert_eq!(readout[side]["shot_id"], "cutaway");
    assert_eq!(readout[side]["tape_ms"], frame["tape_ms"]);
    assert_eq!(readout[side]["source_ms"], frame["source_ms"]);
    assert_eq!(readout[side]["camera"]["zoom"], 1.0);
    assert_eq!(readout[side]["rate"], 1.0);
  }
  v.change(json!({"op":"edit","action":"switch","side":"a"}));
  v.change(json!({"op":"seek","tape_ms":370}));
  assert_eq!(v.state["version_view"]["b"]["status"], "trimmed");
  let missing = &v.call(inspect.clone())["data"]["comparison"];
  assert_eq!(missing["a"]["shot_id"], "cutaway");
  assert!(missing["b"].is_null());
  v.change(json!({"op":"edit","action":"return"}));
  assert!(v.call(inspect)["data"]["comparison"].is_null());
  assert_eq!(v.state["timeline_marks"], marked);
  assert_eq!(v.state["tape_ms"], 800);
  assert_eq!(v.state["effects"]["view"], "framing_follow");
  assert_eq!(v.state["edit"]["history"], history);
  v.change(quick);
  v.change(json!({"op":"edit","action":"switch","side":"a","layout":"wipe"}));
  v.change(json!({"op":"seek","tape_ms":1120}));
  let expected = v.state["version_view"].clone();
  let saved = snapshot(&v);
  assert_eq!(saved["workspace"]["positions_ms"]["first"], 800);
  assert_eq!(saved["workspace"]["comparison"]["tape_ms"], 1120);
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["version_view"], expected);
  v.change(json!({"op":"edit","action":"edit_active"}));
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["tape_ms"], 920);
  assert_eq!(v.state["effects"]["view"], "framing_follow");
  assert_eq!(v.state["edit"]["history"], history);
  assert!(documents(&root) == before);
}

#[test]
#[ignore = "compares legacy working shots without a document revision ID"]
fn timeline_comparison_detects_legacy_edits_on_a_parked_tab() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  v.change(sequence("first"));
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  v.change(json!({"op":"seek","tape_ms":800}));
  v.change(json!({"op":"edit","action":"compare_timeline","reference":1}));
  v.change(json!({"op":"edit","action":"switch","side":"a"}));
  assert_eq!(v.state["edit"]["comparison_outdated"], false);
  assert!(v.state["edit"]["comparison"]["timeline"]["revision"].is_null());
  let pictures = v.state["version_view"].clone();
  v.change(json!({"op":"trim","target_sequence":"first",
    "shots":[{"shot_id":"cutaway","start_ms":420}]}));
  assert_eq!(v.state["edit"]["comparison_outdated"], true);
  assert_eq!(v.state["version_view"], pictures);
  v.reject(json!({"op":"edit","action":"edit_active"}));
  v.change(json!({"op":"edit","action":"return"}));
  assert_eq!(v.timeline()["shots"][1]["start_ms"], 420);
  assert_eq!(v.state["source_ms"], 1520);
}

#[test]
#[ignore = "checks a frozen comparison while the agent updates the underlying timeline"]
fn timeline_comparison_keeps_background_changes_and_notes_on_the_right_revision() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  v.change(json!({"op":"seek","tape_ms":800}));
  assert_eq!(v.state["edit"]["timeline_reference"], 1);
  let before = documents(&root);
  v.change(json!({"op":"edit","action":"compare_timeline"}));
  let comparison = &v.state["edit"]["comparison"];
  assert_eq!(comparison["a"], 1);
  assert_eq!(comparison["b"], Value::Null);
  assert_eq!(comparison["timeline"]["revision"], 3);
  assert_eq!(v.state["edit"]["versions"], json!([1]));
  assert_eq!(v.state["edit"]["comparison_outdated"], false);
  let pair = v.state["version_view"].clone();
  let frozen = v.timeline();
  v.reject(json!({"op":"edit","action":"discard"}));
  v.reject(json!({"op":"edit","action":"save"}));
  let saved = snapshot(&v);
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["version_view"], pair);
  assert!(documents(&root) == before);
  let cursor = v.watch_cursor();
  v.change(
    json!({"op":"trim","target_sequence":"first","if_revision":3,
    "shots":[{"shot_id":"second-shot-id","start_ms":1480}]}),
  );
  assert_ne!(v.watch_cursor()["edit"], cursor["edit"]);
  assert_eq!(v.state["edit"]["comparison_outdated"], true);
  assert_eq!(v.state["edit"]["history"]["head"], 4);
  assert_eq!(v.state["version_view"], pair);
  assert_eq!(v.timeline(), frozen);
  v.reject(json!({"op":"edit","action":"edit_active"}));
  v.change(json!({"op":"notes","action":"add","text":"Check this comparison frame"}));
  let log = v.call(json!({"op":"history","action":"list","sequence_id":"first"}));
  assert_eq!(log["data"]["annotations"][0]["revision"], 3);
  let origin = v.call(json!({"op":"notes","action":"list"}))["data"][0].take();
  assert_eq!(origin["original_revision"], 3);
  assert_eq!(origin["original_actor"], "agent");
  v.reject(json!({"op":"notes","action":"original","id":origin["id"]}));
  assert_eq!(log["data"]["revisions"][3]["actor"], "agent");
  assert_eq!(snapshot(&v)["workspace"]["page"], "sequence");
  v.change(json!({"op":"edit","action":"return"}));
  assert_eq!(v.state["view"]["page"], "sequence");
  assert_eq!(v.state["edit"]["history"]["head"], 4);
  assert_eq!(v.state["source_ms"], 1520);
  assert_eq!(v.state["edit"]["can_undo"], true);
  assert_eq!(v.timeline()["shots"][2]["start_ms"], 1480);
  v.change(json!({"op":"notes","action":"original","id":origin["id"]}));
  assert_eq!(v.state["edit"]["preview_revision"], 3);
  assert_eq!(v.state["tape_ms"], origin["original_timeline_ms"]);
  v.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  assert_eq!(v.state["source_ms"], 1520);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline()["shots"], frozen["shots"]);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "clicks measured timeline and revision buttons and dispatches local comparison keys"]
fn timeline_comparison_buttons_and_keys_return_to_the_selected_edit() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  v.change(json!({"op":"seek","tape_ms":750}));
  v.change(json!({"op":"view","inspector":true,"inspector_section":"history"}));
  let before = documents(&root);
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  for (start, end) in [
    ("compare-timeline", "key-escape"),
    ("compare-revision", "back-to-review"),
    ("key-compare-timeline", "key-compare-timeline"),
  ] {
    v.change(click(start));
    assert_eq!(v.state["edit"]["mode"], "compare", "{start}");
    assert_eq!(v.state["version_view"]["a"]["tape_ms"], 950);
    assert_eq!(v.state["version_view"]["b"]["tape_ms"], 750);
    v.change(click("inspect-overview"));
    v.change(click("inspect-changes"));
    assert_eq!(v.state["view"]["inspector_section"], "history");
    v.change(json!({"op":"seek","tape_ms":420}));
    v.change(click(end));
    assert_eq!(v.state["view"]["page"], "sequence", "{end}");
    assert_eq!(v.state["tape_ms"], 750);
    assert_eq!(v.state["edit"]["can_undo"], true);
    assert!(v.state["edit"]["preview_revision"].is_null());
  }
  v.change(click("key-compare-timeline"));
  v.change(json!({"op":"seek","tape_ms":920}));
  v.change(click("key-edit-active"));
  assert_eq!(v.state["tape_ms"], 920);
  assert_eq!(v.state["edit"]["mode"], "sequence");
  assert!(documents(&root) == before);
}

#[test]
#[ignore = "relaunches isolated native viewers on a portable project with a default sequence"]
fn files_clips_and_timeline_cursors_survive_reopening_without_changing_the_edit() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["view"]["page"], "sequence");
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"seek","tape_ms":1040}));
  v.change(sequence("second"));
  v.change(json!({"op":"edit","action":"save"}));
  v.change(
    json!({"op":"speed","action":"set_curve","shot_id":"first-shot-id",
    "speed":{"rate":2,"keyframes":[{"source_ms":2280,"hold_ms":300}]}}),
  );
  v.change(json!({"op":"seek","tape_ms":133}));
  assert_eq!(v.state["source_ms"], 2280);
  assert_eq!(v.state["edit"]["draft_sequences"], json!(["second"]));
  v.change(
    json!({"op":"view","library_mode":"list","library_scope":"all",
    "inspector_section":"speed","viewer_markers":true,"curves":false}),
  );
  v.change(json!({"op":"project","action":"library"}));
  v.change(json!({"op":"seek","clip_id":"middle","source_ms":1523}));
  v.change(json!({"op":"edit","action":"select","version":1,"reference":2}));
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":2707}));
  v.change(
    json!({"op":"view","file_inspector":"shots","file_mode":"grid","file_grid_columns":3,
    "file_tape":true,"viewer_zoom":2.5,"media_pool":false,"inspector":true}),
  );
  v.change(json!({"op":"marks","action":"set","start_ms":2000,"end_ms":2400}));
  let before = documents(&root);
  let state = snapshot(&v);
  assert_eq!(state["segment_id"], "middle");
  assert_eq!(state["source_ms"], 1523);
  assert_eq!(state["workspace"]["page"], "files");
  assert_eq!(
    state["workspace"]["positions_ms"],
    json!({"first":1040,"second":133})
  );
  assert!(!state.to_string().contains(root.to_str().unwrap()));
  let mut v = reopen(v, &root, &state, ARGS);
  assert_eq!(v.state["view"]["page"], "files");
  assert_eq!(v.state["files"]["source_file"], "sample.mp4");
  assert_eq!(v.state["source_ms"], 2707);
  assert_eq!(v.state["view"]["file_mode"], "grid");
  assert_eq!(v.state["view"]["file_grid_columns"], 3);
  assert_eq!(v.state["view"]["file_inspector"], "shots");
  assert_eq!(v.state["view"]["file_tape"], true);
  assert_eq!(v.state["view"]["media_pool"], false);
  assert_eq!(v.state["view"]["viewer_zoom"], 1.);
  assert!(v.state["range"].is_null());
  v.change(json!({"op":"files","action":"clips"}));
  assert_eq!(v.state["view"]["page"], "clips");
  assert_eq!(v.state["source_ms"], 1523);
  assert_eq!(v.state["clip_id"], "middle");
  let state = snapshot(&v);
  let mut v = reopen(v, &root, &state, ARGS);
  assert_eq!(v.state["view"]["page"], "clips");
  assert_eq!(v.state["source_ms"], 1523);
  assert_eq!(v.state["edit"]["selected_version"], 1);
  assert_eq!(v.state["edit"]["reference_version"], 2);
  let list = v.call(json!({"op":"project","action":"list"}));
  assert_eq!(list["data"]["sequences"][1]["playhead_ms"], 133);
  assert_eq!(list["data"]["sequences"][1]["open"], false);
  v.change(json!({"op":"files","action":"open"}));
  assert_eq!(v.state["source_ms"], 2707);
  v.change(sequence("second"));
  assert_eq!(v.state["tape_ms"], 133);
  let state = snapshot(&v);
  let mut v = reopen(v, &root, &state, ARGS);
  assert_eq!(v.state["sequence_id"], "second");
  assert_eq!(v.state["view"]["inspector_section"], "speed");
  assert_eq!(v.state["view"]["library_mode"], "list");
  assert_eq!(v.state["view"]["library_scope"], "all");
  assert_eq!(v.state["view"]["curves"], false);
  assert_eq!(v.state["view"]["viewer_markers"], true);
  assert_eq!(v.state["tape_ms"], 133);
  assert_eq!(v.state["source_ms"], 2280);
  assert_eq!(v.state["edit"]["draft_sequences"], json!(["second"]));
  v.change(sequence("first"));
  assert_eq!(v.state["tape_ms"], 1040);
  assert_eq!(v.state["shot_id"], "second-shot-id");
  v.change(json!({"op":"project","action":"library"}));
  assert_eq!(v.state["source_ms"], 1523);
  assert!(
    documents(&root) == before,
    "Reopening rewrote the project or a cut"
  );
}

#[test]
#[ignore = "reopens both sides of saved versions and checks the underlying working edit"]
fn comparison_restores_the_active_picture_even_if_the_other_version_trimmed_it() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  assert_eq!(
    v.call(json!({"op":"capabilities"}))["data"]["resume_comparison"],
    true
  );
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"trim","shots":[{"shot_id":"second-shot-id","start_ms":1520}]}));
  v.change(json!({"op":"seek","tape_ms":896}));
  v.change(monitor("framing_follow"));
  v.change(json!({"op":"project","action":"library"}));
  v.change(json!({"op":"seek","clip_id":"middle","source_ms":1523}));
  v.change(monitor("source"));
  let before = documents(&root);
  v.change(json!({"op":"edit","action":"compare","a":1,"b":2}));
  assert_eq!(v.state["effects"]["view"], "program");
  v.change(json!({"op":"seek","tape_ms":360}));
  v.change(json!({"op":"edit","action":"switch","side":"a"}));
  let divider = json!({"axis":"horizontal","position":0.3712,"reversed":true});
  v.change(json!({"op":"edit","action":"switch","matching":"source","wipe":divider}));
  v.change(json!({"op":"effects","action":"view","view":"framing"}));
  v.change(json!({"op":"timeline_marks","action":"shot"}));
  assert_eq!(v.state["version_view"]["b"]["status"], "trimmed");
  let saved = snapshot(&v);
  let panes = v.state["version_view"].clone();
  let monitor = v.state["effects"]["view"].clone();
  let w = &saved["workspace"];
  assert_eq!(w["page"], "comparison");
  assert_eq!(w["comparison"]["a"], 1);
  assert_eq!(w["comparison"]["b"], 2);
  assert_eq!(w["comparison"]["side"], "a");
  assert_eq!(w["comparison"]["wipe"], divider);
  assert_eq!(panes["layout"], "split");
  assert_eq!(w["comparison"]["tape_ms"], 360);
  assert_eq!(w["positions_ms"]["first"], 896);
  assert_eq!(saved["source_ms"], 1523);
  assert!(!saved.to_string().contains(root.to_str().unwrap()));
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["version_view"], panes);
  assert_eq!(v.state["tape_ms"], 360);
  assert_eq!(v.state["source_ms"], 240);
  assert_eq!(v.state["effects"]["view"], monitor);
  assert_eq!(v.state["edit"]["current_version"], 1);
  assert_eq!(v.state["edit"]["draft_sequences"], json!(["first"]));
  assert!(v.state["timeline_marks"].is_null());
  assert_eq!(snapshot(&v)["workspace"], saved["workspace"]);

  v.change(json!({"op":"seek","tape_ms":600}));
  assert_eq!(v.state["version_view"]["layout"], "wipe");
  assert_eq!(v.state["edit"]["comparison"]["wipe"], divider);
  v.change(json!({"op":"edit","action":"switch","side":"b","layout":"single"}));
  let saved = snapshot(&v);
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["tape_ms"], 400);
  assert_eq!(v.state["edit"]["comparison"]["side"], "b");
  assert_eq!(v.state["edit"]["comparison"]["layout"], "single");
  assert_eq!(v.state["version_view"]["a"]["visible"], false);
  v.change(json!({"op":"edit","action":"switch","layout":"split"}));
  assert_eq!(v.state["version_view"]["a"]["tape_ms"], 600);
  v.change(json!({"op":"edit","action":"return"}));
  assert_eq!(v.state["source_ms"], 1523);
  assert_eq!(v.state["effects"]["view"], "source");
  assert_eq!(snapshot(&v)["workspace"]["page"], "clips");
  v.change(sequence("first"));
  assert_eq!(v.state["tape_ms"], 896);
  assert_eq!(v.state["effects"]["view"], "framing_follow");
  assert!(documents(&root) == before);
}

#[test]
#[ignore = "checks missing and changed edits in a private comparison bookmark"]
fn comparison_does_not_follow_reused_version_numbers() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(json!({"op":"edit","action":"save"}));
  v.change(sequence("second"));
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"project","action":"library"}));
  v.change(json!({"op":"seek","clip_id":"middle","source_ms":1540}));
  v.change(json!({"op":"edit","action":"compare","a":1,"b":2}));
  v.change(json!({"op":"seek","tape_ms":320}));
  let saved = snapshot(&v);
  let before = documents(&root);
  let v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["version_view"]["a"]["ready"], true);
  assert_eq!(v.state["version_view"]["b"]["ready"], true);
  assert_eq!(v.state["tape_ms"], 320);
  assert_eq!(v.state["sequence_id"], "second");
  close(v, &root);
  for (a, b, reason) in [
    (1, 99, "unavailable"),
    (2, 1, "changed"),
    (1, 1, "unavailable"),
  ] {
    let mut stale = saved.clone();
    stale["workspace"]["comparison"]["a"] = json!(a);
    stale["workspace"]["comparison"]["b"] = json!(b);
    fs::write(
      root.join("clips/.clip-review/session.json"),
      stale.to_string(),
    )
    .unwrap();
    let v = Viewer::connect(&root, ARGS);
    let state = &v.call(json!({"op":"wait"}))["state"];
    let error = state["edit"]["error"].as_str().unwrap();
    assert!(error.contains(reason), "Expected {reason}, got {error}");
    assert_eq!(state["view"]["page"], "clips");
    assert_eq!(state["source_ms"], 1540);
    assert_eq!(state["playing"], false);
    assert!(state["edit"]["comparison"].is_null());
    close(v, &root);
  }
  assert!(documents(&root) == before);
}

#[test]
#[ignore = "reopens the working playhead while a historical revision is on screen"]
fn history_and_play_around_do_not_steal_the_resume_position() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(json!({"op":"trim","shots":[{"shot_id":"second-shot-id","start_ms":1520}]}));
  v.change(json!({"op":"seek","tape_ms":360}));
  v.change(monitor("framing_follow"));
  let timeline = v.timeline();
  let before = documents(&root);
  v.change(json!({"op":"history","action":"preview","sequence_id":"first","revision":1}));
  v.change(json!({"op":"seek","tape_ms":720}));
  v.change(monitor("source_follow"));
  let saved = snapshot(&v);
  assert_eq!(saved["workspace"]["positions_ms"]["first"], 360);
  assert_eq!(saved["workspace"]["monitors"]["first"], "framing_follow");
  v.change(sequence("second"));
  assert_eq!(
    snapshot(&v)["workspace"]["monitors"]["first"],
    "framing_follow"
  );
  v.change(sequence("first"));
  assert_eq!(v.state["effects"]["view"], "source_follow");
  v.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  assert_eq!(v.state["effects"]["view"], "framing_follow");
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["tape_ms"], 360);
  assert_eq!(v.state["effects"]["view"], "framing_follow");
  assert!(v.state["edit"]["preview_revision"].is_null());
  assert_eq!(v.timeline()["shots"], timeline["shots"]);
  assert!(documents(&root) == before);
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":1223}));
  v.call(json!({"op":"transport","action":"play_around"}));
  let deadline = Instant::now() + Duration::from_secs(8);
  loop {
    let state = v.call(json!({"op":"state"}))["state"].take();
    assert!(Instant::now() < deadline);
    if state["playing"] == true && state["settled"] == true && state["source_ms"] != 1223 {
      let saved = v.call(json!({"op":"session"}));
      assert_eq!(
        saved["data"]["workspace"]["files"]["recording"]["source_ms"],
        1223
      );
      break;
    }
    thread::sleep(Duration::from_millis(20));
  }
  let pause = v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(pause["state"]["revision"].as_u64().unwrap());
  v.change(sequence("first"));
  let end = v.state["duration_ms"].clone();
  v.change(json!({"op":"seek","tape_ms":end}));
  let saved = snapshot(&v);
  let v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["tape_ms"], end);
  assert!(documents(&root) == before);
}

#[test]
#[ignore = "checks old, missing and unrelated session data in offscreen viewers"]
fn stale_context_cannot_open_files_outside_the_scan_or_change_another_project() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(json!({"op":"project","action":"library"}));
  v.change(json!({"op":"seek","clip_id":"middle","source_ms":1623}));
  let saved = snapshot(&v);
  let mut bad = saved.clone();
  bad["workspace"]["page"] = json!("files");
  bad["workspace"]["files"]["recording"] =
    json!({"source_file":"../media/sample.mp4","source_ms":510});
  let v = reopen(v, &root, &bad, ARGS);
  assert_eq!(v.state["view"]["page"], "clips");
  assert_eq!(v.state["source_ms"], 1623);
  let mut bad = saved.clone();
  bad["workspace"]["page"] = json!("sequence");
  bad["workspace"]["sequence_id"] = json!("missing");
  let v = reopen(v, &root, &bad, ARGS);
  assert_eq!(v.state["view"]["page"], "clips");
  let v = reopen(v, &root, &saved, &["--project", "project.json", "--resume"]);
  assert_eq!(v.state["sequence_id"], "first");
  let v = reopen(v, &root, &saved, &ARGS[..2]);
  assert_eq!(v.state["sequence_id"], "first");
  let mut legacy = saved;
  legacy.as_object_mut().unwrap().remove("workspace");
  let mut v = reopen(v, &root, &legacy, ARGS);
  assert_eq!(v.state["sequence_id"], "first");
  v.change(json!({"op":"project","action":"library"}));
  assert_eq!(v.state["source_ms"], 1623);
}

#[test]
#[ignore = "keeps the output overview on the original sequence clock after a restart"]
fn program_pool_resumes_on_the_same_shot_without_changing_the_edit() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  let before = documents(&root);
  v.change(json!({"op":"view","media_pool":true,"library_scope":"program","library_mode":"list"}));
  v.change(json!({"op":"seek","tape_ms":620}));
  let saved = snapshot(&v);
  let v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["view"]["library_scope"], "program");
  assert_eq!(v.state["view"]["library_mode"], "list");
  assert_eq!(v.state["tape_ms"], 620);
  assert_eq!(v.state["shot_id"], "cutaway");
  let rows = v.call(json!({"op":"clips","pool":true}));
  assert_eq!(rows["data"]["clips"][1]["program"]["tape_ms"], 620);
  assert!(before == documents(&root));
}

#[test]
#[ignore = "replays a duplicate resume on an offscreen sequence with a live undo stack"]
fn repeated_history_resume_leaves_the_working_playhead_and_edit_stack_alone() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  v.change(json!({"op":"seek","tape_ms":680}));
  let before = documents(&root);
  let resume = json!({"op":"history","action":"resume","sequence_id":"first"});
  v.change(json!({"op":"history","action":"preview","sequence_id":"first","revision":1}));
  v.change(resume.clone());
  assert_eq!(v.state["tape_ms"], 680);
  assert_eq!(v.state["edit"]["can_undo"], true);
  let edit = v.state["edit"].clone();
  v.change(resume.clone());
  assert_eq!(v.state["edit"]["can_undo"], true);
  assert_eq!(v.state["tape_ms"], 680);
  assert_eq!(v.state["edit"], edit);
  v.change(sequence("second"));
  let parked_at = v.state["tape_ms"].clone();
  v.change(resume);
  assert_eq!(v.state["sequence_id"], "second");
  assert_eq!(v.state["tape_ms"], parked_at);
  v.change(sequence("first"));
  assert_eq!(v.state["tape_ms"], 680);
  assert_eq!(v.state["edit"]["can_undo"], true);
  assert!(documents(&root) == before);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline()["shots"][1]["start_ms"], 200);
}

#[test]
#[ignore = "restores compact review mode without changing the project or library"]
fn compact_timeline_is_a_workspace_preference_and_yields_to_explicit_tools() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  let before = documents(&root);
  v.change(sequence("first"));
  v.change(json!({"op":"seek","tape_ms":480}));
  v.change(json!({"op":"view","timeline_collapsed":true}));
  for tool in ["timeline_options", "playback_options", "mixer"] {
    v.reject(json!({"op":"view","timeline_collapsed":true,(tool):true}));
    v.change(json!({"op":"view",(tool):true}));
    assert_eq!(v.state["view"][tool], true);
    assert_eq!(v.state["view"]["timeline_collapsed"], false);
    v.change(json!({"op":"view","timeline_collapsed":true,(tool):false}));
  }
  v.change(sequence("second"));
  assert_eq!(v.state["view"]["timeline_collapsed"], true);
  v.change(json!({"op":"project","action":"library"}));
  assert!(v.state["view"]["timeline_collapsed"].is_null());
  v.change(sequence("first"));
  assert_eq!(v.state["tape_ms"], 480);
  let mut saved = snapshot(&v);
  let v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["view"]["timeline_collapsed"], true);
  assert_eq!(v.state["tape_ms"], 480);
  assert_eq!(
    saved["workspace"]
      .as_object_mut()
      .unwrap()
      .remove("timeline_collapsed"),
    Some(json!(true))
  );
  let v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["view"]["timeline_collapsed"], false);
  assert_eq!(v.state["tape_ms"], 480);
  assert_eq!(documents(&root), before);
}
