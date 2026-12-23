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

fn adjust_near_pane() -> Value {
  json!([
    {"op":"set_mesh","id":"crossing","layer":"cabin","mesh":{
      "columns":2,"rows":2,"amount":1,"offsets":[[0,0],[0,0],[0,0],[0,0]]}},
    {"op":"set_rig","id":"crossing","rig":{"morphs":[
      {"id":"sway","name":"Swing","keys":[{"at":Time::ZERO,"value":0.25}],
        "targets":{"cabin":{"columns":2,"rows":2,"offsets":[[0,0],[0,0],[0.2,0],[0.2,0]]}}}
    ]}},
    {"op":"set_morph_control","id":"crossing","morph":"sway","range":{"min":-1,"max":1}},
    {"op":"set_layer_control","id":"windows","layer":"ne","scene":"crossing","control":"sway","value":-0.5}
  ])
}

#[test]
fn open_the_uncropped_pose_or_its_framed_clip_and_follow_the_same_use_into_the_camera() -> Result<()>
{
  let (_tmp, project, app) = outline::setup("filmed-pose", 1250, 780)?;
  app.send(seek(3, 1))?;
  let before = app.ready()?;
  let next = app.send(json!({"op":"apply","token":before["token"],"edits":adjust_near_pane()}))?;
  let current = app.wait(|v| v["token"] == next["token"] && v["ready"] == true)?;
  let files = documents(&project)?;
  let layer_time=app.send(json!({"op":"layer_controls","id":"windows","layer":"ne","at":current["local"]}))?["instance"].clone();
  app.reveal_inspector("portrait-ne")?;
  let stage = app.click_control("portrait-ne")?;
  assert_eq!(stage["source"], "crossing");
  assert_eq!(stage["at"], layer_time["scene_at"]);
  assert_eq!(stage["performance"]["link"]["source"], "near-view");
  assert_eq!(stage["performance"]["link"]["opened"], "crossing");
  assert_eq!(stage["shown_performance_at"], layer_time["local"]);
  app.send(json!({"op":"source_back"}))?;
  app.reveal_inspector("film-windows-ne")?;
  let film = app.click_control("film-windows-ne")?;
  assert_eq!(film["source"], "near-view");
  assert!(film["performance"]["link"]["opened"].is_null());
  assert_eq!(film["shown_performance_at"], stage["shown_performance_at"]);
  // The inspector and the frame trace must follow the same placement.
  app.reveal_inspector("clip-original")?;
  let camera = app.click_control("clip-original")?;
  assert_eq!(camera["source"], "detail");
  assert_eq!(camera["performance"]["link"]["opened"], "detail");
  assert_eq!(
    camera["shown_performance_at"],
    stage["shown_performance_at"]
  );
  app.reveal_inspector("input")?;
  let subject = app.click_control("input")?;
  assert_eq!(subject["at"], stage["at"]);
  assert_eq!(subject["performance"], stage["performance"]);
  for expected in [&camera, &film] {
    app.send(json!({"op":"source_back"}))?;
    let back = app.ready()?;
    assert_eq!(back["at"], expected["at"]);
    assert_eq!(back["performance"], expected["performance"]);
  }
  app.send(json!({"op":"use_performance","enabled":false}))?;
  app.ready()?;
  app.reveal_inspector("clip-original")?;
  assert!(app.click_control("clip-original")?["performance"].is_null());
  app.send(json!({"op":"source_back"}))?;
  assert_eq!(app.ready()?["performance"]["enabled"], false);
  app.send(json!({"op":"use_performance","enabled":true}))?;
  app.ready()?;
  app.send(json!({"op":"frame_inputs","open":true}))?;
  let frame = app.wait(|v| v["ready"] == true && v["frame_inputs"]["layers"].is_array())?;
  let find_stage = |v: &Value| -> Result<()> {
    let row = rows(v).iter().position(|r| r["id"] == "crossing").unwrap();
    app.send(
      json!({"op":"inspect_frame_input","id":"crossing","row":row,"at":v["frame_inputs"]["at"]}),
    )?;
    let inner = app.ready()?;
    assert_eq!(inner["at"], stage["at"]);
    assert_eq!(inner["performance"], stage["performance"]);
    app.send(json!({"op":"source_back"}))?;
    Ok(())
  };
  find_stage(&frame)?;
  app.send(json!({"op":"source_back"}))?;
  app.send(json!({"op":"frame_inputs","open":true}))?;
  let panels = app.wait(|v| {
    v["ready"] == true && v["source"].is_null() && v["frame_inputs"]["layers"].is_array()
  })?;
  let near = find(&panels, "ne", Some("panes"));
  let component = near["row"].as_u64().unwrap() as usize + 2;
  assert_eq!(rows(&panels)[component]["id"], "crossing");
  app.send(json!({"op":"inspect_frame_input","id":"crossing","row":component,"at":panels["frame_inputs"]["at"]}))?;
  assert_eq!(app.ready()?["performance"], stage["performance"]);
  app.send(json!({"op":"source_back"}))?;
  // Back restores navigation before the movie frame necessarily arrives.
  let restored = app.ready()?;
  assert_eq!(
    restored["frame_inputs"]["layers"],
    panels["frame_inputs"]["layers"]
  );
  let cabin = find(&restored, "cabin", Some("panes"));
  app.send(command(&restored, cabin))?;
  let camera = app.ready()?;
  assert_eq!(camera["source"], "detail");
  assert_eq!(camera["at"], cabin["open"]["at"]);
  assert_eq!(camera["performance"]["link"]["opened"], "detail");
  assert_eq!(camera["performance"]["link"]["layer"], "ne");
  assert_eq!(
    camera["shown_performance_at"],
    stage["shown_performance_at"]
  );
  assert_eq!(camera["expanded_layer"], json!(["crossing", "cabin"]));
  app.send(json!({"op":"source_back"}))?;
  let back = app.ready()?;
  assert_eq!(back["at"], current["at"]);
  assert_eq!(back["token"], current["token"]);
  assert_eq!(files, documents(&project)?);
  app.quit()
}

#[test]
fn inspect_shared_motion_and_return_to_only_the_adjusted_pane() -> Result<()> {
  let (_tmp, project, app) = outline::setup("instance-controls", 1250, 780)?;
  app.send(seek(3, 1))?;
  let before = app.ready()?;
  let edit = |token: &Value, edits: Value| -> Result<Value> {
    let next = app.send(json!({"op":"apply","token":token,"edits":edits}))?;
    app.wait(|v| v["ready"] == true && v["token"] == next["token"])
  };
  let changed = edit(&before["token"], adjust_near_pane())?;
  assert_eq!(changed["placement"], "panes");
  let files = documents(&project)?;
  let get = |layer: &str| -> Result<Value> {
    Ok(app.send(json!({"op":"layer_controls","id":"windows","layer":layer,"at":changed["local"]}))?["instance"].clone())
  };
  let sample = get("ne")?;
  assert_eq!(sample["scene"], "crossing");
  let first = &sample["controls"][0];
  assert_eq!(first["authored"], 0.25);
  assert_eq!(first["value"], -0.5);
  assert_eq!(first["custom"], -0.5);
  let other = get("sw")?;
  assert_eq!(other["controls"][0]["value"], 0.25);
  assert!(other["controls"][0].get("custom").is_none());
  app.send(json!({"op":"layer_details","scene":"windows","layer":"ne"}))?;
  app.reveal_inspector("control-source-windows-ne")?;
  app.capture("instance")?;
  let source = app.click_control("control-source-windows-ne")?;
  assert_eq!(source["source"], "crossing");
  assert_eq!(source["at"], sample["scene_at"]);
  assert!(source["performance"].is_null());
  assert_eq!(source["sequence_at"], changed["at"]);
  app.send(json!({"op":"source_back"}))?;
  let back = app.ready()?;
  assert_eq!(back["token"], changed["token"]);
  assert_eq!(back["at"], changed["at"]);
  assert_eq!(back["expanded_layer"], json!(["windows", "ne"]));
  assert_eq!(files, documents(&project)?);
  let restored = edit(
    &changed["token"],
    json!([
      {"op":"set_layer_control","id":"windows","layer":"ne","scene":"crossing","control":"sway","value":null}
    ]),
  )?;
  assert_eq!(restored["at"], changed["at"]);
  assert_eq!(get("ne")?["controls"], other["controls"]);
  assert_eq!(get("sw")?, other);
  Ok(())
}

#[test]
fn jump_to_the_active_drawing_and_keep_zero_opacity_placements_in_uses() -> Result<()> {
  let (_tmp, project, app) = outline::setup("drawing-uses", 1170, 754)?;
  app.send(seek(3, 1))?;
  let before = app.ready()?;
  let t = Time::millis;
  let change = app.send(json!({"op":"apply","token":before["token"],"edits":[
   {"op":"set_opacity","id":"crossing","layer":"cabin","opacity":0},
   {"op":"set_rig","id":"crossing","rig":{"morphs":[
     {"id":"flash","name":"Light","keys":[{"at":Time::ZERO,"value":0}],
      "control":{"min":0,"max":1},"opacity_targets":{"cabin":1}}
   ]}},
   {"op":"set_layer_control","id":"windows","layer":"ne","scene":"crossing","control":"flash",
     "value":{"keys":[{"at":t(1650),"value":0},{"at":t(1750),"value":1},{"at":t(1850),"value":0}]}}
  ]}))?;
  app.wait(|v| v["token"] == change["token"] && v["ready"] == true)?;
  let saved = documents(&project)?;
  let uses = app.send(json!({"op":"occurrences","id":"cabin"}))?;
  let routes = uses.as_array().unwrap();
  let active = routes
    .iter()
    .position(|r| r["placement"] == "panes" && r["layers"][0] == "ne")
    .unwrap();
  assert!(routes.iter().any(|r| r["placement"] == "panes"
    && r["layers"][0] == "sw"
    && r["opacity"]["kind"] == "zero"));
  let frame = &routes[active]["opacity"]["at"];
  assert!(!frame.is_null() && frame != &before["at"]);
  app.send(json!({"op":"select_source","id":"cabin","at":Time::ZERO}))?;
  let selected = app.ready()?;
  assert_eq!(selected["source_context"]["matches"], 1);
  let link = &selected["source_context"]["target"];
  assert_eq!(link["timing"], "active");
  assert_eq!(&link["at"], frame);
  app.click_control("jump-uses")?;
  app.capture("drawing-uses")?;
  let row = format!("occurrence-{active}");
  app.reveal_inspector(&row)?;
  let landed = app.click_control(&row)?;
  assert_eq!(&landed["at"], frame);
  // The wipe has begun. The incoming placement owns the playhead,
  // while the inspected drawing belongs to the outgoing pane.
  assert_eq!(landed["placement"], "valley");
  assert_eq!(landed["inspected_picture"]["placement"], "panes");
  assert_eq!(landed["expanded_layer"], json!(["windows", "ne"]));
  app.send(json!({"op":"select_source","id":"cabin","at":Time::ZERO}))?;
  let second = app.ready()?;
  assert_eq!(second["source_context"]["target"]["timing"], "here");
  let shortcut = app.click_control("matching-shot")?;
  assert_eq!(&shortcut["at"], frame);
  assert_eq!(shortcut["inspected_picture"]["placement"], "panes");
  assert_eq!(shortcut["expanded_layer"], json!(["windows", "ne"]));
  assert_eq!(saved, documents(&project)?);
  Ok(())
}
