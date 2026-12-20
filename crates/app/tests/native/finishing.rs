use super::*;

fn monitor_distance(a: &image::RgbImage, b: &image::RgbImage) -> f64 {
  let mut sum = 0.;
  let mut n = 0;
  for y in (125..530).step_by(2) {
    for x in (283..1070).step_by(2) {
      for c in 0..3 {
        sum += f64::from(a.get_pixel(x, y)[c].abs_diff(b.get_pixel(x, y)[c]));
        n += 1;
      }
    }
  }
  sum / f64::from(n)
}

#[test]
fn follow_type_from_a_shot_to_an_animated_scene_and_an_overlay_across_the_join() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_composition(&project)?;
  let out = capture_directory("finishing")?;
  let documents = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let snapshot = documents()?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let preview = |owner: &str, layer: &str, mode: &str| {
    app.send(json!({"op":"preview_layer","owner":owner,"layer":layer,"mode":mode}))
  };
  app.send(seek(1, 1))?;
  let old = app.ready()?;
  let before = app.capture("opening")?;
  preview("opening", "letters", "hidden")?;
  ensure!(monitor_distance(&before, &app.capture("hidden")?) > 3.);
  preview("opening", "letters", "shown")?;
  ensure!(monitor_distance(&before, &app.capture("back")?) < 0.4);
  let found = app.send(json!({"op":"find_sources","query":"First Light"}))?;
  assert!(
    found["items"]
      .as_array()
      .unwrap()
      .iter()
      .any(|x| x["id"] == "heading" && x["kind"] == "title")
  );
  app.send(json!({"op":"select_source","id":"heading"}))?;
  assert_eq!(app.ready()?["occurrences"], 2);
  app.capture("title")?;
  app
    .send(json!({"op":"visit","sequence":"film","placement":"dawn","at":{"ticks":9,"scale":4}}))?;
  assert_eq!(app.ready()?["transition"]["inspecting"], "dawn");
  app.capture("title-fade")?;
  app.send(seek(3, 1))?;
  let grid = app.capture("four")?;
  let at = app.send(json!({"op":"frame","sequence":"film","at":{"ticks":3,"scale":1}}))?;
  let layers = at["picture"]["content"]["layers"].as_array().unwrap();
  assert_eq!(layers.len(), 4);
  assert_eq!(
    layers[1]["content"]["picture"]["at"],
    json!({"ticks":5,"scale":4})
  );
  assert_eq!(
    layers[2]["content"]["picture"]["at"],
    json!({"ticks":3,"scale":2})
  );
  key("2")?;
  app.capture("canvas")?;
  key("3")?;
  app.send(json!({"op":"orbit","yaw":32.,"pitch":14.,"zoom":1.1}))?;
  app.capture("scene")?;
  key("1")?;
  app.send(seek(4, 1))?;
  let join = app.capture("wipe")?;
  preview("film", "stamp", "hidden")?;
  preview("film", "plate", "hidden")?;
  ensure!(monitor_distance(&join, &app.capture("clean")?) > 0.15);
  app.send(json!({"op":"reset_preview"}))?;
  ensure!(monitor_distance(&join, &app.capture("reset")?) < 0.4);
  app.send(json!({"op":"select_source","id":"stamp"}))?;
  assert_eq!(app.ready()?["occurrences"], 1);
  app.capture("uses")?;
  app.send(json!({"op":"pointer_test","from":[1235,475]}))?;
  let linked = app.ready()?;
  assert!(linked["source"].is_null());
  assert_eq!(linked["at"], json!({"ticks":4,"scale":1}));
  app.send(seek(1, 1))?;
  ensure!(documents()? == snapshot);
  app.send(json!({"op":"compare","revision":old["base"]}))?;
  let saved = app.capture("original")?;
  let changed = app.send(json!({"op":"apply","token":old["token"],"edits":[
    {"op":"set_text","id":"heading","text":"Last run"}
  ]}))?;
  app.wait(|v| v["token"] == changed["token"])?;
  let changed_view = app.ready()?;
  assert_eq!(changed_view["sides"], 2);
  assert_eq!(changed_view["at"], old["at"]);
  assert_eq!(changed_view["mode"], "camera");
  let pair = app.capture("wording")?;
  ensure!(monitor_distance(&saved, &pair) > 0.4);
  for y in (222..440).step_by(4) {
    for x in (274..661).step_by(4) {
      assert_eq!(
        pair.get_pixel(x, y),
        saved.get_pixel(x, y),
        "a working title leaked into A"
      );
    }
  }
  key("b")?;
  let current = app.capture("edited")?;
  ensure!(monitor_distance(&before, &current) > 2.);
  app.send(seek(3, 1))?;
  ensure!(monitor_distance(&grid, &app.capture("edited-four")?) > 0.2);
  let undo = app.send(json!({"op":"undo","token":changed["token"]}))?;
  app.wait(|v| v["token"] == undo["token"])?;
  ensure!(monitor_distance(&grid, &app.capture("undo")?) < 0.4);
  let redo = app.send(json!({"op":"redo","token":undo["token"]}))?;
  app.wait(|v| v["token"] == redo["token"])?;
  app.send(seek(3, 1))?;
  app.send(json!({"op":"play"}))?;
  let was = app.wait(|v| v["playing"] == true && v["audio_clock"] == true)?;
  let replace = app.send(json!({"op":"apply","token":redo["token"],"edits":[
    {"op":"set_text","id":"stamp","text":"07:18    /    WEST RIDGE"}
  ]}))?;
  app.wait(|v| v["token"] == replace["token"] && v["playing"] == true)?;
  let playing = app
    .wait(|v| v["playing"] == true && v["placement"] == "valley" && v["transition"].is_null())?;
  assert_eq!(playing["clock_generation"], was["clock_generation"]);
  app.send(json!({"op":"pause"}))?;
  app.send(seek(5, 1))?;
  app.capture("updated-badge")?;
  let published=app.send(json!({"op":"publish","token":replace["token"],"branch":"main","message":"Change the shared title and arrival time"}))?;
  app.wait(|v| v["token"] == published["token"])?;
  app.quit()?;
  let small = Hidden::open(&dir, &project, 860, 580, &out)?;
  small.send(seek(1, 1))?;
  small.capture("compact")?;
  small.send(seek(4, 1))?;
  small.send(json!({"op":"timeline","zoom":6.,"start":0.355}))?;
  small.capture("compact-wipe")?;
  small.send(json!({"op":"select_source","id":"heading"}))?;
  let reopened = small.ready()?;
  assert_eq!(reopened["token"], published["token"]);
  let word = small.send(json!({"op":"object","id":"heading"}))?;
  assert_eq!(word["object"]["text"], "Last run");
  small.capture("compact-title")?;
  small.quit()
}
