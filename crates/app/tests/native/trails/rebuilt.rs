use super::*;

#[test]
fn a_bare_reference_with_no_matching_layer_has_no_work_pending() -> Result<()> {
  let (_dir, project, app) = fixture("trail-missing", 1020, 630)?;
  let origin = app.ready()?;
  let mut stage = app.send(json!({"op":"object","id":"crossing"}))?["object"].clone();
  let layers = stage["layers"].as_array_mut().context("root layers")?;
  let mut extra = layers
    .iter()
    .find(|l| l["id"] == "cabin")
    .context("cabin")?
    .clone();
  extra["id"] = json!("spare");
  extra["name"] = json!("Second cabin");
  extra["transform"]["z"] = json!(320.);
  layers.push(extra);
  let edited = app.send(json!({"op":"apply","token":origin["token"],"edits":[
    {"op":"replace","id":"crossing","object":stage}
  ]}))?;
  app.wait(|v| v["token"] == edited["token"])?;
  let bytes = documents(&project)?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"history_panel","open":false}))?;
  app.send(json!({"op":"select_source","id":"crossing","layer":"spare","at":review_core::Time::millis(4000)}))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"motion_trails","enabled":true}))?;
  let missing = || -> Result<Value> {
    let pair = app.wait(|v| settled(v) && v["motion_trails"]["b"]["target"]["layer"] == "spare")?;
    let a = &pair["motion_trails"]["a"];
    assert_eq!(a["pending"], false);
    assert_eq!(a["unmatched"], true);
    assert_eq!(a["samples"], 0);
    assert!(a["exact"].is_null() && a["target"].is_null());
    assert_eq!(pair["shown_layer_depth"]["b"]["world_z"], 320.);
    assert!(pair["a_gap"].is_null());
    Ok(pair)
  };
  let first = missing()?;
  app.capture("missing")?;
  let select =
    |layer: &str| app.send(json!({"op":"layer_details","scene":"crossing","layer":layer}));
  select("cabin")?;
  let same = app.wait(|v| both(v) && v["motion_trails"]["b"]["target"]["layer"] == "cabin")?;
  assert_eq!(same["motion_trails"]["a"]["target"]["layer"], "cabin");
  assert!(same["motion_trails"]["a"]["exact"]["camera"].is_null());
  select("spare")?;
  assert_eq!(missing()?["motion_trails"], first["motion_trails"]);
  assert_eq!(bytes, documents(&project)?);
  app.quit()
}

pub(super) fn both(v: &Value) -> bool {
  settled(v)
    && v["motion_trails"]["a"]["pending"] == false
    && v["motion_trails"]["a"]["exact"]["at"] == v["shown_at"]
}

#[test]
fn compare_the_same_subject_on_rebuilt_stages_with_different_camera_targets() -> Result<()> {
  let (_dir, project, app) = fixture("trail-rebuilt", 860, 560)?;
  let origin = app.ready()?;
  let track = |uv: [f64; 2]| json!({"target":{"layer":"cabin","uv":uv}});
  let old = app.send(json!({"op":"apply","token":origin["token"],"edits":[
    {"op":"set_tracking","id":"detail","tracking":track([0.2,0.5])}
  ]}))?;
  let saved = app.send(
    json!({"op":"publish","token":old["token"],"branch":"main","message":"Follow the left window"}),
  )?;
  app.wait(|v| v["token"] == saved["token"])?;
  let read =
    |id: &str| -> Result<Value> { Ok(app.send(json!({"op":"object","id":id}))?["object"].clone()) };
  let mut stage = read("crossing")?;
  let layers = stage["layers"].as_array_mut().context("root layers")?;
  let cabin = layers
    .iter_mut()
    .find(|l| l["id"] == "cabin")
    .context("gondola layer")?;
  cabin["transform"]["z"] = json!(320.);
  let mut added = cabin.clone();
  added["id"] = json!("extra");
  layers.push(added);
  let mut take = read("detail")?;
  take["source"] = json!("station");
  take["tracking"] = track([0.8, 0.5]);
  let edit = app.send(json!({"op":"apply","token":saved["token"],"edits":[
    {"op":"create","id":"station","name":"New station","object":stage},
    {"op":"replace","id":"detail","object":take}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let bytes = documents(&project)?;
  app.send(seek(7, 1))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"history_panel","open":false}))?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let select = |id: &str| app.send(json!({"op":"layer_details","scene":"station","layer":id}));
  select("cabin")?;
  key("p")?;
  let compare = app.wait(both)?;
  let motion = &compare["motion_trails"];
  let check = |side: &str, owner: &str, x: f64, z: f64| -> Result<()> {
    let path = &motion[side];
    assert_eq!(path["source"], owner);
    assert_eq!(path["target"]["layer"], "cabin");
    assert_eq!(path["target"]["uv"], json!([x, 0.5]));
    assert_eq!(path["show_part"], true);
    assert_eq!(path["unmatched"], false);
    assert_eq!(path["exact"]["point"]["world"][2], z);
    assert_eq!(compare["shown_layer_depth"][side]["world_z"], z);
    let mut query = json!({"op":"motion_path","scope":path["scope"],"target":path["target"],"at":path["at"],"samples":2});
    if side == "a" {
      query["revision"] = saved["base"].clone();
    }
    assert_eq!(app.send(query)?["path"]["samples"][1], path["exact"]);
    Ok(())
  };
  check("a", "crossing", 0.2, 0.)?;
  check("b", "station", 0.8, 320.)?;
  app.capture("compared")?;
  // The stable identity also works for a part the cameras do not track.
  select("cables")?;
  let cables = app.wait(|v| both(v) && v["motion_trails"]["b"]["target"]["layer"] == "cables")?;
  for side in ["a", "b"] {
    let target = &cables["motion_trails"][side]["target"];
    assert_eq!(target["layer"], "cables");
    assert_eq!(target["uv"], json!([0.5, 0.5]));
  }
  key("x")?;
  let spread = app.wait(both)?;
  assert_eq!(spread["motion_trails"], cables["motion_trails"]);
  let delay = |blocked| app.send(json!({"op":"delay_video_test","blocked":blocked,"paused":true}));
  delay(true)?;
  app.send(json!({"op":"orbit","yaw":32.,"pitch":10.,"zoom":1.1}))?;
  let held = app.view()?;
  assert_eq!(held["motion_trails"], spread["motion_trails"]);
  delay(false)?;
  app.wait(both)?;
  select("extra")?;
  let only = app.wait(|v| both(v) && v["motion_trails"]["b"]["target"]["layer"] == "extra")?;
  let missing = &only["motion_trails"]["a"];
  assert_eq!(missing["unmatched"], true);
  assert!(missing["target"].is_null());
  assert_eq!(missing["show_part"], false);
  assert!(missing["exact"]["point"].is_null());
  assert_eq!(missing["exact"]["camera"], motion["a"]["exact"]["camera"]);
  assert_eq!(missing["exact"]["tracked"], motion["a"]["exact"]["tracked"]);
  let camera=app.send(json!({"op":"motion_path","scope":missing["scope"],"camera_only":true,"revision":saved["base"],"at":missing["at"],"samples":2}))?;
  assert_eq!(camera["path"]["samples"][1], missing["exact"]);
  app.capture("only")?;
  select("cabin")?;
  let returned = app.wait(|v| both(v) && v["motion_trails"]["b"]["target"]["layer"] == "cabin")?;
  assert_eq!(&returned["motion_trails"], motion);
  app.send(json!({"op":"preview_layer","owner":"station","layer":"cabin","mode":"hidden"}))?;
  let hidden = app.wait(|v| both(v) && v["motion_trails"]["b"]["show_part"] == false)?;
  assert_eq!(hidden["motion_trails"]["a"]["show_part"], true);
  assert_eq!(hidden["motion_trails"]["a"]["target"]["layer"], "cabin");
  assert!(hidden["shown_layer_depth"]["b"].is_null());
  assert_eq!(bytes, documents(&project)?);
  // Reusing a local layer ID with a different input on another stage
  // is insufficient to establish a match.
  let layer = stage["layers"]
    .as_array_mut()
    .unwrap()
    .iter_mut()
    .find(|l| l["id"] == "cabin")
    .unwrap();
  layer["source"] = json!("cables");
  let changed = app.send(json!({"op":"apply","token":edit["token"],"edits":[
    {"op":"replace","id":"station","object":stage}
  ]}))?;
  let different = app.wait(|v| {
    v["token"] == changed["token"] && both(v) && v["motion_trails"]["a"]["unmatched"] == true
  })?;
  assert!(different["motion_trails"]["a"]["target"].is_null());
  assert!(different["shown_layer_depth"]["a"].is_null());
  app.quit()
}
