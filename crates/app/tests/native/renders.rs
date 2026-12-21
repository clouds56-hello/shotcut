use super::*;
use review_core::Time;

fn frames(project: &Path) -> Result<()> {
  let pass = project.join("art");
  fs::create_dir(&pass)?;
  for n in 0..24 {
    let image = image::RgbaImage::from_fn(320, 180, |x, y| {
      let distance = (x as f64 - 45. - n as f64 * 10.).hypot(y as f64 - 90.);
      if distance < 31. {
        image::Rgba([239, 120, 26, 255])
      } else if distance < 46. {
        image::Rgba([246, 190, 41, 110])
      } else {
        image::Rgba([255, 255, 255, 0])
      }
    });
    image.save(pass.join(format!("Sun_{:04}.png", 1001 + n)))?;
  }
  Ok(())
}

fn scan(app: &Hidden) -> Result<Value> {
  app.wait(|v| {
    v["media_files"]["checked"] == true
      && v["media_files"]["progress"].is_null()
      && v["file_tiles_pending"] == 0
  })
}

#[test]
fn select_one_render_and_step_the_original_and_a_trimmed_range() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("render-input")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  frames(&project)?;
  let copies = || {
    [
      fs::read(project.join("first-light.review")).unwrap(),
      fs::read(project.join("take.changes")).unwrap(),
    ]
  };
  let initial = copies();
  let app = Hidden::open(&dir, &project, 860, 580, &out)?;
  app.press_control("import-files")?;
  let list = scan(&app)?;
  assert_eq!(list["media_files"]["png_runs"], 1);
  app.capture("file-list")?;
  let render = app.click_control("png-run-0")?;
  assert_eq!(render["media_files"]["selected"], 24);
  assert_eq!(
    render["media_files"]["render"]["step"],
    json!(Time::new(1, 24)?)
  );
  app.capture("suggestion")?;
  let slower = app.click_control("rate-down")?;
  assert_eq!(
    slower["media_files"]["render"]["step"],
    json!(Time::new(1001, 24000)?)
  );
  let trim = app.click_control("media-row-0")?;
  assert_eq!(trim["media_files"]["selected"], 23);
  assert_eq!(
    trim["media_files"]["render"]["run"]["path"],
    "art/Sun_1002.png"
  );
  assert_eq!(
    trim["media_files"]["render"]["step"],
    json!(Time::new(1001, 24000)?)
  );
  let gap = app.click_control("media-row-2")?;
  assert_eq!(gap["media_files"]["selected"], 23);
  assert!(
    gap["media_files"]["notice"]
      .as_str()
      .unwrap()
      .contains("Range kept")
  );
  assert_eq!(gap["media_files"]["render"], trim["media_files"]["render"]);
  app.capture("gap")?;
  let extend = app.click_control("media-row-0")?;
  assert_eq!(extend["media_files"]["selected"], 24);
  assert!(extend["media_files"]["notice"].is_null());
  assert_eq!(
    extend["media_files"]["render"],
    slower["media_files"]["render"]
  );
  let reset = app.click_control("match-rate")?;
  assert_eq!(
    reset["media_files"]["render"]["step"],
    json!(Time::new(1, 24)?)
  );
  let separate = app.click_control("group-png")?;
  assert!(separate["media_files"]["render"]["step"].is_null());
  app.capture("stills")?;
  app.click_control("group-png")?;
  assert!(initial == copies());
  app.press_control("confirm-import")?;
  let linked = scan(&app)?;
  assert_ne!(linked["token"], list["token"]);
  assert_eq!(linked["media_files"]["linked"], 9);
  assert_eq!(linked["media_files"]["png_runs"], 0);
  assert_eq!(linked["media_files"]["selected"], 0);
  let results = app.send(json!({"op":"find_sources","filter":{"content":"frames"}}))?;
  assert_eq!(results["total"], 1, "{results}");
  let name = results["items"][0]["id"].clone();
  app.send(json!({"op":"media_panel","open":false}))?;
  app.send(json!({"op":"select_source","id":name}))?;
  let first = app.ready()?;
  assert_eq!(first["frame_member"]["number"], 1001);
  assert_eq!(first["sample_at"], json!(Time::ZERO));
  app.capture("compact")?;
  let const_files = copies();
  app.send(seek(1, 4))?;
  assert_eq!(app.ready()?["frame_member"]["number"], 1007);
  for (key, n) in [("right", 1008), ("left", 1007)] {
    app.send(json!({"op":"key_test","key":key}))?;
    assert_eq!(app.ready()?["frame_member"]["number"], n);
  }
  app.send(json!({"op":"play"}))?;
  app.wait(|v| {
    v["frame_member"]["number"]
      .as_u64()
      .is_some_and(|n| n >= 1011)
  })?;
  app.send(json!({"op":"pause"}))?;
  app.ready()?;
  assert!(copies() == const_files);
  let command = app.send(json!({"op":"apply","token":linked["token"],"edits":[
    {"op":"create","id":"passing","name":"Passing sun","object":{"kind":"clip","source":name,
      "span":{"start":Time::new(3,48)?,"duration":Time::new(5,24)?}}}
  ]}))?;
  app.wait(|v| v["token"] == command["token"])?;
  app.send(json!({"op":"inspect_input","id":"passing","at":Time::ZERO}))?;
  let start = app.ready()?;
  assert_eq!(start["frame_member"]["number"], 1002);
  assert_eq!(start["sample_at"], json!(Time::ZERO));
  app.send(json!({"op":"step","forward":true}))?;
  let next = app.ready()?;
  assert_eq!(next["at"], json!(Time::new(1, 48)?));
  assert_eq!(next["frame_member"]["number"], 1003);
  app.click_control("clip-original")?;
  assert_eq!(app.ready()?["at"], json!(Time::new(2, 24)?));
  app.quit()?;
  let wide = Hidden::open(&dir, &project, 1400, 890, &out)?;
  wide.send(json!({"op":"inspect_input","id":name,"at":Time::millis(500)}))?;
  let current = wide.ready()?;
  assert_eq!(current["frame_member"]["path"], "art/Sun_1013.png");
  wide.capture("frame")?;
  let before = copies();
  wide.send(json!({"op":"key_test","key":"cmd-f"}))?;
  wide.send(json!({"op":"text_test","text":"Sun_1005.png"}))?;
  wide.wait(|v| v["library_counts"]["assets"] == 1 && v["library_counts"]["clips"] == 1)?;
  let search = wide.send(json!({"op":"find_sources","query":"Sun_1005.png"}))?;
  assert_eq!(search["total"], 2, "{search}");
  assert_eq!(search["items"][0]["frame"]["number"], 1005);
  wide.click_control("scope-clips")?;
  wide.capture("find-trim")?;
  let hit = wide.click_control("source-row-passing")?;
  assert_eq!(hit["at"], json!(Time::new(5, 48)?));
  assert_eq!(hit["frame_member"]["number"], 1005);
  wide.click_control("scope-assets")?;
  let original = wide.click_control(&format!("source-row-{}", name.as_str().unwrap()))?;
  assert_eq!(original["at"], json!(Time::new(4, 24)?));
  assert_eq!(original["frame_member"]["number"], 1005);
  assert!(copies() == before);
  wide.quit()?;
  Ok(())
}
