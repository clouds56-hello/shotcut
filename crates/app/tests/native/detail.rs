//! Preview detail is local to the viewer. A lower monitor limit must
//! not become an output resize, a camera edit or a transport restart.
use super::*;

fn click(app: &Hidden, key: &str) -> Result<Value> {
  let view = app.wait(|v| v["inspector_rows"]["links"][key].is_array())?;
  app.send(json!({"op":"pointer_test","from":view["inspector_rows"]["links"][key]}))?;
  app.ready()
}

fn size(width: u32, height: u32) -> Value {
  json!({"width":width,"height":height})
}

#[test]
fn choose_detail_in_an_unfamiliar_cut_with_two_different_frame_sizes() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("detail")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let app = Hidden::open(&dir, &project, 1410, 881, &out)?;
  app.send(seek(4, 1))?;
  let old = app.ready()?;
  assert_eq!(old["preview_quality"], "standard");
  assert_eq!(old["monitor_size"], size(1280, 720));
  let mut film = app.send(json!({"op":"object","id":"film"}))?["object"].clone();
  film["size"] = size(1920, 1080);
  let larger = app.send(
    json!({"op":"apply","token":old["token"],"edits":[{"op":"replace","id":"film","object":film}]}),
  )?;
  app.wait(|v| v["token"] == larger["token"] && v["ready"] == true)?;
  let before = docs();
  let parked = app.ready()?;
  app.capture("standard")?;
  assert_eq!(parked["at"], old["at"]);
  assert_eq!(parked["monitor_size"], size(1280, 720));
  assert!(
    app
      .send(json!({"op":"preview_quality","quality":"unbounded"}))
      .is_err()
  );
  let menu = click(&app, "quality")?;
  assert_eq!(menu["quality_menu"], true);
  app.capture("choices")?;
  let compact = click(&app, "quality-0")?;
  assert_eq!(compact["monitor_size"], size(640, 360));
  assert_eq!(compact["preview_quality"], "compact");
  assert_eq!(compact["quality_menu"], false);
  assert_eq!(compact["at"], parked["at"]);
  app.capture("compact")?;
  app.send(json!({"op":"compare","revision":old["base"]}))?;
  app.wait(|v| v["sides"] == 2 && v["ready"] == true)?;
  click(&app, "quality")?;
  let hd = click(&app, "quality-2")?;
  assert_eq!(hd["monitor_size"], size(1920, 1080));
  assert_eq!(hd["reference_size"], size(1280, 720));
  assert_eq!(hd["preview_edge"], 1920);
  let pair = app.capture("paired")?;
  assert_eq!(hd["monitor_zoom"]["scale"], "fit");
  assert!(
    app
      .send(json!({"op":"monitor_zoom","scale":"quad","center":[1.1,0.5]}))
      .is_err()
  );
  app.send(json!({"op":"key_test","key":"z"}))?;
  let actual = app.ready()?;
  assert_eq!(
    actual["monitor_zoom"],
    json!({"scale":"actual","center":[0.5,0.5]})
  );
  let pixels = app.capture("one-to-one")?;
  app.send(json!({"op":"pointer_test","from":[465,361],"to":[554,407]}))?;
  let shifted = app.ready()?;
  assert_eq!(shifted["monitor_zoom"]["scale"], "actual");
  assert!(shifted["monitor_zoom"]["center"][0].as_f64().unwrap() < 0.49);
  let panned = app.capture("pan")?;
  for x in [302, 728] {
    let area =
      |frame: &image::RgbImage| image::imageops::crop_imm(frame, x, 265, 315, 188).to_image();
    assert!(
      area(&pair) != area(&pixels),
      "display scale did not change pane at {x}"
    );
    assert!(
      area(&pixels) != area(&panned),
      "pan did not move pane at {x}"
    );
  }
  for (x, y, w, h) in [
    (0, 96, 252, 500),
    (1131, 96, 277, 493),
    (0, 637, 1407, 178),
    (690, 157, 3, 396),
  ] {
    let area = |frame: &image::RgbImage| image::imageops::crop_imm(frame, x, y, w, h).to_image();
    assert!(
      area(&pair) == area(&panned),
      "pan escaped the pane near {x} {y}"
    );
  }
  app.send(json!({"op":"pointer_test","from":[821,311],"double":true}))?;
  let fit = app.ready()?;
  assert_eq!(fit["monitor_zoom"]["scale"], "fit");
  app.send(json!({"op":"pointer_test","from":[821,311],"double":true}))?;
  let point = app.ready()?;
  assert!(point["monitor_zoom"]["center"][0].as_f64().unwrap() < 0.4);
  app.send(json!({"op":"key_test","key":"escape"}))?;
  let reset = app.ready()?;
  assert_eq!(reset["monitor_zoom"], hd["monitor_zoom"]);
  for key in ["presented", "at", "token", "clock_generation", "sides"] {
    assert_eq!(reset[key], hd[key], "{key}");
  }
  click(&app, "quality")?;
  app.capture("paired-dimensions")?;
  app.send(json!({"op":"key_test","key":"escape"}))?;
  let dismissed = app.ready()?;
  assert_eq!(dismissed["quality_menu"], false);
  assert_eq!(dismissed["sides"], 2);
  app.send(json!({"op":"color_panel","open":true}))?;
  app.send(json!({"op":"color_scopes","enabled":true}))?;
  let measured = app.ready()?;
  assert_eq!(measured["color_scopes"]["enabled"], true);
  for (side, from) in [
    ("a", json!({"kind":"revision","revision":old["base"]})),
    ("b", json!({"kind":"working","token":larger["token"]})),
  ] {
    let report=app.send(json!({"op":"measure_color","sequence":"film","at":measured["at"],"from":from,"preview_edge":1920}))?;
    for field in ["size", "samples", "above", "below", "transparent"] {
      assert_eq!(
        measured["color_scopes"][side][field], report["report"][field],
        "{side} {field}"
      );
    }
  }
  let plotted = app.capture("paired-scopes")?;
  click(&app, "quality")?;
  let detail = click(&app, "display-2")?;
  assert_eq!(detail["monitor_zoom"]["scale"], "double");
  assert_eq!(detail["color_scopes"], measured["color_scopes"]);
  let zoomed = app.capture("zoom-scopes")?;
  let charts =
    |frame: &image::RgbImage| image::imageops::crop_imm(frame, 273, 540, 834, 27).to_image();
  assert!(charts(&plotted) == charts(&zoomed));
  app.send(json!({"op":"color_panel","open":false}))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"orbit","yaw":-34.0,"pitch":22.0,"zoom":1.1}))?;
  let observer = app.ready()?["observer"].clone();
  assert_eq!(app.view()?["monitor_zoom"]["scale"], "fit");
  assert!(
    app
      .send(json!({"op":"monitor_zoom","scale":"double"}))
      .is_err()
  );
  app.send(json!({"op":"play"}))?;
  let started = app.wait(|v| {
    v["playing"] == true
      && v["audio_clock"] == true
      && v["audio_queued"].as_u64().is_some_and(|n| n > 0)
  })?;
  for quality in ["standard", "full_hd", "compact"] {
    let changed = app.send(json!({"op":"preview_quality","quality":quality}))?;
    assert_eq!(changed["clock_generation"], started["clock_generation"]);
    assert_eq!(changed["audio_clock"], true);
    assert_eq!(changed["observer"], observer);
  }
  let moved = app.wait(|v| v["monitor_size"] == size(640, 450) && v["at"] != started["at"])?;
  assert_eq!(moved["playing"], true);
  assert_eq!(moved["reference_size"], size(640, 450));
  assert_eq!(moved["clock_generation"], started["clock_generation"]);
  app.send(json!({"op":"pause"}))?;
  app.capture("scene")?;
  app.send(json!({"op":"mode","mode":"canvas"}))?;
  app.capture("canvas")?;
  app.send(json!({"op":"monitor_zoom","scale":"double","center":[0.8,0.7]}))?;
  app.capture("canvas-detail")?;
  app.send(json!({"op":"key_test","key":"z"}))?;
  app.send(json!({"op":"compare","revision":null}))?;
  app.send(json!({"op":"mode","mode":"camera"}))?;
  let end = app.ready()?;
  assert_eq!(end["token"], larger["token"]);
  assert_eq!(end["monitor_size"], size(640, 360));
  let output=app.send(json!({"op":"measure_color","sequence":"film","at":end["at"],"from":{"kind":"working","token":larger["token"]}}))?;
  assert_eq!(output["report"]["size"], size(1920, 1080));
  app.send(json!({"op":"select_source","id":"ridge","at":{"ticks":1,"scale":2}}))?;
  let input = app.ready()?;
  assert_eq!(input["monitor_size"], size(640, 360));
  click(&app, "quality")?;
  let unchanged = click(&app, "quality-3")?;
  assert_eq!(unchanged["at"], input["at"]);
  assert_eq!(unchanged["monitor_size"], size(1280, 720));
  assert_eq!(unchanged["sequence_at"], end["at"]);
  app.capture("original")?;
  app.send(json!({"op":"monitor_zoom","scale":"quad"}))?;
  app.capture("original-detail")?;
  click(&app, "quality")?;
  app.send(json!({"op":"select_source","id":"bells"}))?;
  let sound = app.ready()?;
  assert_eq!(sound["quality_menu"], false);
  assert_eq!(sound["monitor_zoom"]["scale"], "fit");
  assert_eq!(sound["monitor_size"], Value::Null);
  app.capture("sound")?;
  assert!(app.view()?["inspector_rows"]["links"]["quality"].is_null());
  app.send(json!({"op":"select_source","id":null}))?;
  let back = app.ready()?;
  assert_eq!(back["quality_menu"], false);
  assert_eq!(back["at"], end["at"]);
  assert_eq!(back["monitor_size"], size(1920, 1080));
  assert!(docs() == before);
  app.quit()?;

  let narrow = Hidden::open(&dir, &project, 936, 654, &out)?;
  assert_eq!(narrow.ready()?["preview_quality"], "standard");
  narrow.send(json!({"op":"mode","mode":"scene"}))?;
  narrow.send(seek(4, 1))?;
  narrow.capture("narrow")?;
  click(&narrow, "quality")?;
  narrow.capture("narrow-open")?;
  narrow.send(json!({"op":"pointer_test","from":[270.,280.]}))?;
  assert_eq!(narrow.ready()?["quality_menu"], false);
  let revert = narrow.send(json!({"op":"preview_quality","quality":"uhd"}))?;
  assert_eq!(revert["preview_edge"], 3840);
  narrow.send(json!({"op":"preview_quality","quality":"compact"}))?;
  narrow.send(json!({"op":"mode","mode":"camera"}))?;
  narrow.send(json!({"op":"monitor_zoom","scale":"quad","center":[0.,0.]}))?;
  narrow.capture("narrow-detail")?;
  narrow.ready()?;
  assert!(before == docs());
  narrow.quit()
}
