use super::*;

const ARGS: &[&str] = &["--project", "workspace/project.cutproj"];

fn fixture() -> (tempfile::TempDir, PathBuf, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  documents::migrate(&root);
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  (dir, root, v)
}

fn output(v: &Viewer, id: u64) -> Value {
  v.call(json!({"op":"history","action":"outputs","sequence_id":"first","output_id":id}))["data"]["outputs"][0].take()
}

fn preview(id: u64) -> Value {
  json!({"op":"history","action":"preview_output","sequence_id":"first","output_id":id})
}

fn render(v: &mut Viewer, request: Value, revision: u64) -> u64 {
  let job = v.change(request);
  assert_eq!(job["revision"], revision);
  assert!(job["output_id"].is_null());
  let done = media_inputs::completed_render(v, &job);
  let id = done["output_id"].as_u64().unwrap();
  let row = output(v, id);
  assert_eq!(row["timeline_matches"], true, "{row}");
  assert_eq!(row["revision"], revision);
  assert_eq!(row["file_status"], "quick_match");
  assert_eq!(row["output"], job["output"]);
  assert_eq!(row["actor"], "agent");
  id
}

#[test]
#[ignore = "renders all three timelines through a private offscreen connection"]
fn comparison_outputs_distinguish_saved_frozen_and_working_frames() {
  let (_dir, _root, mut v) = fixture();
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  v.change(json!({"op":"edit","action":"compare_timeline"}));
  v.change(json!({"op":"edit","action":"switch","side":"a"}));
  let frame =
    |name: &str| json!({"op":"render","action":"frame","width":160,"time_ms":480,"output":name});
  let a = render(&mut v, frame("saved.png"), 2);
  v.change(
    json!({"op":"trim","target_sequence":"first","if_revision":3,
    "shots":[{"shot_id":"second-shot-id","start_ms":1480}]}),
  );
  assert_eq!(v.state["edit"]["comparison_outdated"], true);
  v.change(json!({"op":"edit","action":"switch","side":"b"}));
  let b = render(&mut v, frame("frozen.png"), 3);
  let mut target = frame("head.png");
  target["target_sequence"] = json!("first");
  let latest = render(&mut v, target, 4);
  assert_eq!(v.state["edit"]["comparison"]["side"], "b");
  assert_eq!(v.state["edit"]["comparison_outdated"], true);
  v.change(json!({"op":"edit","action":"return"}));
  let page = |cursor: Option<u64>| {
    let mut cmd = json!({"op":"history","action":"outputs","sequence_id":"first","limit":2});
    if let Some(c) = cursor {
      cmd["before_id"] = json!(c)
    }
    v.call(cmd)["data"].take()
  };
  let first = page(None);
  assert_eq!(first["outputs"][0]["output_id"], latest);
  assert_eq!(first["outputs"][1]["output_id"], b);
  assert_eq!(first["next_before_id"], b);
  let second = page(Some(b));
  assert_eq!(second["outputs"][0]["output_id"], a);
  assert_eq!(second["next_before_id"], Value::Null);
  let log = v.call(json!({"op":"history","action":"list","sequence_id":"first"}));
  for (i, r) in log["data"]["renders"]
    .as_array()
    .unwrap()
    .iter()
    .enumerate()
  {
    assert_eq!(r["revision"], i + 2);
    assert_eq!(r["output_id"], [a, b, latest][i]);
  }
}

#[test]
#[ignore = "checks output provenance through a restart, relink and missing files"]
fn output_review_recovers_range_and_monitor_without_losing_work() {
  let (_dir, root, mut v) = fixture();
  let list = json!({"op":"history","action":"outputs","sequence_id":"first"});
  assert_eq!(v.call(list.clone())["data"]["outputs"], json!([]));
  v.reject(json!({"op":"history","action":"outputs","sequence_id":"first","limit":0}));
  v.reject(preview(1234));
  let a = render(
    &mut v,
    json!({"op":"render","action":"frame","width":320,"time_ms":160,"view":"framing","output":"still.png"}),
    1,
  );
  let b = render(
    &mut v,
    json!({"op":"render","action":"range","width":320,"start_ms":250,"end_ms":880,"hardware":false,"output":"range.mp4"}),
    1,
  );
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let mut v = Viewer::launch_with(&root, ARGS);
  let first = json!({"op":"project","action":"open","sequence_id":"first"});
  v.change(first.clone());
  v.change(json!({"op":"seek","tape_ms":750}));
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":240,"end_ms":515}));
  let original = v.timeline();
  let marks = v.state["timeline_marks"].clone();
  let history = v.state["edit"]["history"].clone();
  let files = root.join("clips/.clip-review/renders");
  let movie = files.join("range.mp4");
  let still = files.join("still.png");
  let film = output(&v, b);
  assert_eq!(film["file_status"], "quick_match");
  assert_eq!(film["kind"], "range");
  assert_eq!(film["height"], 180);
  assert_eq!(
    v.call(list)["data"]["outputs"][1]["file_status"],
    "available"
  );
  fs::write(&movie, b"replaced").unwrap();
  assert_eq!(output(&v, b)["file_status"], "changed");
  fs::remove_file(&still).unwrap();
  assert_eq!(output(&v, a)["file_status"], "missing");
  v.change(preview(a));
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  assert_eq!(v.state["effects"]["view"], "framing");
  assert_eq!(v.state["tape_ms"], 160);
  assert!(v.state["timeline_marks"].is_null());
  std::os::unix::fs::symlink(root.join("score.wav"), &still).unwrap();
  assert_eq!(output(&v, a)["file_status"], "unsafe");
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  let second = v.timeline();
  v.change(preview(b));
  assert_eq!(v.timeline(), second);
  v.change(first);
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  assert_eq!(v.state["effects"]["view"], "program");
  assert_eq!(v.state["tape_ms"], 250);
  assert_eq!(v.state["timeline_marks"]["range"], json!(250..880));
  v.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  assert_eq!(v.timeline(), original);
  assert_eq!(v.state["tape_ms"], 750);
  assert_eq!(v.state["timeline_marks"], marks);
  assert_eq!(v.state["edit"]["history"], history);
}

#[test]
#[ignore = "imports older render records into a disposable sequence"]
fn output_history_isolates_invalid_rows_and_rejects_an_incorrect_revision() {
  let (_dir, root, v) = fixture();
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let db = rusqlite::Connection::open(root.join("workspace/first.cut")).unwrap();
  for (name, timeline) in [
    ("old.mp4", None),
    ("wrong.mp4", Some("unrelated")),
    ("../outside.mp4", None),
  ] {
    let record = json!({"output":name,"view":"program","width":320,"start_ms":100,"end_ms":500,"frame":false,"timeline_id":timeline});
    db.execute(
      "INSERT INTO renders (revision,created_ms,actor,body) VALUES (1,1,'human',?)",
      [record.to_string()],
    )
    .unwrap();
  }
  drop(db);
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let start = v.timeline();
  let result = v.call(json!({"op":"history","action":"outputs","sequence_id":"first"}));
  assert_eq!(result["data"]["invalid"], 1);
  assert_eq!(result["data"]["outputs"][0]["timeline_matches"], false);
  assert_eq!(result["data"]["outputs"][1]["kind"], "video");
  assert!(result["data"]["outputs"][1]["timeline_matches"].is_null());
  assert!(!result["data"].to_string().contains("outside"));
  v.reject(preview(3));
  v.reject(preview(2));
  assert_eq!(v.timeline(), start);
  v.change(preview(1));
  assert_eq!(v.state["timeline_marks"]["range"], json!(100..500));
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "uses GPUI controls in an inactive, hidden viewer"]
fn render_history_updates_while_open_and_returns_to_a_marked_cut() {
  let (_dir, _root, mut v) = fixture();
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
    assert_eq!(v.state["window_active"], false);
    assert_eq!(v.state["window_visible"], false);
  };
  let loaded = |v: &Viewer, n: u64| {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
      let state = v.call(json!({"op":"wait","rendered":true}));
      let panel = &state["state"]["view"]["output_history"];
      if panel["pending"] == false && panel["loaded"] == n {
        break;
      }
      assert!(Instant::now() < end, "{panel}");
      thread::sleep(Duration::from_millis(30));
    }
  };
  v.change(json!({"op":"view","inspector":true}));
  v.change(json!({"op":"seek","tape_ms":250}));
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":220,"end_ms":500}));
  click(&mut v, "output-history");
  loaded(&v, 0);
  let id = render(
    &mut v,
    json!({"op":"render","action":"frame","time_ms":920,"target_sequence":"first","output":"check.png","width":320}),
    1,
  );
  loaded(&v, 1);
  click(&mut v, "output-newest");
  assert_eq!(v.state["tape_ms"], 920);
  assert_eq!(v.state["view"]["output_history"]["selected"], id);
  v.change(
    json!({"op":"trim","target_sequence":"first","shots":[{"shot_id":"cutaway","start_ms":400}]}),
  );
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  assert_eq!(v.state["edit"]["history"]["head"], 2);
  render(
    &mut v,
    json!({"op":"render","action":"frame","target_sequence":"first","time_ms":320,"width":320,"output":"new.png"}),
    2,
  );
  let state = v.call(json!({"op":"wait","rendered":true}));
  let panel = &state["state"]["view"]["output_history"];
  assert_eq!(panel["newer"], true);
  assert_eq!(panel["loaded"], 1);
  assert_eq!(panel["selected"], id);
  assert_eq!(state["state"]["tape_ms"], 920);
  click(&mut v, "output-refresh");
  loaded(&v, 2);
  assert_eq!(v.state["view"]["output_history"]["newer"], false);
  assert_eq!(v.state["view"]["output_history"]["selected"], id);
  click(&mut v, "output-resume");
  assert_eq!(v.state["tape_ms"], 250);
  assert_eq!(v.state["timeline_marks"]["range"], json!(220..500));
  assert!(v.state["view"]["output_history"].is_null());
  assert_eq!(v.state["edit"]["can_undo"], true);
  v.change(json!({"op":"history","action":"panel","sequence_id":"first","open":true}));
  click(&mut v, "strip-outputs");
  loaded(&v, 2);
  click(&mut v, "key-escape");
  assert!(v.state["view"]["output_history"].is_null());
  assert_eq!(v.state["edit"]["history_panel"], true);
}

#[test]
#[ignore = "renders both unnamed sides while the Agent edits a different revision"]
fn comparison_outputs_and_notes_follow_the_selected_unnamed_revision() {
  let (_dir, _root, mut v) = fixture();
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  v.change(json!({"op":"seek","tape_ms":500}));
  v.change(json!({"op":"edit","action":"compare_timeline","reference_revision":1}));
  v.change(
    json!({"op":"trim","target_sequence":"first","if_revision":2,
    "shots":[{"shot_id":"second-shot-id","start_ms":1480}]}),
  );
  assert_eq!(v.state["edit"]["comparison_outdated"], true);
  v.reject(json!({"op":"edit","action":"edit_active"}));
  for (side, revision) in [("a", 1), ("b", 2)] {
    v.change(json!({"op":"edit","action":"switch","side":side}));
    assert!(v.state["edit"]["current_version"].is_null());
    let image = json!({"op":"render","action":"frame","width":160,"time_ms":480,"output":format!("side-{side}.png")});
    render(&mut v, image, revision);
    v.change(json!({"op":"notes","action":"add","text":format!("Review {side}")}));
    let list = v.call(json!({"op":"notes","action":"list"}));
    let note = list["data"]
      .as_array()
      .unwrap()
      .iter()
      .find(|n| n["text"] == format!("Review {side}"))
      .unwrap();
    assert_eq!(note["original_revision"], revision);
  }
  v.change(json!({"op":"edit","action":"return"}));
  assert_eq!(v.state["edit"]["history"]["head"], 3);
  assert_eq!(v.state["edit"]["can_undo"], true);
  assert_eq!(v.timeline()["shots"][2]["start_ms"], 1480);
}
