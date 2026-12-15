use super::*;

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
