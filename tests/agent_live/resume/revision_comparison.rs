use super::*;

fn pair(revision: u64) -> Value {
  json!({"op":"edit","action":"compare_timeline","reference_revision":revision})
}

fn changes(root: &Path) -> Viewer {
  let mut v = Viewer::launch_with(root, ARGS);
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":400}]}));
  v.change(json!({"op":"trim","shots":[{"shot_id":"second-shot-id","start_ms":1480}]}));
  v.change(json!({"op":"seek","tape_ms":800}));
  assert_eq!(v.state["edit"]["history"]["head"], 3);
  assert_eq!(v.state["edit"]["versions"], json!([]));
  v
}

fn check(v: &Viewer, a: u64, b: u64) {
  let state = &v.state;
  assert_eq!(state["edit"]["mode"], "compare");
  assert_eq!(state["edit"]["comparison"]["reference_revision"], a);
  for (side, revision) in [("a", a), ("b", b)] {
    let pane = &state["version_view"][side];
    assert_eq!(pane["revision"], revision);
    assert_eq!(pane["version"], Value::Null);
    assert_eq!(pane["ready"], true);
    assert_eq!(pane["visible"], true);
  }
}

#[test]
#[ignore = "compares two unnamed edits and resumes both pictures on a private connection"]
fn compare_before_the_first_save_and_return_to_the_marked_edit() {
  let (_dir, root) = fixture();
  let mut v = changes(&root);
  v.change(json!({"op":"timeline_marks","action":"shot"}));
  let marks = v.state["timeline_marks"].clone();
  let before = documents(&root);
  let caps = v.call(json!({"op":"capabilities"}));
  assert_eq!(
    caps["data"]["comparison_references"],
    json!(["reference", "reference_revision"])
  );
  assert!(v.state["edit"]["timeline_reference"].is_null());
  assert_eq!(v.state["edit"]["timeline_reference_revision"], 2);
  for r in [0, 3, 400] {
    v.reject(pair(r));
  }
  let mut ambiguous = pair(1);
  ambiguous["reference"] = json!(1);
  v.reject(ambiguous);
  v.change(json!({"op":"edit","action":"compare_timeline"}));
  check(&v, 2, 3);
  let frames = &v.state["version_view"];
  assert_eq!(frames["a"]["source_ms"], frames["b"]["source_ms"]);
  assert_eq!(frames["a"]["tape_ms"], 840);
  assert_eq!(frames["b"]["tape_ms"], 800);
  v.change(json!({"op":"edit","action":"return"}));
  assert_eq!(v.state["timeline_marks"], marks);
  assert_eq!(v.state["edit"]["can_undo"], true);
  v.change(pair(1));
  check(&v, 1, 3);
  v.change(json!({"op":"edit","action":"switch","side":"a","layout":"wipe","matching":"time"}));
  v.change(json!({"op":"seek","tape_ms":540}));
  let frames = v.state["version_view"].clone();
  let saved = snapshot(&v);
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["version_view"], frames);
  v.change(json!({"op":"edit","action":"return"}));
  assert_eq!(v.state["tape_ms"], 800);
  assert_eq!(v.state["edit"]["history"]["head"], 3);
  assert!(documents(&root) == before);
}

#[test]
#[ignore = "keeps a historical B and the parked working cut distinct across restart and edits"]
fn archived_pictures_reopen_without_replacing_the_working_cut() {
  let (_dir, root) = fixture();
  let mut v = changes(&root);
  let before = documents(&root);
  v.change(json!({"op":"history","action":"preview","revision":2,"sequence_id":"first"}));
  v.change(json!({"op":"seek","tape_ms":420}));
  v.change(monitor("framing_follow"));
  v.reject(pair(2));
  v.change(pair(1));
  check(&v, 1, 2);
  v.change(json!({"op":"seek","tape_ms":510}));
  let frames = v.state["version_view"].clone();
  let saved = snapshot(&v);
  assert_eq!(saved["workspace"]["positions_ms"]["first"], 800);
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["version_view"], frames);
  assert!(documents(&root) == before);
  v.change(
    json!({"op":"trim","target_sequence":"first","if_revision":3,
    "shots":[{"shot_id":"second-shot-id","start_ms":1520}]}),
  );
  check(&v, 1, 2);
  assert_eq!(v.state["edit"]["history"]["head"], 4);
  assert_eq!(v.state["edit"]["comparison_outdated"], false);
  assert_eq!(v.state["version_view"], frames);
  v.change(json!({"op":"edit","action":"return"}));
  assert_eq!(v.state["edit"]["preview_revision"], 2);
  assert_eq!(v.state["tape_ms"], 420);
  assert_eq!(v.state["effects"]["view"], "framing_follow");
  v.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  assert_eq!(v.timeline()["shots"][2]["start_ms"], 1520);
  assert_eq!(v.state["edit"]["can_undo"], true);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline()["shots"][2]["start_ms"], 1480);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "exercises both native revision list controls using a hidden viewer"]
fn history_and_inspector_both_offer_the_parent_without_a_numbered_save() {
  let (_dir, root) = fixture();
  let mut v = changes(&root);
  v.change(json!({"op":"view","inspector":true,"inspector_section":"history"}));
  let before = documents(&root);
  for control in [
    "compare-parent",
    "strip-compare-parent",
    "key-compare-timeline",
  ] {
    if control == "strip-compare-parent" {
      v.change(json!({"op":"history","action":"panel","sequence_id":"first","open":true}));
    }
    v.change(json!({"op":"test_monitor","control":control}));
    check(&v, 2, 3);
    v.change(json!({"op":"test_monitor","control":"key-escape"}));
    assert_eq!(v.state["tape_ms"], 800);
    assert!(v.state["edit"]["preview_revision"].is_null());
  }
  assert!(documents(&root) == before);
}
