use super::*;

fn object(app: &Hidden, id: &str) -> Result<Value> {
  Ok(app.send(json!({"op":"object","id":id}))?["object"].clone())
}

fn stage(app: &Hidden, shot: &str) -> Result<Value> {
  let mut raw = object(app, "crossing")?;
  raw["kind"] = json!("scene_3d");
  let mut film = object(app, shot)?;
  film["source"] = json!("studio");
  let start = app.ready()?;
  let edit = app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"create","id":"studio","name":"Alpine crossing","object":raw},
    {"op":"replace","id":shot,"object":film}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"history_panel","open":false}))?;
  app.ready()
}

fn gap(app: &Hidden, label: &str) -> Result<Value> {
  app.send(json!({"op":"inspect_input","id":"studio","at":Time::millis(125)}))?;
  let stage = app.capture_layout(label)?;
  assert_eq!(stage["a_gap"], "no_source");
  assert_eq!(stage["source"], "studio");
  assert!(stage["shown_compare_input"].is_null());
  assert!(stage["comparison_error"].is_null());
  assert_eq!(
    stage["inspector_rows"]["links"]["gap-back-shot"].is_array(),
    stage["shown_shot_return"].is_object()
  );
  Ok(stage)
}

#[test]
fn compare_the_shot_above_a_missing_scene_at_its_parked_time() -> Result<()> {
  let (_tmp, project, app) = fixture("back-to-shot", 860, 560)?;
  let first = stage(&app, "wide")?;
  let docs = documents(&project)?;
  let t = Time::millis;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  app.send(seek(5, 1))?;
  key("3")?;
  let mark =
    || app.send(json!({"op":"motion_point","scene":"studio","layer":"cabin","uv":[0.4,0.47]}));
  mark()?;
  let ready = |v: &Value| {
    path_ready(v)
      && v["motion_trails"]["a"]["marked"] == true
      && v["motion_trails"]["b"]["marked"] == true
  };
  let pair = app.wait(ready)?;
  let stage = gap(&app, "from-sequence")?;
  // The replacement exists only in B. Its own sample can lead to
  // a different time than the parked return above the gap in A.
  assert_eq!(stage["source_context"]["change"], "only_in_b");
  assert_eq!(stage["source_context"]["target"]["at"], json!(t(2625)));
  let route = &stage["shown_shot_return"];
  assert_eq!(
    route,
    &json!({"id":"film","at":t(5000),"placement":"valley","shot":"wide","a_source":"crossing","b_source":"studio","a_shot_at":t(2500),"b_shot_at":t(2500)})
  );
  app.send(seek(1, 1))?;
  assert_eq!(&app.ready()?["shown_shot_return"], route);
  app.press_control("gap-back-shot")?;
  let back = app.wait(ready)?;
  assert!(back["source"].is_null() && back["a_gap"].is_null());
  assert_eq!(back["at"], pair["at"]);
  assert_eq!(back["motion_trails"], pair["motion_trails"]);
  app.capture("returned")?;

  app.send(json!({"op":"select_source","id":"wide","at":t(750)}))?;
  key("3")?;
  mark()?;
  let wide = app.wait(ready)?;
  // Three quarters of a second is between the 30 Hz path samples.
  // Changing the selection before the new surface arrives must not
  // insert that time permanently into either overview.
  for side in ["a", "b"] {
    assert_eq!(wide["motion_trails"][side]["samples"], 105);
    assert_eq!(wide["motion_trails"][side]["exact"]["at"], json!(t(750)));
  }
  let stage = gap(&app, "from-shot")?;
  let route = &stage["shown_shot_return"];
  assert_eq!(route["id"], "wide");
  assert!(route["placement"].is_null());
  assert_eq!(route["at"], json!(t(750)));
  app.press_control("gap-back-shot")?;
  let back = app.wait(ready)?;
  assert_eq!(back["source"], "wide");
  assert_eq!(back["at"], wide["at"]);
  assert_eq!(back["motion_trails"], wide["motion_trails"]);
  assert_eq!(back["sequence_at"], pair["at"]);

  // A different parent cannot borrow the sequence's parked placement.
  app.send(json!({"op":"select_source","id":"detail","at":t(500)}))?;
  let other = gap(&app, "unrelated")?;
  assert!(other["shown_shot_return"].is_null());
  assert_eq!(other["token"], first["token"]);
  assert_eq!(documents(&project)?, docs);

  // A live shot replacement can retire the link while this input stays open.
  app.send(json!({"op":"select_source","id":"wide","at":t(750)}))?;
  let old = gap(&app, "before-update")?;
  assert!(old["shown_shot_return"].is_object());
  let mut wide = object(&app, "wide")?;
  wide["source"] = json!("crossing");
  let changed = app.send(json!({"op":"apply","token":first["token"],"edits":[
    {"op":"replace","id":"wide","object":wide}
  ]}))?;
  app.wait(|v| v["token"] == changed["token"])?;
  let new = app.capture_layout("after-update")?;
  assert_eq!(new["source"], "studio");
  assert_eq!(new["source_context"]["matches"], 0);
  assert!(new["inspector_rows"]["links"]["matching-shot"].is_null());
  assert!(
    new["shown_shot_return"].is_null() && new["inspector_rows"]["links"]["gap-back-shot"].is_null()
  );
  app.quit()
}

#[test]
fn return_to_a_filmed_clip_using_its_trim_and_not_the_scene_time() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_composition(&project)?;
  let out = capture_directory("back-to-clip")?;
  let app = Hidden::open(&dir, &project, 1400, 830, &out)?;
  stage(&app, "detail")?;
  let docs = documents(&project)?;
  let t = Time::millis;
  app.send(json!({"op":"select_source","id":"near-view","at":t(500)}))?;
  let view = gap(&app, "filmed")?;
  let parent = &view["shown_shot_return"];
  assert_eq!(parent["id"], "near-view");
  assert_eq!(parent["at"], json!(t(500)));
  assert_eq!(parent["shot"], "detail");
  assert_eq!(parent["a_shot_at"], json!(t(750)));
  assert_eq!(parent["b_shot_at"], json!(t(750)));
  let back = app.click_control("gap-back-shot")?;
  assert_eq!(back["source"], "near-view");
  assert_eq!(back["at"], json!(t(500)));
  assert_eq!(
    back["shown_filming"]["a"],
    json!({"shot":"detail","at":t(750)})
  );
  assert_eq!(back["shown_filming"]["b"], back["shown_filming"]["a"]);
  assert_eq!(documents(&project)?, docs);
  app.quit()
}

#[test]
fn compare_only_a_contributing_use_of_the_same_shot() -> Result<()> {
  let (_tmp, project, app) = fixture("back-to-join", 1080, 700)?;
  let base = stage(&app, "wide")?;
  let overlap = app.send(crate::transitions::overlap(&base["token"]))?;
  app.wait(|v| v["token"] == overlap["token"])?;
  app.send(json!({"op":"compare_by","mode":"placement"}))?;
  app.send(seek(3, 2))?;
  let parked = app.ready()?;
  assert_eq!(parked["transition"]["progress"], 0.);
  let start = gap(&app, "first-frame")?;
  assert!(start["shown_shot_return"].is_null());
  app.send(json!({"op":"source_back"}))?;
  app.send(seek(2, 1))?;
  let active = gap(&app, "half")?;
  assert_eq!(
    active["shown_shot_return"]["a_shot_at"],
    json!(Time::millis(500))
  );
  assert_eq!(
    active["shown_shot_return"]["b_shot_at"],
    json!(Time::millis(500))
  );
  app.click_control("gap-back-shot")?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  let prior = gap(&app, "time")?;
  assert!(prior["shown_shot_return"].is_null());
  app.send(json!({"op":"source_back"}))?;
  // The clock now reaches this shot in both sequences, but the earlier
  // edit has no placement with the new ID.
  let mut film = object(&app, "film")?;
  film["shots"][1]["id"] = json!("other-use");
  film["shots"][2]["transition"]["from"] = json!("other-use");
  let other = app.send(json!({"op":"apply","token":overlap["token"],"edits":[
    {"op":"replace","id":"film","object":film}
  ]}))?;
  app.wait(|v| v["token"] == other["token"])?;
  let bytes = documents(&project)?;
  app.send(seek(4, 1))?;
  let pair = app.ready()?;
  assert_eq!(pair["alignment"], "timeline");
  assert_eq!(pair["placement"], "other-use");
  assert_eq!(pair["a_placement"], "valley");
  let apart = gap(&app, "different-use")?;
  assert!(apart["shown_shot_return"].is_null());
  assert_eq!(documents(&project)?, bytes);
  app.quit()
}
