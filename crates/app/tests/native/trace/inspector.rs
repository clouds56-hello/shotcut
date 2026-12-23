//! The right panel, its links and the input list should all refer to
//! the same picture while the timeline moves ahead of the renderer.
use super::{position::hold, *};
use review_core::Time;

fn composition(label: &str) -> Result<(tempfile::TempDir, PathBuf, Hidden)> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_composition(&project)?;
  let app = Hidden::open(&dir, &project, 1400, 803, &capture_directory(label)?)?;
  Ok((temp, project, app))
}

fn input_times(view: &Value, id: &str) -> Vec<Value> {
  view["inspector_rows"]["samples"]
    .as_array()
    .unwrap()
    .iter()
    .filter(|item| item["id"] == id)
    .map(|item| item["time"].clone())
    .collect()
}

#[test]
fn follow_the_selected_input_at_its_visible_time_across_a_held_cut() -> Result<()> {
  let (_temp, project, app) = composition("inspector-clock")?;
  let docs = documents(&project)?;
  let t = Time::millis;
  app.send(seek(3, 1))?;
  app.send(json!({"op":"layer_details","scene":"windows","layer":"ne"}))?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"frame_inputs","open":true}))?;
  let visible = |v: &Value| {
    let links = &v["inspector_rows"]["links"];
    links["selected-input"].is_array() && links["film-windows-ne"].is_array()
  };
  app.wait(visible)?;
  let crop = |image: &image::RgbImage| {
    image::imageops::crop_imm(image, image.width() - 262, 99, 250, 200).to_image()
  };
  let original = crop(&app.capture("before")?);
  let shown = app.view()?;
  assert_eq!(shown["inspected_picture"]["local"], json!(t(1000)));
  assert_eq!(input_times(&shown, "near-view"), [json!(t(1000))]);
  let selected = &shown["frame_inputs"]["outline"]["selected"];
  assert!(selected.is_number());
  hold(&app, true)?;
  for (at, placement, label) in [(3400, "panes", "same"), (5400, "valley", "later")] {
    app.send(json!({"op":"seek","at":t(at)}))?;
    let photo = app.readback(label)?;
    let held = app.view()?;
    assert_eq!(held["placement"], placement);
    assert_eq!(held["at"], json!(t(at)));
    assert_eq!(held["shown_at"], shown["at"]);
    assert_eq!(held["inspected_picture"]["placement"], "panes");
    assert_eq!(held["inspected_picture"]["local"], json!(t(1000)));
    assert_eq!(held["inspected_picture"]["held"], true);
    assert_eq!(held["frame_inputs"]["outline"]["selected"], *selected);
    assert!(visible(&held));
    assert_eq!(input_times(&held, "near-view"), [json!(t(1000))]);
    ensure!(
      crop(&photo) == original,
      "the inspector ran ahead of the picture at {at}"
    );
  }
  app.press_control("film-windows-ne")?;
  hold(&app, false)?;
  let source = app.ready()?;
  assert_eq!(source["source"], "near-view");
  assert_eq!(source["at"], json!(t(1000)));
  assert_eq!(source["inspected_picture"]["shot"], "detail");
  assert_eq!(source["inspected_picture"]["local"], json!(t(1250)));
  assert_eq!(source["sequence_at"], shown["at"]);
  let back = app.click_control("frame-back")?;
  assert_eq!(back["inspected_picture"], shown["inspected_picture"]);
  assert_eq!(back["expanded_layer"], shown["expanded_layer"]);
  assert_eq!(back["at"], shown["at"]);
  assert_eq!(back["token"], shown["token"]);
  let stage = app.click_control("selected-input")?;
  assert_eq!(stage["source"], "crossing");
  assert_eq!(stage["at"], json!(t(4750)));
  assert_eq!(stage["sequence_at"], shown["at"]);
  assert_eq!(docs, documents(&project)?);
  app.quit()
}

#[test]
fn keep_the_inspected_side_until_the_dissolve_leaves_the_screen() -> Result<()> {
  let (_temp, project, app) = composition("inspector-side")?;
  let docs = documents(&project)?;
  app.send(seek(4, 1))?;
  app.send(json!({"op":"inspect_transition","placement":"panes"}))?;
  app.send(json!({"op":"layer_details","scene":"windows","layer":"ne"}))?;
  app.send(json!({"op":"frame_inputs","open":true}))?;
  let first = app.capture_layout("outgoing")?;
  assert_eq!(first["inspected_picture"]["placement"], "panes");
  assert!(first["frame_inputs"]["outline"]["selected"].is_number());
  hold(&app, true)?;
  app.send(seek(8, 1))?;
  app.readback("held")?;
  let pending = app.view()?;
  assert!(pending["transition"].is_null());
  assert_eq!(pending["inspected_picture"]["placement"], "panes");
  assert_eq!(
    pending["frame_inputs"]["outline"],
    first["frame_inputs"]["outline"]
  );
  app.press_control("film-windows-ne")?;
  hold(&app, false)?;
  let source = app.ready()?;
  assert_eq!(source["source"], "near-view");
  assert_eq!(source["sequence_at"], first["at"]);
  let back = app.click_control("frame-back")?;
  assert_eq!(back["transition"]["inspecting"], "panes");
  assert_eq!(back["inspected_picture"], first["inspected_picture"]);
  app.send(json!({"op":"inspect_transition","placement":"valley"}))?;
  let other = app.ready()?;
  assert_eq!(other["inspected_picture"]["placement"], "valley");
  assert_eq!(other["presented"], back["presented"]);
  hold(&app, true)?;
  app.send(seek(8, 1))?;
  assert_eq!(app.view()?["inspected_picture"]["placement"], "valley");
  hold(&app, false)?;
  let next = app.ready()?;
  assert_eq!(next["inspected_picture"]["placement"], "passengers");
  assert_eq!(next["inspected_picture"]["held"], false);
  assert_eq!(docs, documents(&project)?);
  app.quit()
}

#[test]
fn keep_pose_numbers_with_their_retained_document() -> Result<()> {
  let (_tmp, project, app) = fixture("inspector-pose", 860, 560)?;
  app.send(seek(4, 1))?;
  app.send(json!({"op":"layer_details","scene":"crossing","layer":"cabin"}))?;
  let first = app.wait(|v| {
    v["ready"] == true
      && v["pending"] == 0
      && v["inspector_rows"]["links"]["layer-surface"].is_array()
  })?;
  let label = &first["inspector_rows"]["links"]["layer-surface"];
  let x = label[0].as_f64().unwrap() as u32;
  let y = label[1].as_f64().unwrap() as u32;
  let field =
    |p: &image::RgbImage| image::imageops::crop_imm(p, x - 102, y - 6, 204, 12).to_image();
  let old = field(&app.capture("before")?);
  hold(&app, true)?;
  let change = app.send(json!({"op":"apply","token":first["token"],"edits":[
    {"op":"set_opacity","id":"crossing","layer":"cabin","opacity":0.27}
  ]}))?;
  app.wait(|v| v["token"] == change["token"] && v["held_token"] == first["token"])?;
  let docs = documents(&project)?;
  ensure!(
    field(&app.readback("held")?) == old,
    "opacity changed before the picture"
  );
  hold(&app, false)?;
  let current = app.capture("arrived")?;
  ensure!(field(&current) != old, "new opacity never appeared");
  assert_eq!(app.view()?["token"], change["token"]);
  assert_eq!(docs, documents(&project)?);
  app.quit()
}

#[test]
fn a_held_scene_keeps_the_outgoing_pose_in_both_monitors() -> Result<()> {
  let (_temp, project, app) = composition("inspector-trails")?;
  // Move the incoming shot by half a second. Aligning to that placement
  // would silently move A to another time on the very same join.
  let t = Time::millis;
  let work = app.send(json!({"op":"apply","token":app.ready()?["token"],"edits":[
    {"op":"set_transition","id":"film","placement":"valley","transition":{
      "from":"panes","duration":t(500)
    }}
  ]}))?;
  app.wait(|v| v["token"] == work["token"])?;
  let docs = documents(&project)?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"compare_by","mode":"placement"}))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"seek","at":t(4200)}))?;
  app.send(json!({"op":"inspect_transition","placement":"panes"}))?;
  app.send(json!({"op":"motion_point","scene":"windows","layer":"ne","uv":[0.4,0.55]}))?;
  app.send(json!({"op":"frame_inputs","open":true}))?;
  let shown = app.wait(|v| {
    v["ready"] == true
      && v["pending"] == 0
      && ["a", "b"]
        .iter()
        .all(|s| v["motion_trails"][s]["exact"]["at"] == json!(t(4200)))
  })?;
  for pane in ["a", "b"] {
    assert_eq!(shown["motion_trails"][pane]["scope"]["placement"], "panes");
    assert_eq!(shown["shown_transition"][pane]["inspecting"], "panes");
  }
  assert!(shown["motion_trails"]["offset"].is_object());
  let crop =
    |image: &image::RgbImage| image::imageops::crop_imm(image, 265, 100, 848, 294).to_image();
  let original = crop(&app.capture("outgoing")?);
  hold(&app, true)?;
  app.send(seek(8, 1))?;
  let waiting = app.readback("held")?;
  let held = app.view()?;
  assert_eq!(held["placement"], "passengers");
  assert_eq!(held["inspected_picture"]["placement"], "panes");
  for key in [
    "shown_at",
    "shown_a_at",
    "shown_b_at",
    "shown_transition",
    "shown_motion_point",
    "motion_trails",
  ] {
    assert_eq!(held[key], shown[key], "{key}");
  }
  ensure!(
    crop(&waiting) == original,
    "the point or path left the held scene"
  );
  hold(&app, false)?;
  let next = app.ready()?;
  assert_eq!(next["inspected_picture"]["placement"], "passengers");
  assert_eq!(next["shown_a_at"], json!(t(7500)));
  assert_eq!(next["shown_b_at"], json!(t(8000)));
  assert_ne!(next["motion_trails"]["b"]["scope"]["placement"], "panes");
  ensure!(
    crop(&app.capture("arrived")?) != original,
    "missing replacement"
  );
  // The shortcut acts on the outlined drawing, even if the playhead
  // has already moved to a shot that cannot frame this layer.
  app.send(json!({"op":"seek","at":t(4200)}))?;
  app.send(json!({"op":"inspect_transition","placement":"panes"}))?;
  app.ready()?;
  hold(&app, true)?;
  app.send(seek(8, 1))?;
  app.send(json!({"op":"key_test","key":"f"}))?;
  hold(&app, false)?;
  let framed = app.ready()?;
  assert_eq!(framed["at"], shown["at"]);
  assert_eq!(framed["inspected_picture"], shown["inspected_picture"]);
  assert_eq!(framed["frame_layer"], true);
  assert_eq!(docs, documents(&project)?);
  app.quit()
}

#[test]
fn the_visible_camera_owns_its_key_count_until_a_live_edit_arrives() -> Result<()> {
  let (_tmp, project, app) = fixture("inspector-keys", 1400, 803)?;
  let t = Time::millis;
  app.send(seek(4, 1))?;
  let before = app.capture("before")?;
  let first = app.view()?;
  let button = &first["inspector_rows"]["links"]["prev-camera-key"];
  let x = button[0].as_f64().unwrap() as u32;
  let y = button[1].as_f64().unwrap() as u32;
  let count =
    |image: &image::RgbImage| image::imageops::crop_imm(image, x - 33, y - 7, 22, 14).to_image();
  hold(&app, true)?;
  let edit = app.send(json!({"op":"apply","token":first["token"],"edits":[
    {"op":"set_motion","id":"wide","motion":{"kind":"inline","animation":{
      "duration":t(3500),"channels":[
        {"property":"zoom","keys":[
          {"at":t(0),"value":1.1},{"at":t(1000),"value":1.2},
          {"at":t(2000),"value":1.5},{"at":t(3500),"value":1.3}]}
      ]}}}
  ]}))?;
  let pending = app.wait(|v| v["token"] == edit["token"] && v["held_token"] == first["token"])?;
  let saved = documents(&project)?;
  assert_ne!(pending["camera_keys"], first["camera_keys"]);
  ensure!(
    count(&app.readback("held")?) == count(&before),
    "the new timeline changed the visible camera key count"
  );
  app.press_control("next-camera-key")?;
  assert_eq!(app.view()?["at"], first["at"]);
  hold(&app, false)?;
  let after = app.capture("after")?;
  ensure!(
    count(&after) != count(&before),
    "the new key count never appeared"
  );
  assert_eq!(app.click_control("next-camera-key")?["at"], json!(t(4500)));
  assert_eq!(saved, documents(&project)?);
  app.quit()
}
