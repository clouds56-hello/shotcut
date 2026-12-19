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
    json!(["reference", "reference_revision", "reference_sequence"])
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

fn difference(v: &Viewer) -> Value {
  let mut response = v.call(json!({"op":"edit","action":"changes"}));
  assert_eq!(response["state"]["revision"], v.state["revision"]);
  response["data"].take()
}

fn locate(changes: &Value, index: usize, side: &str) -> Value {
  json!({"op":"edit","action":"locate_change","comparison_id":changes["comparison_id"],"index":index,"side":side})
}

#[test]
#[ignore = "checks two sides of a removed shot, stale jumps and a shorter comparison"]
fn comparison_changes_keep_missing_frames_distinct_from_time_matching() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  v.reject(json!({"op":"edit","action":"changes"}));
  v.change(json!({"op":"remove","shot_id":"cutaway"}));
  v.change(json!({"op":"seek","tape_ms":100}));
  let before = documents(&root);
  v.change(pair(1));
  let changes = difference(&v);
  // Changing picture timing replaces the finished mix with the score.
  assert_eq!(changes["groups"][1]["kind"], "music");
  assert_eq!(changes["a"]["at_playhead"], json!([1]));
  assert_eq!(changes["groups"][0]["id"], "cutaway");
  assert_eq!(changes["groups"][0]["before_ms"], 620);
  assert!(changes["groups"][0]["after_ms"].is_null());
  assert_eq!(changes["next"], json!({"side":"a","index":0,"tape_ms":620}));
  assert_eq!(changes["previous"]["tape_ms"], 0);
  v.reject(locate(&changes, 0, "b"));
  v.reject(locate(&changes, 2, "a"));
  v.change(locate(&changes, 0, "a"));
  assert_eq!(v.state["edit"]["comparison"]["side"], "a");
  assert_eq!(v.state["tape_ms"], 620);
  assert_eq!(v.state["version_view"]["b"]["status"], "missing");
  let here = difference(&v);
  assert_eq!(here["a"]["at_playhead"], json!([0, 1]));
  assert!(here["b"]["at_playhead"].is_null());
  assert_eq!(here["previous"]["index"], 1);
  assert!(here["next"].is_null());
  v.change(json!({"op":"edit","action":"switch","layout":"single"}));
  let mut by_time = locate(&changes, 0, "a");
  by_time["same_time"] = json!(true);
  v.change(by_time.clone());
  assert_eq!(v.state["version_view"]["layout"], "split");
  assert_eq!(v.state["edit"]["comparison"]["matching"], "time");
  for side in ["a", "b"] {
    assert_eq!(v.state["version_view"][side]["ready"], true);
    assert_eq!(v.state["version_view"][side]["tape_ms"], 620);
  }
  assert_eq!(v.state["version_view"]["a"]["shot_id"], "cutaway");
  assert_eq!(v.state["version_view"]["b"]["shot_id"], "second-shot-id");
  v.change(json!({"op":"edit","action":"return"}));
  assert!(documents(&root) == before);
  v.change(json!({"op":"remove","shot_id":"second-shot-id"}));
  v.change(json!({"op":"seek","tape_ms":100}));
  v.change(pair(1));
  v.reject(by_time);
  let shorter = difference(&v);
  assert_ne!(shorter["comparison_id"], changes["comparison_id"]);
  let mut past_end = locate(&shorter, 0, "a");
  past_end["same_time"] = json!(true);
  v.reject(past_end);
  assert_eq!(v.state["tape_ms"], 100);
}

#[test]
#[ignore = "anchors Inspector changes to the frozen pair through a background trim"]
fn comparison_changes_track_both_output_clocks_and_ignore_background_edits() {
  let (_dir, root) = fixture();
  let mut v = changes(&root);
  v.change(pair(1));
  let original = difference(&v);
  assert_eq!(original["a"]["revision"], 1);
  assert_eq!(original["b"]["revision"], 3);
  assert_eq!(original["groups"].as_array().unwrap().len(), 3);
  assert_eq!(original["a"]["at_playhead"], json!([1, 2]));
  assert_eq!(original["b"]["at_playhead"], json!([1, 2]));
  assert_eq!(original["previous"]["index"], 0);
  assert_eq!(original["next"]["index"], 1);
  let saved = snapshot(&v);
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(difference(&v), original);
  v.change(
    json!({"op":"trim","target_sequence":"first","if_revision":3,
    "shots":[{"shot_id":"second-shot-id","start_ms":1520}]}),
  );
  assert_eq!(v.state["edit"]["comparison_outdated"], true);
  assert_eq!(difference(&v), original);
  v.change(json!({"op":"edit","action":"switch","layout":"wipe","matching":"time"}));
  v.change(locate(&original, 0, "b"));
  assert_eq!(v.state["version_view"]["layout"], "wipe");
  assert_eq!(v.state["tape_ms"], original["groups"][0]["after_ms"]);
  v.change(locate(&original, 0, "a"));
  assert_eq!(v.state["tape_ms"], original["groups"][0]["before_ms"]);
  assert_eq!(v.state["edit"]["comparison"]["matching"], "time");
  v.change(json!({"op":"edit","action":"return"}));
  assert_eq!(v.state["edit"]["history"]["head"], 4);
  assert_eq!(v.timeline()["shots"][2]["start_ms"], 1520);
}

#[test]
#[ignore = "disallows occurrence matching between unrelated sequences even with shared IDs"]
fn comparison_changes_require_a_shared_sequence_and_skip_identical_saves() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(json!({"op":"edit","action":"save"}));
  v.change(pair(1));
  let same = difference(&v);
  assert_eq!(same["groups"], json!([]));
  assert!(same["previous"].is_null() && same["next"].is_null());
  v.change(json!({"op":"edit","action":"return"}));
  v.change(sequence("second"));
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"project","action":"library"}));
  v.change(json!({"op":"edit","action":"compare","a":1,"b":2}));
  v.reject(json!({"op":"edit","action":"changes"}));
  v.reject(locate(&same, 0, "b"));
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "drives frame and scrolling change controls through an offscreen viewer"]
fn comparison_changes_show_track_visibility_and_move_between_timed_changes() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"primary","patch":{"hidden":true}},
    {"action":"track","id":"sky","hidden":true},
    {"action":"insert","track":"sky","placement":{"id":"blue","start_ms":120,"end_ms":480,"source":{"kind":"solid","color":[0,0,1,1]}}}
  ]}));
  v.change(
    json!({"op":"scene","action":"apply","edits":[{"action":"track","id":"sky","hidden":false}]}),
  );
  v.change(json!({"op":"seek","tape_ms":160}));
  v.change(json!({"op":"view","inspector":true,"inspector_section":"history"}));
  let before = documents(&root);
  v.change(pair(2));
  let hidden = |v: &Viewer, side: &str| {
    v.call(json!({"op":"effects","action":"inspect"}))["data"]["comparison"][side]["all_hidden"]
      .clone()
  };
  assert_eq!(hidden(&v, "a"), true);
  assert_eq!(hidden(&v, "b"), false);
  let delta = difference(&v);
  assert!(delta["summary"].as_str().unwrap().contains("off → on"));
  assert_eq!(delta["groups"][0]["kind"], "track");
  assert_eq!(delta["a"]["at_playhead"], json!([0]));
  assert_eq!(delta["b"]["at_playhead"], json!([0]));
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  v.change(click("pair-here-a"));
  assert_eq!(hidden(&v, "a"), true);
  assert_eq!(hidden(&v, "b"), false);
  assert_eq!(v.state["tape_ms"], 300);
  assert_eq!(v.state["edit"]["comparison"]["side"], "a");
  v.change(json!({"op":"seek","tape_ms":480}));
  assert_eq!(difference(&v)["a"]["at_playhead"], json!([]));
  v.change(click("pair-changes"));
  v.change(click("pair-change-b"));
  assert_eq!(v.state["tape_ms"], 300);
  assert_eq!(v.state["edit"]["comparison"]["side"], "b");
  v.change(click("pair-frames"));
  v.change(click("key-escape"));
  assert_eq!(v.state["tape_ms"], 160);
  assert!(documents(&root) == before);
  v.change(json!({"op":"remove","shot_id":"cutaway"}));
  v.change(json!({"op":"seek","tape_ms":160}));
  v.change(pair(2));
  let next = difference(&v)["next"].clone();
  v.change(click("pair-next"));
  assert_eq!(v.state["tape_ms"], next["tape_ms"]);
  v.change(click("pair-next"));
  assert_eq!(v.state["tape_ms"], 620);
  v.change(click("pair-here-time"));
  assert_eq!(v.state["version_view"]["b"]["ready"], true);
  v.change(click("pair-previous"));
  assert_eq!(v.state["tape_ms"], 300);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "opens a comparison list without an Inspector and checks its bookmark through restart"]
fn comparison_changes_header_reveals_and_restores_the_scrollable_list() {
  let (_dir, root) = fixture();
  let mut v = changes(&root);
  let tracks: Vec<_> = (0..24)
    .map(|i| json!({"action":"track","id":format!("layer-{i}")}))
    .collect();
  v.change(json!({"op":"scene","action":"apply","edits":tracks}));
  v.change(json!({"op":"seek","tape_ms":800}));
  v.change(json!({"op":"view","inspector":false}));
  let before = documents(&root);
  v.change(pair(1));
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  assert_eq!(v.state["view"]["inspector"], false);
  v.change(click("pair-list"));
  assert_eq!(v.state["view"]["inspector"], true);
  assert_eq!(v.state["view"]["inspector_section"], "history");
  let top = |v: &Viewer| snapshot(v)["workspace"]["comparison"]["change_list"].take();
  let start = top(&v);
  v.change(click("pair-scroll-down"));
  let saved = snapshot(&v);
  let scrolled = &saved["workspace"]["comparison"]["change_list"];
  assert!(scrolled["row"].as_u64().unwrap() > start["row"].as_u64().unwrap());
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(&top(&v), scrolled);
  v.change(click("pair-scroll-up"));
  assert!(top(&v)["row"].as_u64().unwrap() < scrolled["row"].as_u64().unwrap());
  v.change(click("pair-frames"));
  assert!(
    snapshot(&v)["workspace"]["comparison"]
      .get("change_list")
      .is_none()
  );
  v.change(click("pair-list"));
  v.change(click("pair-list"));
  assert!(
    snapshot(&v)["workspace"]["comparison"]
      .get("change_list")
      .is_none()
  );
  v.change(click("key-escape"));
  assert_eq!(v.state["tape_ms"], 800);
  assert!(documents(&root) == before);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks tab and picker comparisons from an unsaved sequence without switching either tab"]
fn compare_shortcuts_leave_the_active_edit_and_parked_time_intact() {
  let (_dir, root) = fixture();
  let mut v = changes(&root);
  let press = |control: &str| json!({"op":"test_monitor","control":control});
  v.change(press("sequence-tab-second"));
  assert_eq!(v.state["sequence_id"], "second");
  v.change(json!({"op":"seek","tape_ms":160}));
  v.change(sequence("first"));
  assert_eq!(v.state["tape_ms"], 800);
  v.change(json!({"op":"timeline_marks","action":"shot"}));
  let marked = v.state["timeline_marks"].clone();
  let drafts = v.state["edit"]["draft_sequences"].clone();
  assert_eq!(drafts, json!(["first"]));
  let positions = snapshot(&v)["workspace"]["positions_ms"].clone();
  assert_eq!(positions["second"], 160);
  let before = documents(&root);
  for control in [
    "option-sequence-tab-second",
    "key-compare-sequence",
    "option-sequence-choice",
  ] {
    if control != "option-sequence-tab-second" {
      v.change(press("sequence-menu"));
      v.change(press("key-compare-sequence"));
      assert_eq!(v.state["view"]["sequence_tabs"]["menu"], "first");
      v.change(press("key-down"));
      assert_eq!(v.state["view"]["sequence_tabs"]["menu"], "second");
    }
    v.change(press(control));
    check(&v, 1, 3);
    assert!(v.state["view"]["sequence_tabs"]["menu"].is_null());
    let frames = &v.state["version_view"];
    assert_eq!(frames["a"]["sequence_id"], "second");
    assert_eq!(frames["b"]["sequence_id"], "first");
    for side in ["a", "b"] {
      assert_eq!(frames[side]["tape_ms"], 800);
      assert_eq!(frames[side]["held"], false);
    }
    v.change(json!({"op":"seek","tape_ms":290}));
    v.change(press("key-escape"));
    assert_eq!(v.state["sequence_id"], "first");
    assert_eq!(v.state["tape_ms"], 800);
    assert_eq!(v.state["timeline_marks"], marked);
    assert_eq!(v.state["edit"]["draft_sequences"], drafts);
    assert_eq!(snapshot(&v)["workspace"]["positions_ms"], positions);
    assert!(documents(&root) == before);
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "compares two timelines, edits the parked reference and reopens the original pair"]
fn compare_another_sequence_without_moving_either_tab() {
  let (_dir, root) = fixture();
  let mut v = Viewer::launch_with(&root, ARGS);
  v.change(sequence("second"));
  v.change(json!({"op":"seek","tape_ms":160}));
  v.change(sequence("first"));
  v.change(json!({"op":"seek","tape_ms":420}));
  v.change(json!({"op":"view","viewport_span_ms":1050}));
  let compare = json!({"op":"edit","action":"compare_timeline","reference_sequence":"second"});
  for id in ["first", "absent"] {
    v.reject(json!({"op":"edit","action":"compare_timeline","reference_sequence":id}));
  }
  for (key, value) in [("reference", 1), ("reference_revision", 200)] {
    let mut bad = compare.clone();
    bad[key] = json!(value);
    v.reject(bad);
  }
  let before = documents(&root);
  v.change(json!({"op":"project","action":"menu","open":true,"sequence_id":"second"}));
  v.change(json!({"op":"test_monitor","control":"sequence-compare"}));
  check(&v, 1, 1);
  assert_eq!(v.state["view"]["viewport_span_ms"], 1050);
  assert_eq!(v.state["edit"]["comparison"]["matching"], "time");
  assert_eq!(
    v.state["edit"]["comparison"]["reference_sequence"],
    "second"
  );
  for (side, id) in [("a", "second"), ("b", "first")] {
    let frame = &v.state["version_view"][side];
    assert_eq!(frame["sequence_id"], id);
    assert_eq!(frame["tape_ms"], 420);
  }
  v.change(json!({"op":"edit","action":"switch","wipe":{"position":0.37}}));
  assert_eq!(v.state["version_view"]["layout"], "wipe");
  assert!(v.state["view"]["frame_difference"]["mean_abs_rgb"].is_number());
  v.change(json!({"op":"seek","tape_ms":1240}));
  assert_eq!(v.state["version_view"]["a"]["status"], "end");
  assert_eq!(v.state["version_view"]["a"]["held"], true);
  assert_eq!(v.state["version_view"]["b"]["held"], false);
  assert_eq!(v.state["version_view"]["layout"], "split");
  assert_eq!(v.state["edit"]["comparison"]["layout"], "wipe");
  assert!(v.state["view"]["frame_difference"].is_null());
  assert_eq!(v.state["version_view"]["last_common_ms"], 833);
  v.change(json!({"op":"test_monitor","control":"version-common-end"}));
  assert_eq!(v.state["tape_ms"], 833);
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["version_view"]["layout"], "wipe");
  assert_eq!(v.state["version_view"]["a"]["status"], "matched");
  assert_eq!(v.state["version_view"]["b"]["tape_ms"], 833);
  assert!(v.state["view"]["frame_difference"]["mean_abs_rgb"].is_number());
  v.change(json!({"op":"seek","tape_ms":520}));
  assert_eq!(v.state["version_view"]["a"]["held"], false);
  assert_eq!(v.state["version_view"]["layout"], "wipe");
  assert_eq!(v.state["edit"]["comparison"]["wipe"]["position"], 0.37);
  assert!(v.state["view"]["frame_difference"]["mean_abs_rgb"].is_number());
  v.change(json!({"op":"edit","action":"switch","side":"a","layout":"wipe"}));
  assert_eq!(v.state["sequence_id"], "second");
  assert_eq!(
    v.state["view"]["media_pool_origin"]["sequence_id"],
    "second"
  );
  assert_eq!(v.state["view"]["media_pool_origin"]["side"], "a");
  assert_eq!(v.state["view"]["return_target"]["sequence_id"], "first");
  assert_eq!(v.state["view"]["return_target"]["tape_ms"], 420);
  let pair = v.state["version_view"].clone();
  assert!(documents(&root) == before);
  v.change(
    json!({"op":"trim","target_sequence":"second","if_revision":1,
    "shots":[{"shot_id":"first-shot-id","start_ms":2200}]}),
  );
  assert_eq!(v.state["version_view"], pair);
  let saved = snapshot(&v);
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["version_view"], pair);
  v.change(json!({"op":"notes","action":"add","text":"Check the reference"}));
  let listed = v.call(json!({"op":"notes","action":"list"}));
  let note = &listed["data"][0];
  assert_eq!(note["original_sequence_id"], "second");
  assert_eq!(note["original_revision"], 1);
  assert_eq!(note["original_timeline_ms"], 520);
  v.change(json!({"op":"edit","action":"return"}));
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["tape_ms"], 420);
  v.change(compare);
  check(&v, 2, 1);
  v.change(json!({"op":"edit","action":"return"}));
  v.change(sequence("second"));
  // Trimming 80 ms off the front preserves the parked source frame.
  assert_eq!(v.state["tape_ms"], 80);
  assert_eq!(v.state["source_ms"], 2280);
  assert_eq!(v.timeline()["shots"][0]["start_ms"], 2200);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks the monitor and scrollable timeline on a small display"]
fn comparing_a_layered_cut_keeps_both_pictures_in_view() {
  let (_dir, root) = fixture();
  narrow_session(&root);
  let mut v = Viewer::launch_with(&root, ARGS);
  let tracks = (0..4)
    .map(|i| {
      json!({
        "id":format!("track-{i}"),
        "placements":[{"id":format!("detail-{i}"),"start_ms":80,"end_ms":810,
          "source":{"kind":"clip","clip_id":"outro"}}]
      })
    })
    .collect::<Vec<_>>();
  v.change(
    json!({"op":"scene","action":"apply","edits":[{"action":"replace","scene":{"tracks":tracks}}]}),
  );
  v.change(json!({"op":"seek","tape_ms":360}));
  let before = documents(&root);
  v.change(json!({"op":"edit","action":"compare_timeline","reference_sequence":"second"}));
  check(&v, 1, 2);
  let top = v.capture();
  let y = play_button_y(&v, &top);
  assert!(
    y > 250,
    "Comparison left no space for the pictures at y={y}"
  );
  assert!(v.state["view"]["frame_difference"]["mean_abs_rgb"].is_number());
  let click = |name| json!({"op":"test_monitor","control":name});
  v.change(click("pair-tracks-down"));
  let bottom = v.capture();
  assert_eq!(play_button_y(&v, &bottom), y);
  assert!(
    top
      .rows()
      .zip(bottom.rows())
      .skip(y as usize + 25)
      .any(|(a, b)| a.ne(b))
  );
  v.change(click("pair-tracks-up"));
  v.change(click("scene-track-first"));
  assert_eq!(v.state["tape_ms"], 80);
  v.change(json!({"op":"edit","action":"switch","side":"a"}));
  assert_eq!(play_button_y(&v, &v.capture()), y);
  v.change(json!({"op":"edit","action":"return"}));
  assert_eq!(v.state["tape_ms"], 360);
  assert!(documents(&root) == before);
}

#[test]
#[ignore = "returns through comparison and preview with guarded requests on a private socket"]
fn return_targets_follow_the_parked_edit_and_reject_stale_exits() {
  let (_dir, root) = fixture();
  let mut v = changes(&root);
  v.change(json!({"op":"view","media_pool":true,"library_scope":"program"}));
  v.change(json!({"op":"timeline_marks","action":"shot"}));
  let marks = v.state["timeline_marks"].clone();
  assert!(v.state["view"]["return_target"].is_null());
  assert_eq!(v.state["view"]["media_pool_origin"]["revision"], 3);
  let before = documents(&root);
  v.change(json!({"op":"history","action":"preview","revision":2,"sequence_id":"first"}));
  let target = v.state["view"]["return_target"].clone();
  assert_eq!(target["kind"], "working");
  assert_eq!(target["sequence_id"], "first");
  assert_eq!(target["draft"], true);
  assert_eq!(target["revision"], 3);
  assert!(target["version"].is_null());
  assert_eq!(target["tape_ms"], 800);
  assert_eq!(target["monitor"], "program");
  assert_eq!(v.state["view"]["media_pool_origin"]["preview"], true);
  assert_eq!(v.state["view"]["media_pool_origin"]["revision"], 2);
  v.change(json!({"op":"seek","tape_ms":420}));
  v.change(monitor("framing_follow"));
  v.change(pair(1));
  let nested = v.state["view"]["return_target"].clone();
  assert_eq!(nested["kind"], "preview");
  assert_eq!(nested["revision"], 2);
  assert_eq!(nested["draft"], false);
  assert_eq!(nested["monitor"], "framing_follow");
  assert_eq!(nested["tape_ms"], 420);
  assert_eq!(v.state["view"]["media_pool_origin"]["side"], "b");
  assert_eq!(v.state["view"]["media_pool_origin"]["revision"], 2);
  v.reject(target["request"].clone());
  v.change(json!({"op":"edit","action":"switch","side":"a","matching":"time"}));
  assert_eq!(v.state["view"]["media_pool_origin"]["side"], "a");
  assert_eq!(v.state["view"]["media_pool_origin"]["revision"], 1);
  v.change(json!({"op":"view","library_scope":"all"}));
  assert!(v.state["view"]["media_pool_origin"].is_null());
  v.change(json!({"op":"seek","tape_ms":540}));
  assert_eq!(v.state["view"]["return_target"], nested);
  v.change(nested["request"].clone());
  v.reject(nested["request"].clone());
  assert_eq!(v.state["tape_ms"], 420);
  assert_eq!(v.state["effects"]["view"], "framing_follow");
  assert_eq!(v.state["view"]["return_target"], target);
  v.change(sequence("second"));
  v.reject(target["request"].clone());
  v.change(sequence("first"));
  assert_eq!(v.state["edit"]["preview_revision"], 2);
  v.change(target["request"].clone());
  v.reject(target["request"].clone());
  assert!(v.state["view"]["return_target"].is_null());
  assert_eq!(v.state["tape_ms"], 800);
  assert_eq!(v.state["timeline_marks"], marks);
  assert_eq!(v.state["edit"]["can_undo"], true);
  v.change(pair(1));
  v.reject(nested["request"].clone());
  let working = v.state["view"]["return_target"]["request"].clone();
  v.change(working.clone());
  v.reject(working.clone());
  v.change(pair(2));
  v.reject(working);
  v.change(v.state["view"]["return_target"]["request"].clone());
  assert!(documents(&root) == before);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "clicks the project bar and Escape without opening history or changing the edit"]
fn working_return_is_reachable_with_the_inspector_hidden() {
  let (_dir, root) = fixture();
  let mut v = changes(&root);
  let click = |name| json!({"op":"test_monitor","control":name});
  v.change(json!({"op":"view","inspector":false}));
  let before = documents(&root);
  for control in ["return-working-cut", "key-escape"] {
    v.change(json!({"op":"history","action":"preview","sequence_id":"first","revision":1}));
    v.change(json!({"op":"seek","tape_ms":410}));
    assert_eq!(v.state["view"]["visible_panels"]["inspector"], false);
    let _ = v.capture();
    v.change(click(control));
    assert_eq!(v.state["sequence_id"], "first");
    assert!(v.state["edit"]["preview_revision"].is_null());
    assert!(v.state["view"]["return_target"].is_null());
    assert_eq!(v.state["tape_ms"], 800);
    assert_eq!(v.state["edit"]["can_undo"], true);
  }
  assert!(documents(&root) == before);
}

#[test]
#[ignore = "avoids replacing an unseen working change and mislabeled A/B snapshots"]
fn returning_after_a_background_edit_requires_the_new_destination() {
  let (_dir, root) = fixture();
  let mut v = changes(&root);
  v.change(json!({"op":"view","library_scope":"program"}));
  v.change(pair(1));
  let old = v.state["view"]["return_target"]["request"].clone();
  v.change(
    json!({"op":"trim","target_sequence":"first","if_revision":3,
    "shots":[{"shot_id":"second-shot-id","start_ms":1520}]}),
  );
  assert_eq!(v.state["view"]["return_target"]["revision"], 4);
  assert_eq!(v.state["view"]["media_pool_origin"]["revision"], 3);
  v.reject(old);
  let fresh = v.state["view"]["return_target"]["request"].clone();
  let mut wrong = fresh.clone();
  wrong["action"] = json!("discard");
  v.reject(wrong);
  v.change(fresh);
  assert_eq!(v.timeline()["shots"][2]["start_ms"], 1520);
  assert_eq!(v.state["edit"]["can_undo"], true);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "seeks both revision pictures from the compact rail in a hidden narrow viewer"]
fn compact_timeline_keeps_both_revisions_and_the_working_position() {
  let (_dir, root) = fixture();
  narrow_session(&root);
  let mut v = changes(&root);
  let before = documents(&root);
  let click = |name| json!({"op":"test_monitor","control":name});
  v.change(pair(1));
  check(&v, 1, 3);
  v.change(click("timeline-panel-toggle"));
  assert_eq!(v.state["view"]["timeline_collapsed"], true);
  v.change(click("tape-navigator"));
  check(&v, 1, 3);
  assert_eq!(v.state["tape_ms"], 560);
  assert!(v.state["view"]["frame_difference"]["mean_abs_rgb"].is_number());
  v.change(click("key-t"));
  assert_eq!(v.state["view"]["timeline_collapsed"], false);
  v.change(click("key-t"));
  assert_eq!(v.state["view"]["timeline_collapsed"], true);
  v.change(json!({"op":"edit","action":"return"}));
  assert_eq!(v.state["tape_ms"], 800);
  assert_eq!(v.state["edit"]["history"]["head"], 3);
  assert!(before == documents(&root));
}
