use super::*;

fn reverse(shot: &str, source_ms: u64) -> Value {
  json!({"op":"source_viewer","action":"reverse_match","shot_id":shot,
    "source_file":"sample.mp4","source_ms":source_ms})
}

fn reuse(v: &mut Viewer) {
  v.change(json!({"op":"trim","shots":[{"shot_id":"second-shot-id","start_ms":1040}]}));
}

#[test]
#[ignore = "matches source frames against the open timeline and its current trims"]
fn reverse_matching_respects_edits_and_never_picks_a_duplicate() {
  let (_dir, mut v) = setup();
  v.reject(source("matches"));
  v.reject(source("reverse_match"));
  v.change(source("match"));
  let original = v.call(source("matches"));
  assert_eq!(original["state"]["revision"], v.state["revision"]);
  assert_eq!(original["data"]["matches"], v.state["source_matches"]);
  assert_eq!(original["data"]["uses"].as_array().unwrap().len(), 2);
  assert_eq!(
    v.state["source_matches"],
    json!([{"shot":1,"shot_id":"first-shot-id","clip_id":"middle",
    "start_ms":1000,"end_ms":1320,"tape_ms":120}])
  );
  v.change(seek(1320));
  assert_eq!(v.state["source_matches"], json!([]));
  v.reject(source("reverse_match"));
  v.reject(source("mark_match"));
  v.change(seek(1440));
  v.change(source("mark_match"));
  let marked = json!({"start_ms":1440,"end_ms":1880});
  assert_eq!(v.state["source_viewer"]["range"], marked);
  assert_eq!(v.state["tape_ms"], 120);
  v.change(source("reverse_match"));
  assert_eq!(v.state["tape_ms"], 920);
  assert_eq!(v.state["shot_id"], "second-shot-id");
  v.change(seek(1120));
  reuse(&mut v);
  assert_eq!(v.state["source_matches"].as_array().unwrap().len(), 2);
  v.reject(source("reverse_match"));
  v.reject(source("mark_match"));
  v.reject(reverse("first-shot-id", 1140));
  v.reject(reverse("cutaway", 1120));
  v.reject(json!({"op":"source_viewer","action":"reverse_match","source_file":"untouched.MOV","shot_id":"first-shot-id"}));
  v.reject(json!({"op":"source_viewer","action":"reverse_match","shot_id":"first-shot-id","if_timeline":original["data"]["timeline_id"]}));
  v.change(json!({"op":"source_viewer","action":"focus","viewer":"source"}));
  v.change(json!({"op":"timeline_marks","action":"shot"}));
  let before = v.state.clone();
  v.change(reverse("first-shot-id", 1120));
  assert_eq!(v.state["tape_ms"], 120);
  v.change(reverse("second-shot-id", 1120));
  assert_eq!(v.state["tape_ms"], 1000);
  assert_eq!(v.state["shot_id"], "second-shot-id");
  for key in ["source_viewer", "timeline_marks", "edit"] {
    assert_eq!(v.state[key], before[key], "{key}");
  }
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  assert_eq!(v.state["source_matches"], json!([]));
  v.reject(reverse("first-shot-id", 1120));
  v.change(
    json!({"op":"source_viewer","action":"load","source_file":"sample.mp4","source_ms":2400}),
  );
  assert_eq!(v.state["source_matches"][0]["clip_id"], "outro");
  v.change(source("reverse_match"));
  assert_eq!(v.state["tape_ms"], 280);
  v.change(source("hide"));
  assert!(v.state["source_matches"].is_null());
  v.reject(source("matches"));
  v.reject(source("reverse_match"));
}

#[test]
#[ignore = "matches overlapping clip IDs by recording and bounds marks to the loaded clip"]
fn reverse_matching_finds_the_last_picture_of_an_overlapping_clip() {
  let (_dir, mut v) = setup_with(|root| {
    let mut detail: Value =
      serde_json::from_slice(&fs::read(root.join("clips/middle.json")).unwrap()).unwrap();
    detail["segment_id"] = json!("detail");
    detail["start_ms"] = json!(1080);
    detail["end_ms"] = json!(1280);
    fs::write(
      root.join("clips/detail.json"),
      serde_json::to_vec(&detail).unwrap(),
    )
    .unwrap();
  });
  v.change(json!({"op":"source_viewer","action":"load","clip_id":"detail","source_ms":1280}));
  let data = v.call(source("matches"))["data"].clone();
  assert_eq!(data["uses"].as_array().unwrap().len(), 1);
  assert_eq!(data["matches"][0]["clip_id"], "middle");
  assert_eq!(data["matches"][0]["tape_ms"], 279);
  v.change(source("reverse_match"));
  assert_eq!(v.state["tape_ms"], 279);
  v.change(source("mark_match"));
  assert_eq!(
    v.state["source_viewer"]["range"],
    json!({"start_ms":1080,"end_ms":1280})
  );
  v.change(
    json!({"op":"source_viewer","action":"load","source_file":"untouched.MOV","source_ms":1200}),
  );
  assert_eq!(v.call(source("matches"))["data"]["uses"], json!([]));
  v.reject(source("reverse_match"));
}

#[test]
#[ignore = "preserves holds and follows the requested input of a transition"]
fn reverse_matching_uses_the_speed_curve_and_both_dissolve_inputs() {
  let (_dir, mut v) = setup();
  v.change(
    json!({"op":"speed","action":"set_curve","shot_id":"first-shot-id",
    "speed":{"rate":2,"keyframes":[{"source_ms":1160,"hold_ms":160}]}}),
  );
  v.change(
    json!({"op":"transition","action":"set","from":"first-shot-id",
    "to":"cutaway","kind":"dissolve","duration_ms":80}),
  );
  v.change(json!({"op":"seek","tape_ms":187}));
  v.change(source("match"));
  assert_eq!(v.state["source_viewer"]["source_ms"], 1160);
  v.change(source("reverse_match"));
  assert_eq!(v.state["tape_ms"], 187);
  v.change(json!({"op":"seek","tape_ms":900}));
  v.change(source("reverse_match"));
  assert_eq!(v.state["tape_ms"], 80);
  v.change(
    json!({"op":"source_viewer","action":"load","source_file":"sample.mp4","source_ms":220}),
  );
  v.change(source("reverse_match"));
  assert_eq!(v.state["tape_ms"], 260);
  assert_eq!(v.state["shot_id"], "cutaway");
  assert_eq!(v.state["effects"]["view"], "source_incoming");
  v.change(json!({"op":"effects","action":"view","view":"framing_follow"}));
  v.change(seek(1280));
  v.change(source("reverse_match"));
  assert_eq!(v.state["tape_ms"], 300);
  assert_eq!(v.state["effects"]["view"], "framing");
  assert_eq!(v.state["shot_id"], "first-shot-id");
  v.change(clip("intro", 400));
  v.reject(source("matches"));
  v.reject(source("reverse_match"));
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "clicks both match directions, source mark transfer and repeated frame choices"]
fn reverse_matching_follows_icons_keys_and_explicit_choices() {
  let (_dir, mut v) = setup();
  let press = |id: &str| json!({"op":"test_monitor","control":id});
  v.change(press("key-match-viewer"));
  v.change(press("key-mark-match"));
  assert_eq!(
    v.state["source_viewer"]["range"],
    json!({"start_ms":1000,"end_ms":1320})
  );
  v.change(seek(1520));
  v.change(press("reverse-match"));
  assert_eq!(v.state["tape_ms"], 1000);
  assert_eq!(v.state["source_viewer"]["focus"], "timeline");
  v.change(press("match-source-viewer"));
  assert_eq!(v.state["source_viewer"]["focus"], "source");
  v.change(press("mark-source-match"));
  assert_eq!(
    v.state["source_viewer"]["range"],
    json!({"start_ms":1440,"end_ms":1880})
  );
  v.change(seek(1400));
  v.change(press("key-reverse-match"));
  assert_eq!(v.state["tape_ms"], 1000);
  assert_eq!(v.state["source_viewer"]["source_ms"], 1400);
  v.change(seek(1120));
  v.change(press("key-reverse-match"));
  assert_eq!(v.state["tape_ms"], 120);
  reuse(&mut v);
  v.change(press("reverse-match"));
  let menu = |v: &Viewer| v.state["view"]["source_match_menu"].clone();
  assert_eq!(menu(&v), json!({"shot_id":"first-shot-id","mark":false}));
  v.change(press("key-down"));
  assert_eq!(menu(&v)["shot_id"], "second-shot-id");
  assert_eq!(v.state["tape_ms"], 120);
  v.change(press("key-escape"));
  assert!(menu(&v).is_null());
  assert_eq!(v.state["source_viewer"]["visible"], true);
  v.change(press("key-reverse-match"));
  v.change(press("key-end"));
  v.change(press("source-match-choice"));
  assert!(menu(&v).is_null());
  assert_eq!(v.state["shot_id"], "second-shot-id");
  assert_eq!(v.state["tape_ms"], 1000);
  v.change(press("mark-source-match"));
  assert_eq!(menu(&v), json!({"shot_id":"second-shot-id","mark":true}));
  v.change(press("key-home"));
  v.change(press("key-enter"));
  assert_eq!(v.state["tape_ms"], 1000);
  assert_eq!(
    v.state["source_viewer"]["range"],
    json!({"start_ms":1000,"end_ms":1320})
  );
  v.change(
    json!({"op":"source_viewer","action":"match_menu","open":true,"shot_id":"first-shot-id"}),
  );
  assert_eq!(menu(&v)["shot_id"], "first-shot-id");
  v.change(seek(1160));
  assert!(menu(&v).is_null());
  v.change(press("reverse-match"));
  v.change(json!({"op":"trim","shots":[{"shot_id":"second-shot-id","start_ms":1440}]}));
  assert!(menu(&v).is_null());
  assert_eq!(v.state["source_matches"].as_array().unwrap().len(), 1);
}
