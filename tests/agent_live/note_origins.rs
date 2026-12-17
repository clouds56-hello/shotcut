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

fn add_picture(v: &mut Viewer) {
  v.change(json!({"op":"scene","action":"apply","edits":[{
    "action":"replace","scene":{"tracks":[{"id":"insert","name":"Detail",
      "placements":[{"id":"corner","start_ms":0,"end_ms":1200,
        "source":{"kind":"clip","clip_id":"outro"},
        "surface":{"world":true,"pose":{"x":0.75,"y":0.25,"width":0.5,"height":0.5}}
      }]
    }]}
  }]}));
  v.change(json!({"op":"seek","tape_ms":200}));
}

fn aim(v: &Viewer, xy: [f64; 2]) {
  let marker = &v.state["notes"]["marker"];
  assert_eq!(marker["number"], 2, "{marker}");
  for (i, coordinate) in xy.iter().enumerate() {
    assert!(
      (marker["point"][i].as_f64().unwrap() - coordinate).abs() < 0.0001,
      "{marker}"
    );
  }
}

#[test]
#[ignore = "checks spatial notes against real input masks, history and exported pixels"]
fn a_point_tracks_the_reviewed_layer_and_never_burns_into_exports() {
  let (_dir, root, mut v) = fixture();
  add_picture(&mut v);
  let before = scene::render(&mut v, &root, "plain.png", 200);
  let point = [0.75, 0.25];
  let hit = v.call(json!({"op":"scene","action":"sample","point":point}))["data"].take();
  assert_eq!(hit["hits"][0]["id"], "corner");
  assert_eq!(hit["hits"][1]["id"], "primary");
  let add = json!({"op":"notes","action":"add","point":point,"text":"Check this edge"});
  for fields in [
    json!({"point":[-0.2,0.1]}),
    json!({"placement_id":"absent"}),
    json!({"placement_id":"corner","point":[0.1,0.8]}),
    json!({"placement_id":"corner","point":null}),
  ] {
    let mut request = add.clone();
    request
      .as_object_mut()
      .unwrap()
      .extend(fields.as_object().unwrap().clone());
    v.reject(request);
  }
  let initial = v.change(add);
  let id = &initial["id"];
  assert_eq!(note(&v)["original_point"]["placement_id"], "corner");
  assert_eq!(note(&v)["original_point"]["uv"], hit["hits"][0]["uv"]);
  assert_eq!(note(&v)["original_revision"], 2);
  aim(&v, point);
  let marked = scene::render(&mut v, &root, "marked.png", 200);
  assert!(before.as_raw() == marked.as_raw());
  let edited = v.change(json!({"op":"notes","action":"update","id":id,
    "if_note":initial["note_revision"],"text":"Recheck this edge"}));
  aim(&v, point);
  v.change(
    json!({"op":"scene","action":"apply","target_sequence":"first","edits":[
      {"action":"camera","camera":{"zoom":1.2}}
    ]}),
  );
  aim(&v, [0.8, 0.2]);
  assert_eq!(note(&v)["note_revision"], edited["note_revision"]);
  let export = v.call(json!({"op":"notes","action":"export"}))["data"]["notes"][0].take();
  assert_eq!(export["placement_id"], "corner");
  // The clipboard serializer writes a shortest f32 decimal, whereas
  // serde_json::Value stores a widened number. Require identical texels.
  let coords = |p: &Value| serde_json::from_value::<[f32; 2]>(p.clone()).unwrap();
  assert_eq!(
    coords(&export["program_point"]),
    coords(&v.state["notes"]["marker"]["point"])
  );
  let jump = json!({"op":"notes","action":"jump","id":id});
  v.change(json!({"op":"view","viewer_zoom":5.,"viewer_center":[0.,1.]}));
  v.change(jump.clone());
  let region = &v.state["view"]["viewer_region"];
  assert!(region[0].as_f64().unwrap() < 0.8 && region[2].as_f64().unwrap() > 0.8);
  let preview = json!({"op":"notes","action":"original","id":id});
  v.change(preview);
  aim(&v, point);
  v.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  aim(&v, [0.8, 0.2]);
  v.change(json!({"op":"notes","action":"panel","open":false}));
  assert!(v.state["notes"]["marker"].is_null());
  assert!(v.state["view"]["viewer_region"][2].as_f64().unwrap() < 0.5);
  let mut v = restart(v, &root);
  assert_eq!(note(&v)["note_revision"], edited["note_revision"]);
  v.change(jump);
  aim(&v, [0.8, 0.2]);
  v.change(json!({"op":"notes","action":"resolve","id":id,"if_note":edited["note_revision"],"resolved":true}));
  assert_eq!(v.state["notes"]["done_count"], 1);
}

#[test]
#[ignore = "guards attachment identity across camera, timing, media and visibility edits"]
fn points_stay_off_cut_when_the_same_slot_shows_another_picture() {
  let (_dir, _root, mut v) = fixture();
  add_picture(&mut v);
  let added = v.change(json!({"op":"notes","action":"add","point":[0.75,0.25],
    "placement_id":"corner","text":"Keep the detail here"}));
  for (change, reason) in [
    (
      json!({"action":"track","id":"insert","hidden":true}),
      "layer_hidden",
    ),
    (
      json!({"action":"patch","id":"corner","patch":{"surface":{"pose":{"x":1.6}}}}),
      "point_clipped",
    ),
    (
      json!({"action":"patch","id":"corner","patch":{"time":{"rate":2.}}}),
      "layer_time_changed",
    ),
    (
      json!({"action":"patch","id":"corner","patch":{"source":{"clip_id":"intro"}}}),
      "layer_source_changed",
    ),
    (json!({"action":"clear"}), "layer_removed"),
  ] {
    v.change(json!({"op":"scene","action":"apply","edits":[change]}));
    let now = note(&v);
    assert_eq!(now["off_cut_reason"], reason, "{now}");
    assert_eq!(now["on_tape"], false);
    assert!(now["current_point"].is_null());
    assert!(v.state["notes"]["marker"].is_null());
    assert_eq!(v.state["notes"]["off_cut_open_count"], 1);
    v.reject(json!({"op":"notes","action":"jump","id":added["id"]}));
    v.reject(json!({"op":"notes","action":"inspect","id":added["id"]}));
    v.reject(json!({"op":"notes","action":"export"}));
    v.change(json!({"op":"undo"}));
    assert_eq!(note(&v)["on_tape"], true);
  }
  let primary=v.change(json!({"op":"notes","action":"add","point":[0.75,0.25],"placement_id":"primary","text":"Underlying shot"}));
  assert_ne!(primary["id"], added["id"]);
  assert_eq!(v.state["notes"]["marker"]["number"], 1);
  v.change(json!({"op":"notes","action":"previous"}));
  aim(&v, [0.75, 0.25]);
  v.change(json!({"op":"notes","action":"next"}));
  assert_eq!(v.state["notes"]["marker"]["number"], 1);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "picks a layer and detaches the point with hidden native controls"]
fn picking_a_point_is_explicit_and_can_be_detached_before_saving() {
  let (_dir, _root, mut v) = fixture();
  add_picture(&mut v);
  let prior = v.timeline();
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
    assert_eq!(v.state["window_visible"], false);
    assert_eq!(v.state["window_active"], false);
  };
  click(&mut v, "option-program-ne");
  click(&mut v, "key-add-note");
  assert_eq!(v.state["notes"]["writing_point"]["placement_id"], "corner");
  aim(&v, [0.75, 0.25]);
  click(&mut v, "detach-point");
  assert!(v.state["notes"]["writing_point"].is_null());
  assert!(v.state["notes"]["marker"].is_null());
  assert_eq!(v.state["notes"]["writing"], true);
  click(&mut v, "key-escape");
  assert_eq!(v.state["notes"]["writing"], false);
  assert_eq!(v.state["notes"]["open_count"], 0);
  v.change(json!({"op":"notes","action":"add","text":"Whole frame"}));
  assert!(note(&v)["original_point"].is_null());
  assert_eq!(v.timeline(), prior);
}

#[test]
#[ignore = "relinks a single sequence and isolates a malformed point from its comment"]
fn a_standalone_sequence_keeps_the_point_and_readable_comment() {
  let (_dir, root, mut v) = fixture();
  add_picture(&mut v);
  let add =
    v.change(json!({"op":"notes","action":"add","text":"Check the corner","point":[0.75,0.25]}));
  let id = &add["id"];
  v.change(json!({"op":"notes","action":"update","id":id,"text":"Still visible"}));
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let single = root.join("standalone");
  fs::create_dir(&single).unwrap();
  let path = single.join("single.cut");
  fs::copy(root.join("workspace/first.cut"), &path).unwrap();
  fs::rename(
    root.join("media/sample.mp4"),
    root.join("media/relinked.mp4"),
  )
  .unwrap();
  fs::rename(root.join("clips"), root.join("prior_clips")).unwrap();
  let args = [
    "--sequence",
    "standalone/single.cut",
    "--source-dir",
    "media",
  ];
  let mut v = Viewer::launch_with(&root, &args);
  v.change(json!({"op":"notes","action":"original","id":id}));
  aim(&v, [0.75, 0.25]);
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let db = rusqlite::Connection::open(path).unwrap();
  assert_eq!(
    db.execute("UPDATE annotation_points SET body='{}'", [])
      .unwrap(),
    1
  );
  drop(db);
  let v = Viewer::launch_with(&root, &args);
  let n = note(&v);
  assert_eq!(n["text"], "Still visible");
  assert_eq!(n["off_cut_reason"], "unreadable_point");
  assert_eq!(n["original_revision"], 2);
  v.reject(json!({"op":"notes","action":"original","id":id}));
  v.reject(json!({"op":"notes","action":"jump","id":id}));
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "inspects spatial notes through both controls without changing the original zoom or cut"]
fn inspecting_a_note_keeps_the_marked_point_visible_after_closing_the_list() {
  let (_dir, root, mut v) = fixture();
  let actions = &v.call(json!({"op":"capabilities"}))["data"]["notes_actions"];
  for action in ["original", "inspect"] {
    assert!(actions.as_array().unwrap().contains(&json!(action)));
  }
  add_picture(&mut v);
  let plain = v.change(json!({"op":"notes","action":"add","text":"Check the cut"}));
  v.reject(json!({"op":"notes","action":"inspect","id":plain["id"]}));
  let note=v.change(json!({"op":"notes","action":"add","point":[0.75,0.25],"placement_id":"corner","text":"Check the edge"}));
  let id = &note["id"];
  let jump = json!({"op":"notes","action":"jump","id":id});
  let inspect = json!({"op":"notes","action":"inspect","id":id});
  let click = |control| json!({"op":"test_monitor","control":control});
  let before = fs::read(root.join("workspace/first.cut")).unwrap();
  v.change(json!({"op":"view","viewer_zoom":5.,"viewer_center":[0.,1.]}));
  let check = |v: &Viewer| {
    assert_eq!(v.state["notes"]["inspecting_id"], *id);
    assert!(v.state["notes"]["marker"].is_null());
    assert_eq!(v.state["notes"]["panel"], false);
    assert_eq!(v.state["view"]["scene_inspector"], "corner");
    let region = &v.state["view"]["viewer_region"];
    for (i, coordinate) in [0.75, 0.25].into_iter().enumerate() {
      assert!(
        region[i].as_f64().unwrap() < coordinate && region[i + 2].as_f64().unwrap() > coordinate,
        "{region}"
      );
    }
  };
  v.change(jump.clone());
  v.change(click("note-layer"));
  check(&v);
  v.change(click("scene-move"));
  check(&v);
  v.change(click("note-inspector-return"));
  aim(&v, [0.75, 0.25]);
  v.change(click("scene-open"));
  check(&v);
  v.change(click("note-inspector-dismiss"));
  assert!(v.state["notes"]["inspecting_id"].is_null());
  assert!(v.state["view"]["viewer_region"][2].as_f64().unwrap() < 0.5);
  v.change(json!({"op":"seek","tape_ms":680}));
  v.change(inspect.clone());
  check(&v);
  v.change(json!({"op":"view","viewer_center":[0.,0.]}));
  assert!(v.state["view"]["viewer_region"][2].as_f64().unwrap() < 0.5);
  v.change(json!({"op":"seek","tape_ms":620}));
  assert!(v.state["notes"]["inspecting_id"].is_null());
  v.change(json!({"op":"edit","action":"compare_timeline","reference_revision":1}));
  v.reject(inspect);
  v.change(json!({"op":"edit","action":"return"}));
  assert!(fs::read(root.join("workspace/first.cut")).unwrap() == before);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks a real drag from an inspected point in the hidden Program monitor"]
fn releasing_a_move_keeps_the_inspection_frame_still_until_returning_to_notes() {
  let (_dir, _root, mut v) = fixture();
  add_picture(&mut v);
  let note=v.change(json!({"op":"notes","action":"add","point":[0.75,0.25],"placement_id":"corner","text":"Move right"}));
  v.change(json!({"op":"view","viewer_zoom":4.,"viewer_center":[0.,1.]}));
  v.change(json!({"op":"notes","action":"inspect","id":note["id"]}));
  let frame = v.state["view"]["viewer_region"].clone();
  v.change(json!({"op":"test_monitor","control":"scene-move"}));
  v.change(json!({"op":"test_monitor","control":"primary-picture","drag_px":28,"down":true}));
  assert_eq!(v.state["view"]["viewer_region"], frame);
  assert_eq!(v.state["edit"]["history"]["head"], 2);
  v.change(json!({"op":"test_monitor","control":"primary-picture","down":false}));
  assert_eq!(v.state["edit"]["history"]["head"], 3);
  assert_eq!(v.state["view"]["viewer_region"], frame);
  v.change(json!({"op":"test_monitor","control":"note-inspector-return"}));
  assert!(v.state["notes"]["marker"]["point"][0].as_f64().unwrap() > 0.75);
  v.change(json!({"op":"undo"}));
  aim(&v, [0.75, 0.25]);
}
