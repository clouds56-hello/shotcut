use super::*;
use review_core::Time;

fn depth(v: &Value, side: &str) -> Value {
  v["shown_layer_depth"][side].clone()
}

#[test]
fn compare_the_two_posed_centers_on_the_frames_that_are_actually_visible() -> Result<()> {
  let (_dir, project, app) = fixture("pair-depth", 860, 560)?;
  let first = app.ready()?;
  let mut scene = app.send(json!({"op":"object","id":"crossing"}))?["object"].clone();
  let duration = scene["duration"].clone();
  let cabin = scene["layers"]
    .as_array_mut()
    .context("layers")?
    .iter_mut()
    .find(|l| l["id"] == "cabin")
    .context("cabin")?;
  cabin["motion"] = json!({"kind":"inline","animation":{"duration":duration,"channels":[{
    "property":"z","keys":[{"at":Time::ZERO,"value":0.,"easing":"linear"},{"at":duration,"value":650.}]
  }]}});
  let mut new_layer = cabin.clone();
  new_layer["id"] = json!("reflection");
  scene["layers"].as_array_mut().unwrap().push(new_layer);
  let edit = app.send(json!({"op":"apply","token":first["token"],"edits":[
    {"op":"replace","id":"crossing","object":scene},
    {"op":"set_lens","id":"detail","lens":{"focus_distance":3600,"aperture":120}}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let bytes = documents(&project)?;
  let part = |id: &str| app.send(json!({"op":"layer_details","scene":"crossing","layer":id}));
  let key = |name: &str| app.send(json!({"op":"key_test","key":name}));
  let check = |at: u64, v: &Value, label: &str| -> Result<()> {
    let a = depth(v, "a");
    let b = depth(v, "b");
    let shot = app.send(json!({"op":"frame","sequence":"film","at":Time::seconds(at)}))?;
    let pic = &shot["picture"];
    let layers = pic["content"]["layers"]
      .as_array()
      .context("resolved layers")?;
    let placed = layers
      .iter()
      .find(|p| p["layer"] == "cabin")
      .context("active layer")?;
    assert_eq!(a["world_z"], 0.);
    assert_eq!(a["spatial"], false);
    assert!(a["blur_radius_px"].is_null());
    assert_eq!(b["scene"], "crossing");
    assert_eq!(b["layer"], "cabin");
    assert_eq!(b["world_z"], placed["transform"]["z"]);
    assert!(b["blur_radius_px"].as_f64().is_some_and(|n| n > 0.5));
    assert_eq!(v["shown_optics"]["b"][0]["camera"], pic["camera"]);
    assert_eq!(v["shown_optics"]["b"][0]["at"], pic["at"]);
    assert_eq!(v["shown_optics"]["a"][0]["placement"], "passengers");
    let painted = app.capture_layout(label)?;
    assert_eq!(painted["shown_layer_depth"], v["shown_layer_depth"]);
    for name in ["layer-depth-a", "layer-depth-b"] {
      assert!(
        painted["inspector_rows"]["links"][name].is_array(),
        "{label}: {name}"
      );
    }
    Ok(())
  };
  app.send(seek(7, 1))?;
  key("3")?;
  app.send(json!({"op":"compare_base"}))?;
  app.wait(|v| v["sides"] == 2 && v["ready"] == true)?;
  part("cabin")?;
  let start = app.ready()?;
  check(7, &start, "center")?;
  app.send(json!({"op":"orbit","yaw":-47.,"pitch":13.,"zoom":1.3}))?;
  for cmd in ["x", "f", "g", "g", "p", "p", "f"] {
    key(cmd)?;
    let after = app.ready()?;
    assert_eq!(
      after["shown_layer_depth"], start["shown_layer_depth"],
      "{cmd}"
    );
  }
  let delay = |blocked| app.send(json!({"op":"delay_video_test","paused":true,"blocked":blocked}));
  delay(true)?;
  app.send(seek(8, 1))?;
  let held = app.view()?;
  assert_eq!(held["ready"], false);
  assert_eq!(held["shown_layer_depth"], start["shown_layer_depth"]);
  assert_eq!(held["shown_optics"], start["shown_optics"]);
  delay(false)?;
  let next = app.ready()?;
  check(8, &next, "moved")?;
  assert_ne!(next["shown_layer_depth"], start["shown_layer_depth"]);
  let see = |mode: &str| {
    app.send(json!({"op":"preview_layer","owner":"crossing","layer":"cabin","mode":mode}))
  };
  see("hidden")?;
  assert!(depth(&app.ready()?, "b").is_null());
  see("shown")?;
  check(8, &app.ready()?, "revealed")?;
  part("reflection")?;
  let new = app.ready()?;
  assert!(depth(&new, "a").is_null());
  assert_eq!(depth(&new, "b")["layer"], "reflection");
  app.capture("added")?;
  part("cabin")?;
  key("2")?;
  let canvas = app.ready()?;
  assert!(depth(&canvas, "b").is_null());
  assert_eq!(canvas["shown_optics"], next["shown_optics"]);
  key("1")?;
  assert_eq!(app.ready()?["shown_optics"], next["shown_optics"]);
  key("3")?;
  app.send(json!({"op":"compare","revision":null}))?;
  let single = app.ready()?;
  assert!(depth(&single, "a").is_null());
  assert_eq!(depth(&single, "b"), depth(&next, "b"));
  app.send(seek(1, 1))?;
  let away = app.ready()?;
  assert!(depth(&away, "b").is_null());
  assert_eq!(away["shown_optics"]["b"][0]["shot"], "opening");
  assert_eq!(bytes, documents(&project)?);
  app.quit()
}
