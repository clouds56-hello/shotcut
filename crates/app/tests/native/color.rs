use super::*;

fn monitor_patch_delta(a: &image::RgbImage, b: &image::RgbImage, x: f32) -> f64 {
  let mut total = 0.;
  let mut count = 0;
  for y in 0..70 {
    for dx in 0..100 {
      let u = (a.width() as f32 * x) as u32 + dx - 50;
      let v = (a.height() as f32 * 0.35) as u32 + y - 35;
      for (&p, q) in a.get_pixel(u, v).0.iter().zip(b.get_pixel(u, v).0) {
        total += f64::from(p.abs_diff(q));
        count += 1;
      }
    }
  }
  total / f64::from(count)
}

#[test]
fn follow_a_table_and_compare_a_single_live_pass_without_touching_history() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_color(&project)?;
  let out = capture_directory("color")?;
  let docs = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let before = docs()?;
  let app = Hidden::open(&dir, &project, 1512, 1000, &out)?;
  app.send(seek(5, 1))?;
  let view = app.ready()?;
  assert_eq!(view["shot"], "wide");
  let still = app.capture("print")?;
  let expanded = app.click_control("camera-details")?;
  assert_eq!(expanded["token"], view["token"]);
  app.capture("camera-settings")?;
  app.click_control("camera-details")?;
  let bypassed = app.click_control("bypass-shot")?;
  assert_eq!(bypassed["bypassed_grades"], json!([["wide", "valley-air"]]));
  ensure!(monitor_distance(&still, &app.capture("off")?) > 1.);
  app.send(json!({"op":"reset_preview"}))?;
  ensure!(monitor_distance(&still, &app.capture("on")?) < 0.4);
  let chart = app
    .click_control("shot-table")
    .context("follow the table in the shot inspector")?;
  assert_eq!(chart["source"], "sunrise");
  assert_eq!(chart["occurrences"], 3);
  assert_eq!(chart["table_space"], "srgb");
  let srgb = app.capture("chart")?;
  let changed = app.click_control("table-linear")?;
  assert_eq!(changed["table_space"], "linear");
  let linear = app.capture("linear")?;
  ensure!(monitor_patch_delta(&srgb, &linear, 0.365) < 0.1);
  ensure!(monitor_patch_delta(&srgb, &linear, 0.625) > 1.);
  assert_eq!(before, docs()?);
  app.send(json!({"op":"source_back"}))?;
  let back = app.ready()?;
  assert_eq!(back["at"], view["at"]);
  app.click_control("shot-table")?;
  let use_at = app.click_inspector("first-use")?;
  assert!(use_at["source"].is_null());
  assert_eq!(use_at["at"], view["at"]);
  assert_eq!(use_at["color_panel"], true);
  app.capture("color")?;
  let pair = app.click_control("compare-wide-valley-air")?;
  assert_eq!(
    pair["reference"],
    json!({"kind":"before_grade","owner":"wide","pass":"valley-air"})
  );
  assert_eq!(pair["sides"], 2);
  assert_eq!(pair["a_at"], pair["at"]);
  assert!(pair["comparison_error"].is_null());
  app.capture("valley")?;
  app.send(seek(1, 1))?;
  app.capture("away")?;
  let outside = app.ready()?;
  assert_eq!(outside["grade_uses"].as_array().unwrap().len(), 1);
  assert_eq!(outside["grade_uses"][0]["owner"], "film");
  app.send(seek(3, 1))?;
  app.capture("nested")?;
  let nested = app.ready()?;
  assert_eq!(nested["grade_uses"][0]["layers"], json!(["ne"]));
  assert_eq!(nested["grade_uses"][0]["layer_owners"], json!(["windows"]));
  assert_eq!(nested["grade_uses"][1]["layers"], json!(["sw"]));
  assert_eq!(nested["grade_uses"][0]["placement"], "panes");
  let trace = app.send(json!({"op":"color_at","sequence":"film","at":nested["at"]}))?;
  assert_eq!(trace["grades"], nested["grade_uses"]);
  app.send(seek(4, 1))?;
  let overlapping = app.ready()?;
  let paths = overlapping["grade_uses"].as_array().unwrap();
  assert_eq!(paths.len(), 4);
  assert_eq!(paths[0]["owner"], "detail");
  assert_eq!(paths[1]["owner"], "wide");
  assert_eq!(paths[2]["owner"], "wide");
  assert_ne!(paths[1]["at"], paths[2]["at"]);
  app.capture("wipe")?;
  app.send(seek(5, 1))?;
  app.ready()?;
  app.send(json!({"op":"color_panel","open":true,"focus":{"owner":"film","pass":"print"}}))?;
  let print = app.click_control("compare-film-print")?;
  assert_eq!(print["reference"]["pass"], "print");
  let two = app.capture("compare")?;
  assert_eq!(print["color_scopes"]["enabled"], false);
  assert!(print["color_scopes"]["b"].is_null());
  let measured = app.click_control("scopes")?;
  assert_eq!(measured["color_scopes"]["enabled"], true);
  for side in ["a", "b"] {
    let mut request = json!({
      "op":"measure_color","sequence":"film","at":measured["at"],"preview_edge":800,
      "from":{"kind":"working","token":view["token"]}
    });
    if side == "a" {
      request["without"] = json!({"owner":"film","pass":"print"});
    }
    let result = app.send(request)?;
    for field in ["size", "samples", "above", "below", "transparent"] {
      assert_eq!(
        measured["color_scopes"][side][field], result["report"][field],
        "{side} {field}"
      );
    }
    assert_eq!(result["report"]["samples"], 360000);
    assert_eq!(
      result["report"]["histogram"]["red"]
        .as_array()
        .unwrap()
        .len(),
      256
    );
  }
  let clean = app.capture("paired-scopes")?;
  let warned = app.click_control("zebra")?;
  assert_eq!(warned["color_warnings"], true);
  assert_eq!(warned["color_scopes"], measured["color_scopes"]);
  let striped = app.capture("stripes")?;
  ensure!(monitor_distance(&clean, &striped) > 0.08);
  app.send(json!({"op":"reset_preview"}))?;
  assert_eq!(app.ready()?["color_warnings"], false);
  assert_eq!(before, docs()?);
  app.send(json!({"op":"play"}))?;
  let playing = app.wait(|v| v["playing"] == true && v["at"] != view["at"])?;
  let edited = app.send(json!({"op":"apply","token":view["token"],"edits":[
    {"op":"set_grade","id":"film","pass":"print","grade":{"exposure":-2.}}
  ]}))?;
  let live = app.wait(|v| v["token"] == edited["token"] && v["ready"] == true)?;
  assert_eq!(live["clock_generation"], playing["clock_generation"]);
  assert_eq!(live["reference"], print["reference"]);
  assert_eq!(live["playing"], true);
  assert_eq!(live["color_scopes"]["b"]["samples"], 360000);
  app.send(json!({"op":"pause"}))?;
  app.send(seek(5, 1))?;
  let dimmed = app.ready()?;
  assert_eq!(dimmed["color_scopes"]["b"]["above"]["pixels"], 0);
  let closed = app.click_control("scopes")?;
  assert!(closed["color_scopes"]["a"].is_null());
  assert!(closed["color_scopes"]["b"].is_null());
  let dark = app.capture("dark")?;
  ensure!(monitor_distance(&two, &dark) > 3.);
  ensure!(
    monitor_patch_delta(&two, &dark, 0.34) < 0.2,
    "the bypass monitor changed"
  );
  ensure!(
    monitor_patch_delta(&two, &dark, 0.64) > 15.,
    "no visible change to the live side"
  );
  app.send(json!({"op":"apply","token":edited["token"],"edits":[
    {"op":"remove_post","id":"film","index":0},
    {"op":"set_grade","id":"wide","pass":"valley-air","grade":{
      "exposure":-0.22,"slope":[0.88,0.99,1.11],"saturation":0.9,
      "lut":{"source":"sunrise","space":"linear","amount":0.32}
    }}
  ]}))?;
  let removed = app.wait(|v| v["reference"].is_null())?;
  app.capture("removed")?;
  let after = docs()?;
  assert_eq!(before.1, after.1);
  assert_ne!(before.0, after.0);
  app.send(json!({"op":"compare","revision":removed["base"]}))?;
  let history = app.ready()?;
  assert_eq!(history["sides"], 2);
  assert_eq!(history["compare"], removed["base"]);
  app.capture("history")?;
  assert_eq!(after, docs()?);
  app.quit()?;
  let small = Hidden::open(&dir, &project, 990, 670, &out)?;
  small.send(seek(3, 1))?;
  small.ready()?;
  let opened = small.click_control("color-panel")?;
  assert_eq!(opened["color_panel"], true);
  small.capture("small")?;
  let expanded = small.click_control("expand-wide-valley-air")?;
  assert_eq!(expanded["expanded_grade"], json!(["wide", "valley-air"]));
  small.capture("small-expanded")?;
  let linked = small.click_control("shot-table")?;
  assert_eq!(linked["source"], "sunrise");
  assert_eq!(linked["table_space"], "linear");
  small.send(json!({"op":"source_back"}))?;
  small.ready()?;
  let compared = small.click_control("compare-wide-valley-air")?;
  assert_eq!(compared["reference"]["pass"], "valley-air");
  assert_eq!(compared["sides"], 2);
  small.capture("small-pair")?;
  small.send(json!({"op":"color_scopes","enabled":true}))?;
  small.capture("small-scopes")?;
  small.send(json!({"op":"mode","mode":"scene"}))?;
  let observer = small.ready()?;
  assert_eq!(observer["color_panel"], false);
  assert_eq!(observer["color_scopes"]["enabled"], false);
  assert!(observer["reference"].is_null());
  assert_eq!(after, docs()?);
  small.quit()
}

#[test]
fn compare_a_filmed_input_without_changing_the_parked_camera() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_color(&project)?;
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let before = docs();
  let out = capture_directory("source-color")?;
  let app = Hidden::open(&dir, &project, 1200, 790, &out)?;
  app.send(seek(3, 1))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  let parked = app.ready()?;
  app.send(json!({"op":"select_source","id":"wide-view","at":seek(1,2)["at"]}))?;
  app.send(json!({"op":"mode","mode":"canvas"}))?;
  app.ready()?;
  let one = app.click_control("color-panel")?;
  assert_eq!(one["mode"], "camera");
  assert_eq!(one["color_panel"], true);
  let trace = app.send(json!({"op":"color_at","source":"wide-view","at":one["at"]}))?;
  assert_eq!(trace["grades"], one["grade_uses"]);
  assert_eq!(trace["grades"].as_array().unwrap().len(), 1);
  assert_eq!(trace["grades"][0]["at"], seek(1, 1)["at"]);
  assert!(trace["grades"][0]["placement"].is_null());
  ensure!(
    app
      .send(json!({"op":"color_at","sequence":"film","source":"wide-view","at":one["at"]}))
      .is_err()
  );
  ensure!(
    app
      .send(json!({"op":"compare_grade","owner":"film","pass":"print"}))
      .is_err()
  );
  let pair = app.click_control("compare-wide-valley-air")?;
  assert_eq!(pair["reference"]["kind"], "before_grade");
  assert_eq!(pair["sides"], 2);
  assert_eq!(pair["sequence_mode"], "scene");
  assert_eq!(pair["a_at"], pair["at"]);
  let on = app.click_control("scopes")?;
  assert!(on["color_scopes"]["a"].is_object() && on["color_scopes"]["b"].is_object());
  let picture = app.capture("input-grade-pair")?;
  app.send(json!({"op":"preview_grade","owner":"wide","pass":"valley-air","enabled":false}))?;
  let bypassed = app.ready()?;
  assert!(bypassed["reference"].is_null());
  assert_eq!(bypassed["grade_uses"][0]["neutral"], true);
  app.send(json!({"op":"preview_grade","owner":"wide","pass":"valley-air","enabled":true}))?;
  app.send(json!({"op":"compare_grade","owner":"wide","pass":"valley-air"}))?;
  ensure!(monitor_distance(&picture, &app.capture("input-restored")?) < 0.5);
  app.send(json!({"op":"mode","mode":"scene"}))?;
  let scene = app.ready()?;
  assert!(scene["reference"].is_null());
  assert_eq!(scene["color_panel"], false);
  app.send(json!({"op":"select_source","id":"wide","at":seek(1,1)["at"]}))?;
  app.send(json!({"op":"color_panel","open":true}))?;
  assert_eq!(app.ready()?["grade_uses"], trace["grades"]);
  app.send(json!({"op":"select_source","id":null}))?;
  let returned = app.ready()?;
  assert_eq!(returned["mode"], parked["mode"]);
  assert_eq!(returned["at"], parked["at"]);
  assert_eq!(before, docs());
  app.quit()
}

#[test]
fn follow_a_keyed_grade_mix_through_a_trim_and_a_temporary_bypass() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_color(&project)?;
  let out = capture_directory("grade-mix")?;
  let app = Hidden::open(&dir, &project, 1030, 722, &out)?;
  let original = app.ready()?;
  let saved = fs::read(project.join("first-light.review"))?;
  let edited = app.send(json!({"op":"apply","token":original["token"],"edits":[
    {"op":"set_grade","id":"wide","pass":"valley-air","grade":{
      "amount":0.,"exposure":-3.,"lut":{"source":"sunrise","amount":0.3},
      "curves":[{"property":"amount","keys":[
        {"at":seek(1,2)["at"],"value":0.},{"at":seek(3,2)["at"],"value":1.,"easing":"hold"},
        {"at":seek(2,1)["at"],"value":0.}
      ]}]
    }}
  ]}))?;
  app.wait(|v| v["token"] == edited["token"])?;
  app.send(json!({"op":"select_source","id":"wide-view","at":seek(1,2)["at"]}))?;
  app.send(json!({"op":"color_panel","open":true,"focus":{"owner":"wide","pass":"valley-air"}}))?;
  let changes = fs::read(project.join("take.changes"))?;
  let toggle = |enabled: bool| {
    app.send(json!({"op":"preview_grade","owner":"wide","pass":"valley-air","enabled":enabled}))
  };
  for (tick, amount) in [(0, 0.), (1, 0.5), (2, 1.), (3, 0.)] {
    app.send(seek(tick, 2))?;
    let v = app.ready()?;
    let trace = app.send(json!({"op":"color_at","source":"wide-view","at":v["at"]}))?;
    assert_eq!(trace["grades"], v["grade_uses"]);
    assert_eq!(v["grade_uses"][0]["amount"], amount);
    assert_eq!(v["grade_uses"][0]["neutral"], amount == 0.);
    let ready = app.capture(&format!("mix-{tick}"))?;
    toggle(false)?;
    let off = app.ready()?;
    assert_eq!(off["grade_uses"][0]["amount"], 0.);
    let delta = monitor_patch_delta(&ready, &app.capture(&format!("bypass-{tick}"))?, 0.5);
    ensure!(
      if amount == 0. {
        delta < 0.1
      } else {
        delta > 2.
      },
      "mix {amount} delta {delta}"
    );
    toggle(true)?;
    ensure!(monitor_patch_delta(&ready, &app.capture(&format!("back-{tick}"))?, 0.5) < 0.1);
  }
  assert_eq!(changes, fs::read(project.join("take.changes"))?);
  let undo = app.send(json!({"op":"undo","token":edited["token"]}))?;
  app.wait(|v| v["token"] == undo["token"])?;
  assert!(!app.ready()?["grade_uses"][0]["neutral"].as_bool().unwrap());
  assert_eq!(saved, fs::read(project.join("first-light.review"))?);
  app.quit()
}
