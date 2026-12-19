use super::*;

fn click(v: &mut Viewer, control: &str) {
  v.change(json!({"op":"test_monitor","control":control}));
}

fn insert(v: &mut Viewer, root: &Path) {
  let frames = super::continuity::artwork(v, root);
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"art"},
    {"action":"insert","track":"art","placement":{"id":"paper","start_ms":100,"end_ms":433,
       "source":frames,"surface":{"pose":{"opacity":0.0}}}},
    {"action":"insert","track":"art","placement":{"id":"ink","start_ms":600,"end_ms":940,
       "source":frames,"time":{"keys":[{"time_ms":0,"source_ms":300},{"time_ms":300,"source_ms":0}]}}}
  ]}));
}

fn wait_checks(v: &mut Viewer, mut q: Value) -> Value {
  let until = Instant::now() + Duration::from_secs(16);
  q["op"] = json!("storyboard");
  q["action"] = json!("checks");
  loop {
    let mut r = v.call(q.clone());
    assert_eq!(r["state"]["revision"], v.state["revision"]);
    if r["data"]["status"] == "ready" {
      v.wait_for(v.state["revision"].as_u64().unwrap());
      return r["data"].take();
    }
    assert!(
      Instant::now() < until && matches!(r["data"]["status"].as_str(), Some("scanning" | "queued")),
      "{}",
      r["data"]
    );
    thread::sleep(Duration::from_millis(30));
  }
}

#[test]
#[ignore = "checks only the requested shot, then the filtered list across a split input"]
fn check_visible_shots_seek_the_exact_change_then_return_to_the_same_board() {
  let (_d, root, mut v) = fixture();
  insert(&mut v, &root);
  v.change(json!({"op":"view","inspector":false}));
  v.change(json!({"op":"seek","tape_ms":100}));
  click(&mut v, "project-shots");
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  let session = v.call(json!({"op":"session"}))["data"].clone();
  let prior = v.call(json!({"op":"storyboard","action":"list"}))["data"].clone();
  click(&mut v, "shots-check-one");
  let a = wait_checks(&mut v, json!({"shot_id":"first-shot-id"}));
  assert_eq!(a["totals"]["inputs"], 2);
  assert_eq!(a["inputs"][1]["placement_id"], "paper");
  assert_eq!(a["inputs"][1]["changes"][0]["start_ms"], 133);
  assert_eq!(a["inputs"][1]["changes"].as_array().unwrap().len(), 2);
  assert_eq!(v.state["tape_ms"], 100);
  assert!(v.state["view"]["layer_comparison"].is_null());
  assert_eq!(v.call(json!({"op":"session"}))["data"], session);
  assert_eq!(
    v.call(json!({"op":"storyboard","action":"list"}))["data"],
    prior
  );
  click(&mut v, "shots-cue-0");
  assert_eq!(v.state["tape_ms"], 133);
  assert_eq!(v.state["view"]["layer_comparison"], "art");
  click(&mut v, "shift-shots-cue-0");
  assert_eq!(v.state["tape_ms"], 233);
  click(&mut v, "key-escape");
  click(&mut v, "shots-check-1");
  assert_eq!(v.state["tape_ms"], 133);
  assert_eq!(v.state["view"]["layer_comparison"], "art");
  click(&mut v, "shots-local-next");
  assert_eq!(v.state["tape_ms"], 233);
  click(&mut v, "key-escape");
  v.change(json!({"op":"view","library_query":"#2"}));
  click(&mut v, "shots-check-visible");
  let b = wait_checks(&mut v, json!({"shot_id":"cutaway"}));
  assert_eq!(b["totals"]["inputs"], 5);
  assert_eq!(b["inputs"][1]["changes"].as_array().unwrap().len(), 1);
  assert_eq!(b["inputs"][1]["changes"][0]["kind"], "transparent");
  assert_eq!(b["inputs"][1]["changes"][0]["start_ms"], 366);
  assert_eq!(b["inputs"][2]["placement_id"], "ink");
  assert_eq!(b["inputs"][2]["changes"][0]["start_ms"], 633);
  assert_eq!(v.state["view"]["storyboard"]["count"], 1);
  assert_eq!(v.state["tape_ms"], 233);
  for (control, at) in [
    ("shots-changes-next", 366),
    ("shots-changes-next", 633),
    ("shift-shots-changes-next", 366),
  ] {
    click(&mut v, control);
    assert_eq!(v.state["tape_ms"], at);
    assert_eq!(v.state["view"]["storyboard"]["shot_id"], "cutaway");
    assert_eq!(v.state["view"]["library_query"], "#2");
  }
  click(&mut v, "shift-shots-changes-next");
  assert!((320..920).contains(&v.state["tape_ms"].as_u64().unwrap()));
  click(&mut v, "key-escape");
  click(&mut v, "option-shots-check-visible");
  assert!(v.state["view"]["storyboard"]["checks"].is_null());
  assert_eq!(v.state["view"]["storyboard"]["count"], 1);
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["edit"]["history"], history);
}

#[test]
#[ignore = "the agent can check a parked cut while reviewing a different input in the current cut"]
fn check_parked_sequence_isolated_from_the_open_layer_and_replaced_on_edit() {
  let (_d, root, mut v) = fixture();
  insert(&mut v, &root);
  let timeline = v.timeline();
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  click(&mut v, "project-shots");
  click(&mut v, "shots-check-0");
  let active = super::continuity::ready(&mut v, None);
  let session = v.call(json!({"op":"session"}))["data"].clone();
  let history = v.state["edit"]["history"].clone();
  for q in [
    json!({"action":"check"}),
    json!({"action":"check","all":true,"shot_id":"cutaway"}),
    json!({"action":"check","shot_id":"missing"}),
    json!({"action":"checks","shot_id":"cutaway","limit":5}),
    json!({"action":"checks","limit":0}),
    json!({"action":"checks","limit":501}),
  ] {
    let mut cmd = q;
    cmd["op"] = json!("storyboard");
    cmd["target_sequence"] = json!("first");
    v.reject(cmd);
  }
  let start = json!({"op":"storyboard","action":"check","target_sequence":"first","all":true});
  assert_eq!(
    v.call(start.clone())["data"]["timeline_id"],
    timeline["timeline_id"]
  );
  let one = super::continuity::ready(
    &mut v,
    Some(
      json!({"op":"scene","action":"continuity","placement_id":"paper","target_sequence":"first"}),
    ),
  );
  assert_eq!(one["changes"].as_array().unwrap().len(), 3);
  let parked = wait_checks(
    &mut v,
    json!({"target_sequence":"first","offset":1,"limit":1}),
  );
  assert_eq!(parked["total"], 3);
  assert_eq!(parked["shots"].as_array().unwrap().len(), 1);
  assert_eq!(parked["shots"][0]["number"], 2);
  assert_eq!(parked["shots"][0]["shot_id"], "cutaway");
  assert_eq!(parked["totals"]["pending"], 0);
  assert_eq!(parked["totals"]["unavailable"], 0);
  assert_eq!(v.call(start)["data"]["status"], "ready");
  assert_eq!(v.state["view"]["layer_continuity"], active);
  assert!(v.state["view"]["storyboard"]["checks"].is_null());
  assert_eq!(v.call(json!({"op":"session"}))["data"], session);
  assert_eq!(v.state["edit"]["history"], history);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(v.timeline(), timeline);
  assert_eq!(
    v.call(json!({"op":"storyboard","action":"checks"}))["data"]["totals"],
    parked["totals"]
  );
  v.change(
    json!({"op":"scene","action":"apply","edits":[{"action":"primary","patch":{"hidden":true}}]}),
  );
  assert_eq!(
    v.call(json!({"op":"storyboard","action":"checks"}))["data"]["status"],
    "idle"
  );
}

#[test]
#[ignore = "playback defers background work and stopping never labels partial checks complete"]
fn check_queue_waits_for_playback_and_can_be_cleared_without_a_seek() {
  let (_d, root, mut v) = fixture();
  insert(&mut v, &root);
  v.change(json!({"op":"seek","tape_ms":0}));
  v.change(json!({"op":"transport","action":"mute","muted":true}));
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  let run = json!({"op":"storyboard","action":"check","all":true});
  let query = json!({"op":"storyboard","action":"checks"});
  v.call(json!({"op":"transport","action":"play"}));
  let queued = v.call(run.clone());
  assert_eq!(queued["state"]["playing"], true);
  assert_eq!(queued["data"]["status"], "deferred");
  assert_eq!(queued["data"]["totals"]["ready"], 0);
  assert_eq!(
    v.call(json!({"op":"storyboard","action":"stop_checks"}))["data"]["status"],
    "idle"
  );
  let paused = v.call(json!({"op":"transport","action":"pause"}));
  v.wait_for(paused["state"]["revision"].as_u64().unwrap());
  assert_eq!(v.call(query.clone())["data"]["total"], 0);
  let at = v.state["tape_ms"].clone();
  v.call(run.clone());
  v.call(json!({"op":"storyboard","action":"clear_checks"}));
  let empty = v.call(query.clone());
  assert_eq!(empty["data"]["total"], 0);
  assert_eq!(empty["data"]["status"], "idle");
  v.call(run);
  let first = wait_checks(&mut v, json!({}));
  let fresh =
    v.call(json!({"op":"storyboard","action":"check","shot_id":"cutaway","refresh":true}));
  assert!(fresh["data"]["totals"]["pending"].as_u64().unwrap() > 0);
  let second = wait_checks(&mut v, json!({}));
  assert_eq!(first, second);
  assert_eq!(v.state["tape_ms"], at);
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["edit"]["history"], history);
}
