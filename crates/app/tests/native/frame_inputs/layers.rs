use super::*;

fn targets(v: &Value) -> &[Value] {
  v["frame_inputs"]["layers"].as_array().unwrap()
}

fn find<'a>(v: &'a Value, layer: &str, placement: Option<&str>) -> &'a Value {
  targets(v)
    .iter()
    .find(|r| r["layer"] == layer && r["placement"] == json!(placement))
    .unwrap_or_else(|| panic!("missing {layer} on {placement:?}"))
}

fn command(v: &Value, link: &Value) -> Value {
  json!({
    "op": "inspect_frame_layer", "token": v["token"], "at": v["frame_inputs"]["at"],
    "row":link["row"], "path":link["path"]
  })
}

fn selected(v: &Value, scene: &str, layer: &str) {
  assert_eq!(v["inspector"], true);
  assert_eq!(v["history_panel"], false);
  assert_eq!(v["expanded_layer"], json!([scene, layer]));
  let row = v["frame_inputs"]["outline"]["selected"].as_u64().unwrap() as usize;
  assert_eq!(rows(v)[row]["layer"], layer);
  assert_eq!(
    rows(v)[rows(v)[row]["parent"].as_u64().unwrap() as usize]["id"],
    scene
  );
}

#[test]
fn inspect_the_displayed_use_in_place_and_return_from_a_nested_camera() -> Result<()> {
  let (_tmp, project, app) = outline::setup("frame-inspector", 1400, 803)?;
  let docs = documents(&project)?;
  let t = Time::millis;
  app.send(seek(3, 1))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"orbit","yaw":-20.,"pitch":12.,"zoom":1.35}))?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"frame_inputs","open":true}))?;
  app.send(json!({"op":"history_panel","open":true}))?;
  let start = app.wait(|v| {
    v["ready"] == true
      && v["sides"] == 2
      && v["history_panel"] == true
      && v["frame_inputs"]["changes"].is_array()
  })?;
  let near = find(&start, "ne", Some("panes"));
  assert!(near["open"].is_null());
  let top = app.click_control(&format!("frame-layer-{}", near["row"]))?;
  selected(&top, "windows", "ne");
  for field in [
    "sides",
    "source",
    "token",
    "at",
    "placement",
    "mode",
    "solo",
    "hidden",
    "shown_observer",
    "presented",
  ] {
    assert_eq!(top[field], start[field], "{field}");
  }
  app.wait(|v| v["inspector_rows"]["links"]["pose-windows-ne"].is_array())?;
  app.capture("selected")?;
  app.send(json!({"op":"motion_point","scene":"windows","layer":"ne","uv":[0.4,0.55]}))?;
  let same = app.click_control(&format!("frame-layer-{}", near["row"]))?;
  assert_eq!(same["motion_trails"]["point"]["uv"], json!([0.4, 0.55]));
  // The crossing also appears in a wide view. Only this use runs
  // through the 250 ms trim of the close camera.
  let cabin = find(&same, "cabin", Some("panes"));
  assert_eq!(cabin["open"]["id"], "detail");
  let input = &rows(&same)[cabin["row"].as_u64().unwrap() as usize];
  let uses = app.send(json!({"op":"occurrences","id":input["id"]}))?;
  let matching =
    |item: &&Value| item["placement"] == "panes" && item["layers"] == json!(["ne", "cabin"]);
  let path = uses.as_array().unwrap().iter().find(matching).unwrap();
  assert_eq!(path["layer_owners"], json!(["windows", "crossing"]));
  let hits = app.send(json!({"op":"locate_source","id":input["id"],"at":path["offset"]}))?;
  let hit = hits.as_array().unwrap().iter().find(matching).unwrap();
  assert_eq!(hit["layer_owners"], path["layer_owners"]);
  let inner_time = rows(&same)[near["row"].as_u64().unwrap() as usize]["at"].clone();
  let clip_at: Time = serde_json::from_value(inner_time)?;
  assert_eq!(cabin["open"]["at"], json!(t(250).plus(clip_at)?));
  app.click_control(&format!("frame-fold-{}", near["row"]))?;
  app.send(json!({"op":"scroll_test","at":[74,185],"delta":-97.}))?;
  let key = format!("frame-layer-{}", cabin["row"]);
  let before = app.wait(|v| {
    v["inspector_rows"]["links"][&key].is_array()
      && v["frame_inputs"]["offset"]
        .as_f64()
        .is_some_and(|y| y > 30.)
  })?;
  let inside = app.click_control(&key)?;
  selected(&inside, "crossing", "cabin");
  assert_eq!(inside["source"], "detail");
  assert_eq!(inside["at"], cabin["open"]["at"]);
  assert_eq!(inside["sequence_at"], same["at"]);
  assert!(inside["motion_trails"]["point"].is_null());
  app.capture("nested")?;
  let back = app.click_control("frame-back")?;
  selected(&back, "windows", "ne");
  for field in [
    "sides",
    "at",
    "placement",
    "source",
    "token",
    "hidden",
    "mode",
    "shown_observer",
    "frame_inputs",
  ] {
    assert_eq!(back[field], before[field], "{field}");
  }
  assert_eq!(
    back["motion_trails"]["point"],
    before["motion_trails"]["point"]
  );
  app.capture("back")?;
  let open = app.click_control(&format!("frame-input-{}", near["row"]))?;
  assert_eq!(open["source"], "near-view");
  let inner = find(&open, "cabin", None);
  assert!(inner["open"].is_null());
  app.send(command(&open, inner))?;
  let selected_clip = app.ready()?;
  selected(&selected_clip, "crossing", "cabin");
  assert_eq!(selected_clip["at"], open["at"]);
  assert_eq!(selected_clip["source"], open["source"]);
  app.send(json!({"op":"inspect_input","id":"crossing","at": t(4250)}))?;
  let raw = app.ready()?;
  let isolated = find(&raw, "cabin", None);
  assert!(isolated["open"].is_null());
  app.send(command(&raw, isolated))?;
  let isolated = app.ready()?;
  selected(&isolated, "crossing", "cabin");
  assert_eq!(isolated["source"], "crossing");
  assert_eq!(isolated["at"], raw["at"]);
  assert_eq!(docs, documents(&project)?);
  app.quit()
}

#[test]
fn distinguish_reused_layers_and_keep_the_parent_side_during_a_detour() -> Result<()> {
  let (_tmp, project, app) = outline::setup("frame-side", 860, 560)?;
  outline::repeat(&app)?;
  let docs = documents(&project)?;
  let t = Time::millis;
  let view = app.click_control("frame-inputs")?;
  let left = find(&view, "ne", Some("left"));
  let right = find(&view, "ne", Some("right"));
  assert_ne!(left["path"], right["path"]);
  let mut wrong = command(&view, left);
  wrong["path"] = right["path"].clone();
  assert!(app.send(wrong).is_err());
  assert_eq!(app.view()?["expanded_layer"], view["expanded_layer"]);
  let left = app.click_control(&format!("frame-layer-{}", left["row"]))?;
  selected(&left, "windows", "ne");
  assert_eq!(left["transition"]["inspecting"], "left");
  assert_eq!(
    left["frame_inputs"]["outline"]["selected"],
    find(&left, "ne", Some("left"))["row"]
  );
  assert_eq!(left["at"], view["at"]);
  let cabin = find(&left, "cabin", Some("right"));
  // This child is in the *other* use and its branch is folded.
  assert_eq!(cabin["open"], json!({"id":"detail","at":t(750)}));
  app.send(command(&left, cabin))?;
  let detail = app.ready()?;
  assert_eq!(detail["at"], json!(t(750)));
  assert_eq!(detail["source"], "detail");
  selected(&detail, "crossing", "cabin");
  let back = app.click_control("frame-back")?;
  assert_eq!(back["transition"]["inspecting"], "left");
  assert_eq!(back["frame_inputs"], left["frame_inputs"]);
  app.send(command(&back, right))?;
  let incoming = app
    .wait(|v| v["inspector_rows"]["links"][format!("frame-layer-{}", right["row"])].is_array())?;
  selected(&incoming, "windows", "ne");
  assert_eq!(incoming["transition"]["inspecting"], "right");
  assert_eq!(
    incoming["frame_inputs"]["outline"]["selected"],
    right["row"]
  );
  assert_eq!(incoming["presented"], back["presented"]);
  app.capture("incoming")?;
  app.send(seek(21, 10))?;
  let ahead = app.ready()?;
  assert!(app.send(command(&back, right)).is_err());
  assert_eq!(app.view()?["frame_inputs"], ahead["frame_inputs"]);
  assert_eq!(docs, documents(&project)?);
  app.quit()
}

#[test]
fn park_a_held_sample_but_refuse_a_picture_from_an_older_document() -> Result<()> {
  let (_tmp, project, app) = fixture("frame-held-layer", 860, 560)?;
  app.send(seek(4, 1))?;
  let first = app.click_control("frame-inputs")?;
  let cabin = find(&first, "cabin", Some("valley"));
  let hold = |blocked| app.send(json!({"op":"delay_video_test","blocked":blocked,"paused":true}));
  hold(true)?;
  app.send(seek(7, 1))?;
  let held = app.view()?;
  assert_eq!(held["frame_inputs"]["held"], true);
  let ok = command(&first, cabin);
  let mut requested = ok.clone();
  requested["at"] = held["at"].clone();
  assert!(app.send(requested).is_err());
  assert_eq!(app.view()?["at"], held["at"]);
  app.send(ok.clone())?;
  hold(false)?;
  let back = app.ready()?;
  selected(&back, "crossing", "cabin");
  assert_eq!(back["at"], first["shown_at"]);
  assert!(back["source"].is_null());
  hold(true)?;
  let update=app.send(json!({"op":"apply","token":first["token"],"edits":[
    {"op":"set_camera","id":"wide","camera":{"y":72.,"projection":{"kind":"perspective","distance":3600}}}
  ]}))?;
  let stale = app.wait(|v| v["token"] == update["token"] && v["held_token"] == first["token"])?;
  assert!(targets(&stale).is_empty());
  assert!(app.send(ok.clone()).is_err());
  let mut new_token = ok;
  new_token["token"] = update["token"].clone();
  assert!(app.send(new_token).is_err());
  let docs = documents(&project)?;
  hold(false)?;
  let current = app.ready()?;
  assert!(current["held_token"].is_null());
  app.send(command(&current, find(&current, "cabin", Some("valley"))))?;
  selected(&app.ready()?, "crossing", "cabin");
  assert_eq!(docs, documents(&project)?);
  app.quit()
}
