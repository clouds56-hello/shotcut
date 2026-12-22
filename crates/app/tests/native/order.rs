use super::*;
use review_core::Time;

fn update(app: &Hidden, edits: Value) -> Result<Value> {
  let changed = app.send(json!({"op":"apply","token":app.view()?["token"],"edits":edits}))?;
  app.wait(|v| v["token"] == changed["token"])?;
  app.ready()
}

fn rows(v: &Value) -> &[Value] {
  v["shot_order"]["rows"].as_array().expect("shot order open")
}

fn placement<'a>(v: &'a Value, id: &str) -> &'a Value {
  rows(v)
    .iter()
    .find(|r| r["placement"] == id)
    .unwrap_or_else(|| panic!("missing {id} in {:?}", rows(v)))
}

fn assembly(ids: &[&str]) -> Value {
  let shots: Vec<_> = ids
    .iter()
    .map(|id| json!({"id":id,"shot":"opening"}))
    .collect();
  json!({"kind":"sequence","frame_duration":Time::millis(40),"size":{"width":640,"height":360},"shots":shots})
}

#[test]
fn opening_shot_order_keeps_the_clock_and_the_filtered_collection() -> Result<()> {
  let (_tmp, project, app) = fixture("shot-order", 860, 560)?;
  app.ready()?;
  update(&app, json!(shortlist::selections()))?;
  app.send(json!({"op":"scope","scope":"clips"}))?;
  app.send(seek(13, 4))?;
  app.ready()?;
  app.send(json!({"op":"key_test","key":"cmd-f"}))?;
  app.send(json!({"op":"text_test","text":"turn"}))?;
  app.send(json!({"op":"key_test","key":"enter"}))?;
  app.wait(|v| v["library_size"] == 204)?;
  app.send(json!({"op":"scroll_test","at":[80,235],"delta":-2317.}))?;
  let parked =
    app.wait(|v| v["library_start"].as_u64().is_some_and(|i| i > 20) && v["pending"] == 0)?;
  let saved = documents(&project)?;
  assert!(parked["shot_order"].is_null());
  assert!(
    app
      .send(json!({"op":"shot_order","open":true,"side":"a"}))
      .is_err()
  );
  let unavailable = app.view()?;
  assert!(unavailable["shot_order"].is_null());
  assert_eq!(unavailable["library_first"], parked["library_first"]);
  assert_eq!(unavailable["at"], parked["at"]);
  let start = app.click_control("order-b")?;
  assert_eq!(start["at"], parked["at"]);
  assert_eq!(start["presented"], parked["presented"]);
  assert_eq!(start["shot_order"]["count"], 3);
  assert_eq!(start["shot_order"]["active"], "valley");
  let poster = placement(&start, "valley").clone();
  assert_eq!(poster["number"], 2);
  app.capture("compact")?;
  let shown = app.click_control("order-picture-1")?;
  assert_eq!(shown["placement"], "valley");
  assert_eq!(shown["at"], poster["at"]);
  assert_eq!(shown["camera_zoom"], poster["zoom"]);
  assert_eq!(shown["timeline_speed"], poster["speed"]);
  assert_eq!(shown["timeline_holding"], poster["holding"]);
  assert_eq!(shown["shot_order"]["side"], "b");
  let inputs = app.click_control("frame-inputs")?;
  assert!(inputs["shot_order"].is_null());
  assert_eq!(inputs["frame_inputs"]["rows"][0]["id"], poster["shot"]);
  let again = app.click_control("frame-inputs")?;
  assert_eq!(again["shot_order"]["active"], "valley");
  let restored = app.click_control("order-close")?;
  assert_eq!(restored["at"], shown["at"]);
  for field in [
    "token",
    "scope",
    "library_start",
    "library_first",
    "library_offset",
    "library_filter",
    "library_query",
  ] {
    assert_eq!(restored[field], parked[field], "{field}");
  }
  app.send(json!({"op":"library_panel","open":false}))?;
  app.send(json!({"op":"shot_order","open":true}))?;
  let start = app.ready()?;
  assert!(start["shot_order"].is_object());
  app.send(json!({"op":"key_test","key":"escape"}))?;
  let closed = app.ready()?;
  assert!(closed["shot_order"].is_null());
  assert_eq!(closed["library"], false);
  assert_eq!(documents(&project)?, saved);
  app.quit()
}

#[test]
fn repeated_shots_follow_their_own_positions_across_a_reorder_and_history() -> Result<()> {
  let (_tmp, project, app) = fixture("ordered-history", 1400, 890)?;
  app.ready()?;
  let t = Time::millis;
  let mut old = assembly(&["first", "last"]);
  old["shots"][1]["transition"] = json!({"from":"first","duration":t(500)});
  let added = update(
    &app,
    json!([{"op":"create","id":"repeat","name":"Second take","object":old}]),
  )?;
  let published = app
    .send(json!({"op":"publish","token":added["token"],"branch":"main","message":"Two angles"}))?;
  app.wait(|v| v["token"] == published["token"])?;
  app.send(json!({"op":"select_sequence","id":"repeat"}))?;
  app.ready()?;
  let start = app.click_control("order-b")?;
  assert_eq!(rows(&start).len(), 2);
  let second = placement(&start, "last");
  assert_eq!(second["start"], json!(t(2000)));
  assert_eq!(second["at"], json!(t(3480)));
  let join = app.click_control("order-start-1")?;
  assert_eq!(join["transition"]["inspecting"], "last");
  assert_eq!(join["shot_order"]["active"], "last");
  let first = app.click_control("timeline-outgoing")?;
  assert_eq!(first["shot_order"]["active"], "first");
  app.send(json!({"op":"select_source","id":"cabin","at":t(0)}))?;
  let watching = app.ready()?;
  assert_eq!(watching["source"], "cabin");
  assert_eq!(watching["shot_order"]["active"], "first");
  let live = app.click_control("order-picture-1")?;
  assert!(live["source"].is_null());
  assert_eq!(live["at"], second["at"]);
  assert_eq!(live["placement"], "last");
  let changed = update(
    &app,
    json!([{"op":"replace","id":"repeat","object":assembly(&["last","first"])}]),
  )?;
  assert_eq!(changed["shot_order"]["active"], "last");
  assert_eq!(rows(&changed)[0]["placement"], "last");
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.send(json!({"op":"history_panel","open":false}))?;
  app.ready()?;
  let saved = documents(&project)?;
  assert!(app.view()?["inspector_rows"]["links"]["order-b"].is_array());
  let reference = app.click_control("order-a")?;
  assert_eq!(reference["shot_order"]["side"], "a");
  assert_eq!(rows(&reference)[0]["placement"], "first");
  let earlier = app.click_control("order-picture-1")?;
  assert_eq!(earlier["at"], second["at"]);
  assert_eq!(earlier["placement"], "first");
  assert_eq!(earlier["shot_order"]["active"], "last");
  app.capture("earlier")?;
  app.send(json!({"op":"key_test","key":"escape"}))?;
  let closed = app.wait(|v| v["shot_order"].is_null())?;
  assert_eq!(closed["sides"], 2);
  assert_eq!(closed["at"], earlier["at"]);
  let working = app.click_control("order-b")?;
  assert_eq!(rows(&working)[1]["placement"], "first");
  assert_eq!(working["at"], earlier["at"]);
  assert_eq!(documents(&project)?, saved);
  app.send(json!({"op":"compare","revision":null}))?;
  app.send(json!({"op":"select_sequence","id":"film"}))?;
  app.send(seek(15, 4))?;
  app.ready()?;
  update(&app, json!([{"op":"remove","id":"repeat"}]))?;
  let saved = documents(&project)?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"visit_reference","sequence":"repeat","at":t(2250)}))?;
  app.send(json!({"op":"history_panel","open":false}))?;
  let alone = app.wait(|v| v["shot_order"]["side"] == "a" && v["ready"] == true)?;
  assert_eq!(alone["shot_order"]["count"], 2);
  assert!(!alone["inspector_rows"]["links"]["order-b"].is_array());
  let viewed = app.click_control("order-picture-0")?;
  assert_eq!(viewed["at"], placement(&start, "first")["at"]);
  assert_eq!(viewed["reference_only"], true);
  app.capture("only-a")?;
  app.send(json!({"op":"compare","revision":null}))?;
  let returned = app.wait(|v| v["shot_order"]["side"] == "b" && v["ready"] == true)?;
  assert_eq!(returned["sequence"], "film");
  assert_eq!(returned["at"], json!(t(3750)));
  assert_eq!(returned["shot_order"]["active"], "valley");
  assert_eq!(documents(&project)?, saved);
  app.quit()
}

#[test]
fn browsing_a_long_cut_preserves_the_top_placement_and_can_rejoin_playback() -> Result<()> {
  let (_tmp, project, app) = fixture("order-follow", 1240, 800)?;
  app.ready()?;
  let keys: Vec<_> = (0..60).map(|i| format!("pass-{i}")).collect();
  let mut ids: Vec<_> = keys.iter().map(String::as_str).collect();
  update(
    &app,
    json!([{"op":"create","id":"passes","name":"Line study","object":assembly(&ids)}]),
  )?;
  app.send(json!({"op":"select_sequence","id":"passes"}))?;
  app.send(seek(101, 1))?;
  app.ready()?;
  app.send(json!({"op":"shot_order","open":true}))?;
  let first = app.wait(|v| v["inspector_rows"]["links"]["order-picture-40"].is_array())?;
  assert_eq!(first["shot_order"]["active"], "pass-40");
  assert!(rows(&first).len() < 11);
  app.send(json!({"op":"scroll_test","at":[82,232],"delta":-865.}))?;
  let scrolled = app.wait(|v| {
    v["shot_order"]["following"] == false
      && rows(v)
        .first()
        .is_some_and(|r| r["number"].as_u64().is_some_and(|i| i > 45))
  })?;
  let row = &rows(&scrolled)[0];
  let anchor = row["placement"].clone();
  let number = row["number"].as_u64().unwrap();
  app.send(seek(11, 4))?;
  let paused = app.ready()?;
  assert_eq!(rows(&paused)[0]["placement"], anchor);
  assert_eq!(paused["shot_order"]["active"], "pass-1");
  app.capture("manual")?;
  let title = "A very long name for a repeated view of the valley at sunrise";
  let named = update(&app, json!([{"op":"rename","id":"opening","name":title}]))?;
  assert_eq!(rows(&named)[0]["placement"], anchor);
  assert!(rows(&named).iter().all(|r| r["name"] == title));
  app.capture("renamed")?;
  ids.insert(0, "insert");
  update(
    &app,
    json!([{"op":"replace","id":"passes","object":assembly(&ids)}]),
  )?;
  let retained = app.wait(|v| {
    rows(v)
      .first()
      .is_some_and(|r| r["placement"] == anchor && r["number"] == number + 1)
  })?;
  let docs = documents(&project)?;
  assert_eq!(retained["shot_order"]["active"], "pass-1");
  let current = app.click_control("order-follow")?;
  assert_eq!(current["shot_order"]["following"], true);
  assert_eq!(current["at"], retained["at"]);
  assert_eq!(placement(&current, "pass-1")["number"], 3);
  app.capture("following")?;
  let started = app.send(json!({"op":"play"}))?;
  let close = app.send(json!({"op":"shot_order","open":false}))?;
  let reopen = app.send(json!({"op":"shot_order","open":true}))?;
  for v in [close, reopen] {
    assert_eq!(v["playing"], true);
    assert_eq!(v["clock_generation"], started["clock_generation"]);
  }
  app.send(json!({"op":"pause"}))?;
  assert_eq!(documents(&project)?, docs);
  app.quit()
}
