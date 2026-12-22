use super::*;

pub(super) fn changed(app: &Hidden, n: usize) -> Result<Value> {
  app.wait(|v| {
    v["ready"] == true
      && v["changes"]["pending"] == false
      && v["changes"]["shots"]["count"] == n
      && v["changes"]["shots"]["error"].is_null()
  })
}

fn visit(placement: &str) -> Value {
  json!({"op":"visit_changed_shot","sequence":"film","placement":placement})
}

#[test]
fn several_components_lead_to_one_shot_without_moving_an_unrelated_playhead() -> Result<()> {
  let (_dir, project, app) = fixture("shot-comparison", 860, 560)?;
  let first = app.ready()?;
  let edit = app.send(json!({"op":"apply","token":first["token"],"edits":[
    {"op":"rename","id":"detail","name":"Close view"},
    {"op":"set_lens","id":"detail","lens":{"focus_distance":3600,"aperture":48}},
    {"op":"set_post","id":"detail","post":[{"kind":"exposure","stops":0.3}]},
    {"op":"set_mix","id":"film","placement":"music","gain":0.4}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  app.send(seek(1, 1))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"history_panel","open":true}))?;
  let start = app.ready()?;
  let copy = documents(&project)?;
  app.send(json!({"op":"compare_base"}))?;
  let view = changed(&app, 1)?;
  assert_eq!(view["at"], start["at"]);
  assert_eq!(view["changes"]["count"], 4);
  let target = &view["changes"]["shots"]["target"];
  assert_eq!(target["placement"], "passengers");
  assert_eq!(target["number"], 3);
  assert_eq!(target["components"], 2);
  assert_eq!(target["active"], false);
  assert_eq!(target["side"], "b");
  assert!(target["previous"].is_null() && target["next"].is_null());
  assert!(app.send(visit("dawn")).is_err());
  assert_eq!(app.ready()?["at"], start["at"]);
  app.capture("before")?;
  let here = app.click_control("changed-shot")?;
  assert_eq!(here["placement"], "passengers");
  assert_eq!(here["a_placement"], "passengers");
  assert_eq!(here["at"], target["at"]);
  assert_eq!(here["alignment"], view["alignment"]);
  assert_eq!(here["mode"], "scene");
  assert_eq!(here["changes"]["shots"]["target"]["active"], true);
  app.send(json!({"op":"lens_curves","open":true}))?;
  app.send(json!({"op":"loop_shot","enabled":true}))?;
  app.send(json!({"op":"fit_shot"}))?;
  app.send(seek(29, 4))?;
  let mid = app.ready()?;
  app.send(visit("passengers"))?;
  let same = app.ready()?;
  for field in [
    "at",
    "zoom",
    "timeline_start",
    "shot_loop",
    "token",
    "mode",
    "sides",
  ] {
    assert_eq!(mid[field], same[field], "{field}");
  }
  app.capture("at-change")?;
  app.send(json!({"op":"shot_order","open":true}))?;
  app.send(seek(4, 1))?;
  app.ready()?;
  let card = app.click_control("order-change-2")?;
  assert_eq!(card["at"], target["at"]);
  assert!(card["inspector_rows"]["links"]["order-change-0"].is_null());
  app.capture("ordered")?;
  app.click_control("first-change")?;
  app.wait(|v| v["changes"]["focus"].is_object() && !v["changes"]["pending"].as_bool().unwrap())?;
  app.click_control("change-list")?;
  assert!(app.ready()?["changes"]["focus"].is_null());
  assert_eq!(copy, documents(&project)?);

  let undo = app.send(json!({"op":"undo","token":edit["token"]}))?;
  app.wait(|v| {
    v["token"] == undo["token"] && v["changes"]["pending"] == false && v["changes"]["count"] == 0
  })?;
  assert!(app.send(visit("passengers")).is_err());
  let redo = app.send(json!({"op":"redo","token":undo["token"]}))?;
  app.wait(|v| v["token"] == redo["token"])?;
  changed(&app, 1)?;
  app.send(json!({"op":"compare","revision":null}))?;
  assert!(app.ready()?["changes"]["shots"].is_null());
  assert!(app.send(visit("passengers")).is_err());
  app.quit()
}

#[test]
fn a_short_insert_targets_its_own_frames_and_ignores_the_next_take_of_the_scene() -> Result<()> {
  let (_dir, project, app) = fixture("shot-insert", 1320, 800)?;
  let old = app.ready()?;
  let t = review_core::Time::millis;
  let mut scene = app.send(json!({"op":"object","id":"crossing"}))?["object"].clone();
  scene["layers"].as_array_mut().unwrap().push(json!({
    "id":"light","source":"summit","span":{"start":t(200),"duration":t(500)},
    "transform":{"width":500,"height":260,"z":200}
  }));
  let edit = app.send(json!({"op":"apply","token":old["token"],"edits":[
    {"op":"rename","id":"detail","name":"Lift view"},
    {"op":"rename","id":"wide","name":"Look for the flash"},
    {"op":"replace","id":"crossing","object":scene}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let bytes = documents(&project)?;
  app.send(seek(8, 1))?;
  app.send(json!({"op":"compare_base"}))?;
  let view = changed(&app, 1)?;
  assert_eq!(view["placement"], "passengers");
  assert_eq!(view["changes"]["shots"]["target"]["placement"], "valley");
  assert!(
    app
      .send(json!({"op":"visit_changed_shot","sequence":"film","placement":"valley","side":"a"}))
      .is_err()
  );
  app.send(json!({"op":"select_source","id":"summit"}))?;
  app.ready()?;
  app.send(visit("valley"))?;
  let hit = app.ready()?;
  let at: review_core::Time = serde_json::from_value(hit["at"].clone())?;
  assert!((t(2700)..t(3200)).contains(&at));
  assert_eq!(hit["placement"], "valley");
  assert!(hit["source"].is_null());
  assert_eq!(hit["changes"]["shots"]["target"]["active"], true);
  assert!(hit["changes"]["focus"].is_null());
  assert_eq!(bytes, documents(&project)?);
  app.quit()
}

#[test]
fn a_replacement_and_removal_at_one_time_are_both_reachable() -> Result<()> {
  let (_dir, project, app) = fixture("shot-removed", 1050, 720)?;
  let old = app.ready()?;
  let mut film = app.send(json!({"op":"object","id":"film"}))?["object"].clone();
  film["shots"][1]["id"] = json!("new-shot");
  let edit = app.send(json!({"op":"apply","token":old["token"],"edits":[
    {"op":"replace","id":"film","object":film}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let before = documents(&project)?;
  app.send(json!({"op":"history_panel","open":true}))?;
  app.send(json!({"op":"compare_base"}))?;
  let open = changed(&app, 2)?;
  let current = |v: &Value| v["changes"]["shots"]["target"].clone();
  assert_eq!(current(&open)["placement"], "new-shot");
  app.capture("two")?;
  let filtered = app.click_control("filter-shot-changes")?;
  assert_eq!(filtered["changes"]["scope_placement"], "new-shot");
  let b = app.click_control("changed-shot")?;
  assert_eq!(current(&b)["side"], "b");
  let a = app.click_control("next-changed-shot")?;
  assert_eq!(current(&a)["placement"], "valley");
  assert_eq!(a["changes"]["scope_placement"], "valley");
  assert_eq!(current(&a)["side"], "a");
  assert_eq!(a["alignment"], "timeline");
  assert_eq!(a["a_placement"], "valley");
  assert_eq!(a["placement"], "new-shot");
  app.capture("removed")?;
  let detail = app.click_control("first-change")?;
  app.send(seek(1, 1))?;
  let away = app.ready()?;
  assert_ne!(away["a_placement"], "valley");
  let returned = app.click_control("changed-shot")?;
  assert_eq!(returned["a_placement"], "valley");
  assert_eq!(returned["changes"]["focus"], detail["changes"]["focus"]);
  assert_eq!(returned["changes"]["scope_placement"], "valley");
  app.click_control("change-list")?;
  let again = app.click_control("previous-changed-shot")?;
  assert_eq!(current(&again)["placement"], "new-shot");
  assert_eq!(again["changes"]["scope_placement"], "new-shot");
  assert_eq!(again["at"], a["at"]);
  assert_eq!(before, documents(&project)?);
  app.quit()
}

#[test]
fn the_active_shot_survives_a_taller_timeline_without_stealing_a_manual_scroll() -> Result<()> {
  let (_dir, project, app) = fixture("shot-list-height", 860, 560)?;
  let initial = app.ready()?;
  let shots: Vec<_> = (0..25)
    .map(|i| json!({"id":format!("pass-{i}"),"shot":"detail"}))
    .collect();
  let made = app.send(json!({"op":"apply","token":initial["token"],"edits":[
    {"op":"create","id":"passes","name":"Repeated close views","object":{
      "kind":"sequence","frame_duration":review_core::Time::millis(40),
      "size":{"width":640,"height":360},"shots":shots
    }}
  ]}))?;
  let saved = app.send(
    json!({"op":"publish","token":made["token"],"branch":"main","message":"Add a long study"}),
  )?;
  let edited = app.send(json!({"op":"apply","token":saved["token"],"edits":[
    {"op":"set_lens","id":"detail","lens":{"focus_distance":3600,"aperture":48}}
  ]}))?;
  app.wait(|v| v["token"] == edited["token"])?;
  let copy = documents(&project)?;
  app.send(json!({"op":"select_sequence","id":"passes"}))?;
  app.send(json!({"op":"compare_base"}))?;
  changed(&app, 25)?;
  app.send(json!({"op":"shot_order","open":true}))?;
  app.ready()?;
  // Move this card all the way to the bottom edge, then shrink
  // the browser by unfolding the timeline with the same active ID.
  app.send(seek(31, 1))?;
  app.wait(|v| v["inspector_rows"]["links"]["order-change-10"].is_array())?;
  app.send(json!({"op":"lens_curves","open":true}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.send(json!({"op":"scene_lanes","scene":"crossing"}))?;
  let shown = app.click_control("order-change-10")?;
  assert_eq!(shown["at"], seek(31, 1)["at"]);
  assert_eq!(shown["shot_order"]["active"], "pass-10");
  assert_eq!(shown["shot_order"]["following"], true);
  app.capture("both")?;
  app.send(json!({"op":"shot_order","open":true,"side":"a"}))?;
  app.send(json!({"op":"lens_curves","open":false}))?;
  app.ready()?;
  app.send(seek(46, 1))?;
  app.wait(|v| v["inspector_rows"]["links"]["order-change-15"].is_array())?;
  app.send(json!({"op":"lens_curves","open":true}))?;
  let a = app.click_control("order-change-15")?;
  assert_eq!(a["shot_order"]["side"], "a");
  assert_eq!(a["at"], seek(46, 1)["at"]);
  app.send(json!({"op":"scroll_test","at":[81,154],"delta":-276.}))?;
  let manual = app.wait(|v| {
    v["shot_order"]["following"] == false
      && v["inspector_rows"]["links"]["order-start-15"].is_null()
  })?;
  let top = &manual["shot_order"]["rows"][0]["placement"];
  for open in [false, true] {
    app.send(json!({"op":"lens_curves","open":open}))?;
    let state = app.ready()?;
    assert_eq!(state["shot_order"]["following"], false);
    assert_eq!(&state["shot_order"]["rows"][0]["placement"], top);
  }
  app.click_control("order-follow")?;
  let resumed = app.click_control("order-start-15")?;
  assert_eq!(resumed["at"], seek(45, 1)["at"]);
  assert_eq!(copy, documents(&project)?);
  app.quit()
}

#[test]
fn pin_a_shot_without_seeking_and_follow_its_camera_during_an_edit() -> Result<()> {
  let (_dir, project, app) = fixture("shot-filter", 860, 560)?;
  let first = app.ready()?;
  let original = app.send(json!({"op":"object","id":"wide"}))?["object"].clone();
  let edit=app.send(json!({"op":"apply","token":first["token"],"edits":[
    {"op":"set_post","id":"wide","post":[{"kind":"exposure","stops":0.1}]},
    {"op":"rename","id":"detail","name":"Close view"},
    {"op":"set_camera","id":"detail","camera":{"zoom":1.7,"projection":{"kind":"perspective","distance":3000}}},
    {"op":"set_lens","id":"detail","lens":{"focus_distance":2900,"aperture":30}},
    {"op":"set_post","id":"detail","post":[{"kind":"exposure","stops":0.35}]},
    {"op":"set_mix","id":"film","placement":"music","gain":0.6}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let before = documents(&project)?;
  app.send(seek(1, 1))?;
  app.send(json!({"op":"history_panel","open":true}))?;
  app.send(json!({"op":"compare_base"}))?;
  let initial = changed(&app, 2)?;
  let pin = |id: &str| json!({"op":"filter_shot_changes","sequence":"film","placement":id});
  assert_eq!(initial["changes"]["list_count"], 6);
  assert!(app.send(pin("dawn")).is_err());
  assert!(app.ready()?["changes"]["scope_placement"].is_null());
  let one = app.click_control("filter-shot-changes")?;
  assert_eq!(one["changes"]["scope_placement"], "valley");
  assert_eq!(one["changes"]["list_count"], 1);
  assert_eq!(one["at"], initial["at"]);
  let next = app.click_control("next-changed-shot")?;
  assert_eq!(next["placement"], "passengers");
  assert_eq!(next["changes"]["scope_placement"], "passengers");
  assert_eq!(next["changes"]["list_count"], 3);
  app.send(seek(4, 1))?;
  let parked = app.ready()?;
  assert_eq!(parked["placement"], "valley");
  assert_eq!(
    parked["changes"]["shots"]["target"]["placement"],
    "passengers"
  );
  assert_eq!(parked["changes"]["shots"]["target"]["active"], false);
  app.capture("pinned")?;
  let camera = app.click_control("first-change")?;
  assert_eq!(camera["changes"]["focus"]["part"], "camera");
  let lens = app.click_control("next-change")?;
  assert_eq!(lens["changes"]["focus"]["part"], "lens");
  assert_eq!(lens["at"], parked["at"]);
  for key in ["history-optics-a", "history-optics-b"] {
    assert!(lens["inspector_rows"]["links"][key].is_array(), "{key}");
  }
  let returned = app.click_control("changed-shot")?;
  assert_eq!(returned["placement"], "passengers");
  assert_eq!(returned["changes"]["focus"], lens["changes"]["focus"]);
  let here = app.click_control("changed-shot")?;
  assert_eq!(here["at"], returned["at"]);
  app.send(seek(4, 1))?;
  assert_eq!(app.ready()?["at"], parked["at"]);
  assert_eq!(documents(&project)?, before);
  let changed_again = app.send(json!({"op":"apply","token":edit["token"],"edits":[
    {"op":"set_lens","id":"detail","lens":{"focus_distance":3000,"aperture":36}}
  ]}))?;
  app.wait(|v| v["token"] == changed_again["token"])?;
  let live = changed(&app, 2)?;
  assert_eq!(live["changes"]["scope_placement"], "passengers");
  assert_eq!(live["changes"]["focus"], lens["changes"]["focus"]);
  let now = documents(&project)?;
  let back = app.click_control("change-list")?;
  assert_eq!(back["changes"]["list_count"], 3);
  let all = app.click_control("filter-shot-changes")?;
  assert!(all["changes"]["scope_placement"].is_null());
  assert_eq!(all["changes"]["list_count"], 6);
  assert_eq!(all["at"], parked["at"]);
  app.send(pin("passengers"))?;
  app.send(json!({"op":"inspect_change","at":{"object":"film","part":"gain","item":"music"}}))?;
  let explicit = app.ready()?;
  assert_eq!(explicit["changes"]["focus"]["part"], "gain");
  assert!(explicit["changes"]["scope_placement"].is_null());
  assert_eq!(explicit["changes"]["list_count"], 6);
  assert_eq!(now, documents(&project)?);

  app.send(pin("valley"))?;
  let wide = app.send(json!({"op":"object","id":"wide"}))?["object"].clone();
  assert_ne!(wide, original);
  let refresh = app.send(json!({"op":"apply","token":changed_again["token"],"edits":[
    {"op":"replace","id":"wide","object":original}
  ]}))?;
  app.wait(|v| v["token"] == refresh["token"])?;
  let remaining = changed(&app, 1)?;
  assert_eq!(remaining["changes"]["list_count"], 5);
  assert!(remaining["changes"]["scope_placement"].is_null());
  app.send(pin("passengers"))?;
  app.send(json!({"op":"compare","revision":null}))?;
  let closed = app.ready()?;
  assert!(closed["changes"]["scope_placement"].is_null());
  assert_eq!(closed["changes"]["list_count"], 0);
  app.quit()
}
