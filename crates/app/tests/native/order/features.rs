use super::*;

fn filter(feature: Option<&str>) -> Value {
  json!({"op":"filter_shot_order","feature":feature})
}

#[test]
fn filtering_camera_setup_keeps_the_entire_cut_and_uses_its_real_numbers() -> Result<()> {
  let (_dir, project, app) = fixture("order-depth", 860, 560)?;
  app.ready()?;
  assert!(app.send(filter(Some("lens"))).is_err());
  let mut program = assembly(&["top", "entry", "between", "exit"]);
  program["shots"][1]["shot"] = json!("detail");
  program["shots"][3]["shot"] = json!("detail");
  update(
    &app,
    json!([
      {"op":"create","id":"repeat","name":"Return","object":program},
      {"op":"set_camera","id":"opening","camera":{}},
      {"op":"set_lens","id":"detail","lens":{"focus_distance":3600,"aperture":0}}
    ]),
  )?;
  app.send(json!({"op":"select_sequence","id":"repeat"}))?;
  app.send(seek(1, 1))?;
  let initial = app.ready()?;
  let bytes = documents(&project)?;
  let unfiltered = app.click_control("order-b")?;
  let counts = &unfiltered["shot_order"]["counts"];
  assert_eq!(counts["scene_3d"], 0);
  assert_eq!(counts["multiple_z"], 2);
  assert_eq!(counts["perspective"], 2);
  assert_eq!(counts["lens"], 2);
  assert_eq!(counts["video"], 2);
  assert_eq!(counts["frames"], 0);
  assert_eq!(counts["artwork"], 2);
  let options = app.click_control("filters")?;
  assert_eq!(options["shot_order"]["choosing"], true);
  assert!(rows(&options).is_empty());
  app.capture("choose")?;
  app.send(json!({"op":"key_test","key":"escape"}))?;
  let closed = app.ready()?;
  assert_eq!(closed["shot_order"]["choosing"], false);
  assert_eq!(closed["at"], initial["at"]);
  app.click_control("filters")?;
  let selected = app.click_control("order-lens")?;
  assert_eq!(selected["shot_order"]["count"], 4);
  assert_eq!(selected["shot_order"]["matches"], 2);
  assert_eq!(selected["shot_order"]["active"], "top");
  assert_eq!(selected["shot_order"]["active_matches"], false);
  assert_eq!(selected["shot_order"]["feature"], "lens");
  assert_eq!(selected["at"], initial["at"]);
  assert_eq!(selected["presented"], initial["presented"]);
  assert_eq!(rows(&selected).len(), 2);
  let second = placement(&selected, "exit");
  assert_eq!(second["number"], 4);
  assert_eq!(second["setup"]["lens"], true);
  assert_eq!(second["setup"]["scene"]["spatial"], false);
  app.capture("lens")?;
  let jump = app.click_control("order-picture-3")?;
  assert_eq!(jump["placement"], "exit");
  assert_eq!(jump["at"], second["at"]);
  assert_eq!(jump["shot_order"]["active_matches"], true);
  app.click_control("frame-inputs")?;
  let back = app.click_control("frame-inputs")?;
  assert_eq!(back["shot_order"]["feature"], "lens");
  let earlier = app.click_control("order-start-1")?;
  assert_eq!(earlier["placement"], "entry");
  assert_eq!(earlier["at"], placement(&selected, "entry")["start"]);
  app.send(json!({"op":"select_source","id":"cabin"}))?;
  assert_eq!(app.ready()?["shot_order"]["feature"], "lens");
  let here = app.click_control("order-picture-3")?;
  assert!(here["source"].is_null());
  assert_eq!(here["at"], second["at"]);
  app.send(filter(Some("scene_3d")))?;
  let empty = app.ready()?;
  assert_eq!(empty["shot_order"]["matches"], 0);
  assert_eq!(empty["shot_order"]["active_matches"], false);
  app.capture("empty")?;
  let following = app.click_control("order-follow")?;
  assert!(following["shot_order"]["feature"].is_null());
  assert_eq!(following["shot_order"]["active_matches"], true);
  assert_eq!(following["at"], here["at"]);
  app.send(seek(1, 1))?;
  app.ready()?;
  let playing = app.send(json!({"op":"play"}))?;
  for feature in [Some("perspective"), Some("multiple_z"), None] {
    let v = app.send(filter(feature))?;
    assert_eq!(v["playing"], true);
    assert_eq!(v["clock_generation"], playing["clock_generation"]);
  }
  app.send(json!({"op":"pause"}))?;
  app.send(filter(Some("perspective")))?;
  app.send(json!({"op":"select_sequence","id":"film"}))?;
  assert!(app.ready()?["shot_order"]["feature"].is_null());
  assert_eq!(bytes, documents(&project)?);
  app.quit()
}

#[test]
fn reach_the_cut_from_shot_definitions_and_find_footage_without_changing_the_edit() -> Result<()> {
  let (_dir, project, app) = fixture("order-inputs", 1240, 780)?;
  let start = app.ready()?;
  let before = documents(&project)?;
  app.send(json!({"op":"scope","scope":"shots"}))?;
  app.ready()?;
  app.capture("definitions")?;
  let listed = app.click_control("library-shot-order")?;
  assert_eq!(listed["shot_order"]["count"], 3);
  assert_eq!(listed["at"], start["at"]);
  let count = listed["shot_order"]["counts"]["video"].as_u64().unwrap();
  assert!(count > 0 && count < 3);
  app.click_control("filters")?;
  let filtered = app.click_control("order-video")?;
  assert_eq!(filtered["shot_order"]["matches"], count);
  assert_eq!(filtered["shot_order"]["feature"], "video");
  let shown = app.wait(|v| !rows(v).is_empty())?;
  for item in rows(&shown) {
    assert!(item["setup"]["inputs"]["video"].as_u64().unwrap() > 0);
  }
  app.capture("footage")?;
  app.click_control("frame-inputs")?;
  let back = app.click_control("frame-inputs")?;
  assert_eq!(back["shot_order"]["feature"], "video");
  let closed = app.click_control("order-close")?;
  assert_eq!(closed["scope"], "shots");
  assert_eq!(closed["at"], start["at"]);
  assert_eq!(closed["token"], start["token"]);
  assert_eq!(before, documents(&project)?);
  app.quit()
}

#[test]
fn counts_and_subset_follow_the_side_and_live_lens_edits() -> Result<()> {
  let (_dir, project, app) = fixture("order-sides", 1270, 770)?;
  app.ready()?;
  let lens = json!({"focus_distance":3500,"aperture":45});
  update(&app, json!([{"op":"set_lens","id":"detail","lens":lens}]))?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.send(json!({"op":"history_panel","open":false}))?;
  app.send(seek(4, 1))?;
  app.ready()?;
  let before = documents(&project)?;
  app.click_control("order-b")?;
  app.send(filter(Some("lens")))?;
  let b = app.ready()?;
  assert_eq!(rows(&b).len(), 1);
  assert_eq!(rows(&b)[0]["placement"], "passengers");
  let a = app.click_control("order-a")?;
  assert_eq!(a["at"], b["at"]);
  assert_eq!(a["shot_order"]["side"], "a");
  assert_eq!(a["shot_order"]["feature"], "lens");
  assert_eq!(a["shot_order"]["counts"]["lens"], 0);
  assert!(rows(&a).is_empty());
  let back = app.click_control("order-b")?;
  assert_eq!(back["shot_order"]["feature"], "lens");
  assert_eq!(back["shot_order"]["matches"], 1);
  assert_eq!(before, documents(&project)?);
  let more = update(&app, json!([{"op":"set_lens","id":"wide","lens":lens}]))?;
  assert_eq!(more["shot_order"]["matches"], 2);
  assert_eq!(more["shot_order"]["active_matches"], true);
  app.capture("two")?;
  let removed = update(
    &app,
    json!([{"op":"set_lens","id":"detail","lens":null},{"op":"set_lens","id":"wide","lens":null}]),
  )?;
  assert_eq!(removed["shot_order"]["feature"], "lens");
  assert_eq!(removed["shot_order"]["matches"], 0);
  assert!(rows(&removed).is_empty());
  let saved = documents(&project)?;
  app.click_control("filters")?;
  let all = app.click_control("order-all")?;
  assert!(all["shot_order"]["feature"].is_null());
  assert_eq!(all["at"], b["at"]);
  assert_eq!(saved, documents(&project)?);
  app.quit()
}
