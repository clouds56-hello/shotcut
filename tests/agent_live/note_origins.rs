use super::*;

const ARGS: &[&str] = &["--project", "workspace/project.cutproj"];

fn fixture() -> (tempfile::TempDir, PathBuf, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  documents::migrate(&root);
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(open("first"));
  (dir, root, v)
}

fn open(id: &str) -> Value {
  json!({"op":"project","action":"open","sequence_id":id})
}

fn note(v: &Viewer) -> Value {
  v.call(json!({"op":"notes","action":"list"}))["data"][0].take()
}

fn annotate(v: &mut Viewer) -> Value {
  v.change(json!({"op":"seek","tape_ms":400}));
  let added = v.change(json!({"op":"notes","action":"add","text":"Keep this entrance"}));
  let n = note(v);
  assert_eq!(n["original_shot_id"], "cutaway");
  assert_eq!(n["original_actor"], "agent");
  assert_eq!(n["original_revision"], 1);
  assert_eq!(n["original_timeline_ms"], 400);
  assert_eq!(n["note_revision"], added["note_revision"]);
  n
}

fn restart(v: Viewer, root: &Path) -> Viewer {
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let mut viewer = Viewer::launch_with(root, ARGS);
  viewer.change(open("first"));
  viewer
}

#[test]
#[ignore = "checks trimmed frames, revision pins, resolution and reopening on a private socket"]
fn annotations_remain_linked_to_the_first_event_across_edits() {
  let (_dir, root, mut v) = fixture();
  let n = annotate(&mut v);
  let id = &n["id"];
  v.change(json!({"op":"edit","action":"save"}));
  assert_eq!(note(&v)["filtered_out"], true);
  assert_eq!(v.state["notes"]["filtered_open_count"], 1);
  assert_eq!(v.state["notes"]["off_cut_open_count"], 0);
  assert!(v.state["notes"]["selected_id"].is_null());
  v.reject(json!({"op":"notes","action":"export"}));
  v.change(json!({"op":"notes","action":"panel","open":true,"all_versions":true}));
  assert_eq!(note(&v)["filtered_out"], false);
  assert_eq!(v.state["notes"]["open_count"], 1);
  v.change(json!({"op":"notes","action":"panel","open":true,"all_versions":false}));
  let original = json!({"op":"notes","action":"original","id":id});
  let jump = json!({"op":"notes","action":"jump","id":id});
  let export = json!({"op":"notes","action":"export"});
  v.change(
    json!({"op":"trim","target_sequence":"first","shots":[{"shot_id":"cutaway","start_ms":400}]}),
  );
  assert_eq!(note(&v)["off_cut_reason"], "frame_trimmed");
  assert_eq!(note(&v)["note_revision"], n["note_revision"]);
  assert_eq!(v.state["notes"]["open_count"], 0);
  assert_eq!(v.state["notes"]["off_cut_open_count"], 1);
  v.reject(jump.clone());
  v.reject(export.clone());
  let updated = v.change(json!({"op":"notes","action":"update","id":id,"if_note":n["note_revision"],"text":"Review the entrance"}));
  v.change(json!({"op":"notes","action":"resolve","id":id,"if_note":updated["note_revision"],"resolved":true}));
  assert_eq!(v.state["notes"]["off_cut_done_count"], 1);
  v.change(open("second"));
  v.reject(original.clone());
  assert_eq!(v.state["sequence_id"], "second");
  assert!(note(&v)["off_cut_reason"].is_null());
  assert_eq!(v.state["notes"]["off_cut_done_count"], 0);
  v.change(json!({"op":"remove","target_sequence":"first","shot_id":"cutaway"}));
  let mut v = restart(v, &root);
  let current = note(&v);
  assert_eq!(current["original_revision"], 1);
  assert_eq!(current["original_actor"], "agent");
  assert_eq!(current["text"], "Review the entrance");
  assert_eq!(current["resolved"], true);
  assert_eq!(current["off_cut_reason"], "shot_removed");
  assert_eq!(v.state["notes"]["off_cut_done_count"], 1);
  v.change(json!({"op":"notes","action":"resolve","id":id,"resolved":false}));
  v.change(json!({"op":"seek","tape_ms":200}));
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":110,"end_ms":540}));
  let marks = v.state["timeline_marks"].clone();
  let history = json!({"op":"history","action":"list","sequence_id":"first"});
  let before = v.call(history.clone())["data"].take();
  let working = v.timeline();
  let revision = v.change(original);
  assert_eq!(revision["revision"], 1);
  assert_eq!(v.state["tape_ms"], 400);
  assert_eq!(v.state["source_ms"], n["source_ms"]);
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  assert_eq!(v.state["notes"]["selected_id"], *id);
  assert_eq!(v.state["notes"]["off_cut_open_count"], 0);
  assert_eq!(v.call(export)["data"]["notes"][0]["id"], *id);
  v.change(jump);
  v.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  assert_eq!(v.state["timeline_marks"], marks);
  assert_eq!(v.state["tape_ms"], 200);
  assert_eq!(v.timeline(), working);
  assert_eq!(v.call(history)["data"], before);
}

#[test]
#[ignore = "keeps missing and mismatched revision links from displacing the working cut"]
fn an_unreliable_origin_never_opens_a_different_picture() {
  let (_dir, root, mut v) = fixture();
  let n = annotate(&mut v);
  let id = &n["id"];
  v.change(json!({"op":"remove","shot_id":"cutaway"}));
  for revision in [Some(2_u64), None] {
    let db = rusqlite::Connection::open(root.join("workspace/first.cut")).unwrap();
    db.execute(
      "UPDATE annotations SET revision = ?1, actor = 'legacy'",
      [revision],
    )
    .unwrap();
    drop(db);
    v = restart(v, &root);
    v.change(json!({"op":"seek","tape_ms":240}));
    let before = v.timeline();
    assert_eq!(note(&v)["original_revision"], json!(revision));
    assert_eq!(note(&v)["original_actor"], "legacy");
    assert_eq!(note(&v)["off_cut_reason"], "shot_removed");
    v.reject(json!({"op":"notes","action":"original","id":id}));
    assert_eq!(v.timeline(), before);
    let state = v.call(json!({"op":"state"}))["state"].take();
    assert_eq!(state["tape_ms"], 240);
    assert!(state["edit"]["preview_revision"].is_null());
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "clicks an off-cut note and returns to a changing working timeline offscreen"]
fn return_from_the_note_tracks_concurrent_edits_and_undo() {
  let (_dir, _root, mut v) = fixture();
  let n = annotate(&mut v);
  v.change(json!({"op":"remove","shot_id":"cutaway"}));
  v.change(json!({"op":"seek","tape_ms":200}));
  v.change(json!({"op":"notes","action":"panel","open":true,"all_versions":true}));
  let click = |v: &mut Viewer, control: &str| {
    v.call(json!({"op":"wait","rendered":true}));
    v.change(json!({"op":"test_monitor","control":control}));
    assert_eq!(v.state["window_active"], false);
    assert_eq!(v.state["window_visible"], false);
  };
  click(&mut v, "note-off-cut");
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  assert_eq!(v.state["notes"]["selected_id"], n["id"]);
  v.change(
    json!({"op":"trim","target_sequence":"first","if_revision":2,
    "shots":[{"shot_id":"second-shot-id","start_ms":1480}]}),
  );
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  assert_eq!(v.state["tape_ms"], 400);
  click(&mut v, "notes-return");
  assert!(v.state["edit"]["preview_revision"].is_null());
  assert_eq!(v.state["edit"]["history"]["head"], 3);
  assert_eq!(v.state["tape_ms"], 200);
  assert_eq!(v.state["notes"]["off_cut_open_count"], 1);
  assert_eq!(v.timeline()["shots"][1]["start_ms"], 1480);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline()["shots"][1]["start_ms"], 1440);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["notes"]["open_count"], 1);
  assert_eq!(v.state["notes"]["off_cut_open_count"], 0);
}
