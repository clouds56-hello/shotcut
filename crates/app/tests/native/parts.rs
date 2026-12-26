use super::*;

fn portraits_ready(v: &Value, at: &Value) -> bool {
  let rows = &v["inspector_rows"];
  v["pending"] == 0
    && rows["ready"] == rows["visible"]
    && ["lead-skis", "echo-skis"].iter().all(|layer| {
      rows["links"][format!("portrait-{layer}")].is_array()
        && rows["samples"].as_array().is_some_and(|samples| {
          samples.iter().any(|s| {
            s["branch"] == true && s["id"] == "downhill" && s["layer"] == *layer && s["time"] == *at
          })
        })
    })
}

/// Both subjects have the same root artwork. Measure their jackets in the
/// actual GPUI squares, without relying on fixed inspector coordinates.
fn jacket_pixels(frame: &image::RgbImage, center: &Value) -> [usize; 2] {
  let [x, y] = [0, 1].map(|i| center[i].as_f64().unwrap().round() as u32);
  let mut counts = [0, 0];
  for pixel in image::imageops::crop_imm(frame, x - 18, y - 18, 36, 36)
    .to_image()
    .pixels()
  {
    let [r, g, b] = pixel.0.map(i16::from);
    counts[0] += usize::from(r > 145 && r > g + 70 && r > b + 64);
    counts[1] += usize::from(g > 110 && b > 115 && g > r + 55);
  }
  counts
}

fn listed(v: &Value, layer: &str) -> bool {
  v["layer_browser"]["open"]
    .as_array()
    .is_some_and(|ids| ids.iter().any(|id| id == layer))
}

#[test]
fn follow_a_shared_role_to_one_rider_without_changing_the_movie() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_motion(&project)?;
  let out = capture_directory("parts")?;
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let before = docs();
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  app.send(seek(7, 1))?;
  let start = app.ready()?;
  let lookup = app.send(json!({"op":"scene_parts","scene":"downhill"}))?;
  let initial = &start["layer_browser"];
  assert_eq!(initial["tree"], true);
  let count = lookup["parts"].as_array().unwrap().len();
  assert_eq!(initial["total"], count);
  assert_eq!(count, 45);
  assert_eq!(initial["shown"], 7);
  let main = app.capture("movie")?;
  let cue = app.click_control("binding-lead-turns")?;
  assert_eq!(cue["layer_browser"]["bindings"], json!(["lead-turns"]));
  app.wait(|v| v["inspector_rows"]["links"]["role-lead-turns-grip"].is_array())?;
  app.capture("roles")?;
  let hand = app.click_control("role-lead-turns-grip")?;
  assert_eq!(hand["expanded_layer"], json!(["downhill", "lead-glove"]));
  assert_eq!(hand["layer_browser"]["root"], "lead-skis");
  assert!(listed(&hand, "lead-skis") && !listed(&hand, "echo-skis"));
  app.wait(|v| v["inspector_rows"]["links"]["selected-input"].is_array())?;
  ensure!(monitor_distance(&main, &app.capture("hand")?) < 0.5);
  let back = app.click_control("related-Parent-lead-skis")?;
  assert_eq!(back["expanded_layer"][1], "lead-skis");
  let folded = app.click_control("branch-lead-skis")?;
  assert!(!listed(&folded, "lead-skis"));
  app.send(json!({"op":"layer_details","scene":"downhill","layer":null}))?;
  app.click_inspector("binding-lead-turns")?;
  let flat = app.click_inspector("layer-tree")?;
  assert_eq!(flat["layer_browser"]["tree"], false);
  assert_eq!(flat["layer_browser"]["shown"], count);
  app.capture("stack")?;
  let tree = app.click_inspector("layer-tree")?;
  assert_eq!(tree["layer_browser"]["shown"], initial["shown"]);
  let both = app.wait(|v| portraits_ready(v, &seek(9, 2)["at"]))?;
  let roots = app.capture("roots")?;
  let links = &both["inspector_rows"]["links"];
  let red = jacket_pixels(&roots, &links["portrait-lead-skis"]);
  let teal = jacket_pixels(&roots, &links["portrait-echo-skis"]);
  ensure!(
    red[0] > teal[0] + 6 && teal[1] > red[1] + 6,
    "Jacket colors {red:?} and {teal:?}"
  );
  let boards = app.click_control("portrait-lead-skis")?;
  assert_eq!(boards["source"], "boards");
  app.send(json!({"op":"source_back"}))?;
  let parent = app.ready()?;
  assert_eq!(parent["at"], start["at"]);
  assert_eq!(parent["layer_browser"], tree["layer_browser"]);
  let pose = app.click_inspector("pose-downhill-lead-skis")?;
  assert_eq!(pose["expanded_layer"][1], "lead-skis");
  let collapsed = app.click_control("pose-downhill-lead-skis")?;
  assert!(collapsed["expanded_layer"].is_null());
  let arms = app.click_inspector("branch-lead-skis")?;
  assert!(listed(&arms, "lead-skis"));
  app.capture("children")?;
  app.click_inspector("binding-echo-turns")?;
  let echo = app.click_control("role-echo-turns-grip")?;
  assert_eq!(echo["expanded_layer"][1], "echo-glove");
  assert_eq!(echo["layer_browser"]["root"], "echo-skis");
  ensure!(monitor_distance(&main, &app.capture("echo")?) < 0.5);
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"frame_layer","enabled":true}))?;
  let focus = app.capture("focus")?;
  let closed = app.click_inspector("branch-echo-skis")?;
  assert_eq!(closed["expanded_layer"], echo["expanded_layer"]);
  assert_eq!(closed["frame_layer"], true);
  assert!(!listed(&closed, "echo-skis"));
  ensure!(monitor_distance(&focus, &app.capture("folded")?) < 0.5);
  let reopen = app.click_inspector("folded-selection")?;
  assert!(listed(&reopen, "echo-skis"));
  assert_eq!(reopen["expanded_layer"], echo["expanded_layer"]);
  let curve = app.click_inspector("cue-echo-turns")?;
  assert_eq!(curve["source"], "carve");
  assert_eq!(curve["at"], json!({"ticks":101,"scale":20}));
  app.send(json!({"op":"source_back"}))?;
  let returned = app.ready()?;
  assert_eq!(returned["expanded_layer"], echo["expanded_layer"]);
  assert_eq!(returned["layer_browser"], reopen["layer_browser"]);
  assert_eq!(returned["at"], start["at"]);
  assert_eq!(returned["token"], start["token"]);
  app.send(json!({"op":"select_source","id":"downhill","at":seek(1,1)["at"]}))?;
  app.send(json!({"op":"layer_details","scene":"downhill","layer":null}))?;
  app.send(json!({"op":"layer_branch","scene":"downhill","layer":"echo-skis","open":false}))?;
  app.reveal_inspector("portrait-lead-glove")?;
  let partial = app.wait(|v| {
    v["inspector_rows"]["links"]["portrait-lead-glove"].is_array() && v["pending"] == 0
  })?;
  assert!(
    !partial["inspector_rows"]["samples"]
      .as_array()
      .unwrap()
      .iter()
      .any(|s| s["layer"] == "echo-skis")
  );
  app.send(json!({"op":"layer_branch","scene":"downhill","layer":"lead-skis","open":false}))?;
  app.reveal_inspector("portrait-echo-skis")?;
  let parked = app.wait(|v| portraits_ready(v, &seek(1, 1)["at"]))?;
  app.send(json!({"op":"play"}))?;
  let playing = app.wait(|v| {
    v["playing"] == true
      && v["presented"].as_u64().unwrap() >= parked["presented"].as_u64().unwrap() + 4
  })?;
  assert_ne!(parked["at"], playing["at"]);
  assert!(portraits_ready(&playing, &parked["at"]));
  app.send(json!({"op":"pause"}))?;
  let paused = app.wait(|v| v["ready"] == true && portraits_ready(v, &v["at"]))?;
  assert_ne!(parked["at"], paused["at"]);
  assert_eq!(before, docs());
  app.quit()
}

#[test]
fn track_a_reparented_part_during_playback_without_taking_over_scroll() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_motion(&project)?;
  let out = capture_directory("parts-compact")?;
  let app = Hidden::open(&dir, &project, 860, 580, &out)?;
  app.send(seek(3, 1))?;
  let start = app.ready()?;
  let parts = |v: &Value| v["inspector_rows"]["links"]["selected-input"].is_array();
  let select = json!({"op":"layer_details","scene":"downhill","layer":"lead-helmet"});
  app.send(select.clone())?;
  let old = app.wait(parts)?;
  assert_eq!(old["layer_browser"]["root"], "lead-skis");
  assert!(listed(&old, "lead-skis") && listed(&old, "lead-coat"));
  // The helmet is fixed in the local frame. The parent moves its
  // scene-space X, without changing either of the first two columns.
  let original = app.capture("selected")?;
  let labels = app.view()?["inspector_rows"]["links"].clone();
  assert!(labels["pose-z"].is_array());
  let x = labels["pose-x"][0]
    .as_f64()
    .context("center of the X row")? as u32;
  let y = labels["pose-x"][1].as_f64().unwrap() as u32;
  let cells = |frame: &image::RgbImage| {
    // Three equal columns on the compact inspector, excluding the gutters.
    [x - 51, x - 3, x + 45]
      .map(|left| image::imageops::crop_imm(frame, left, y - 7, 45, 14).to_image())
  };
  let [base, motion, scene] = cells(&original);
  app.send(seek(7, 2))?;
  let [base2, motion2, scene2] = cells(&app.capture("parent-moved")?);
  assert_eq!(
    app.view()?["inspector_rows"]["links"]["pose-x"],
    labels["pose-x"]
  );
  ensure!(
    base == base2 && motion == motion2 && scene != scene2,
    "the pose columns did not follow the parent"
  );
  app.send(seek(3, 1))?;
  app.ready()?;
  let root = app.click_control("root-pose")?;
  assert_eq!(root["expanded_layer"][1], "lead-skis");
  app.send(select.clone())?;
  app.wait(parts)?;
  let mut stage = app.send(json!({"op":"object","id":"downhill"}))?["object"].clone();
  let helmet = stage["rig"]["constraints"]
    .as_array_mut()
    .unwrap()
    .iter_mut()
    .find(|link| link["layer"] == "lead-helmet")
    .unwrap();
  helmet["target"]["layer"] = json!("echo-coat");
  stage["layers"].as_array_mut().unwrap().rotate_right(4);
  app.send(json!({"op":"play"}))?;
  let playing = app.wait(|v| v["playing"] == true && v["at"] != start["at"])?;
  let edited = app.send(json!({"op":"apply","token":old["token"],"edits":[
    {"op":"replace","id":"downhill","object":stage}
  ]}))?;
  let after = app.wait(|v| v["token"] == edited["token"] && listed(v, "echo-coat") && parts(v))?;
  assert_eq!(after["expanded_layer"], old["expanded_layer"]);
  assert_eq!(after["clock_generation"], playing["clock_generation"]);
  assert_eq!(after["playing"], true);
  assert_eq!(after["layer_browser"]["root"], "echo-skis");
  app.send(json!({"op":"pause"}))?;
  app.capture("relinked")?;
  app.send(json!({"op":"scroll_test","at":[780,240],"delta":7000.0}))?;
  app.wait(|v| !parts(v))?;
  let undone = app.send(json!({"op":"undo","token":edited["token"]}))?;
  app.wait(|v| v["token"] == undone["token"] && v["layer_browser"]["root"] == "lead-skis")?;
  let reverted = app.ready()?;
  assert!(!parts(&reverted));
  app.capture("still-at-top")?;
  app.send(select)?;
  app.wait(parts)?;
  app.send(json!({"op":"compare","revision":old["base"]}))?;
  let ab = app.ready()?;
  assert_eq!(ab["sides"], 2);
  assert_eq!(ab["layer_browser"]["root"], "lead-skis");
  app.capture("compact-pair")?;
  app.send(json!({"op":"compare","revision":null}))?;
  app.send(json!({"op":"layer_branch","scene":"downhill","layer":"lead-skis","open":false}))?;
  app.send(json!({"op":"layer_details","scene":"downhill","layer":null}))?;
  app.send(json!({"op":"scene_lanes","scene":"downhill"}))?;
  app.send(seek(4, 1))?;
  let lanes = app.ready()?;
  let actual = lanes["scene_lanes"]["rows"].as_u64().unwrap();
  assert!(actual >= lanes["layer_browser"]["total"].as_u64().unwrap());
  let first = "lane-name-0";
  let lane = app.click_control(first)?;
  assert_eq!(lane["expanded_layer"][0], "downhill");
  assert_eq!(lane["layer_browser"]["root"], "lead-skis");
  assert!(listed(&lane, "lead-skis"));
  app.wait(parts)?;
  app.capture("lane")?;
  app.send(json!({"op":"scene_lanes","scene":null}))?;
  let edit = app.send(json!({"op":"apply","token":undone["token"],"edits":[
    {"op":"create","id":"saved","name":"Saved pass","object":{"kind":"clip","source":"detail",
     "span":{"start":{"ticks":1,"scale":2},"duration":{"ticks":2,"scale":1}}}}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let docs = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let after = docs();
  for source in ["downhill", "saved"] {
    app.send(json!({"op":"select_source","id":source,"layer":"lead-sleeve"}))?;
    let active = app.wait(parts)?;
    assert_eq!(active["layer_browser"]["root"], "lead-skis");
    assert!(listed(&active, "lead-arm"));
    app.capture(source)?;
  }
  assert_eq!(after, docs());
  app.quit()
}

#[test]
fn a_fade_does_not_erase_the_group_thumbnail_or_change_the_eye() -> Result<()> {
  use review_core::Time;
  let (_tmp, project, app) = fixture("fading-group", 860, 588)?;
  let start = app.ready()?;
  let duration = json!({"ticks":5,"scale":2});
  let size = json!({"width":1600,"height":900});
  let layer = |id: &str, x: i32| {
    json!({
      "id":id,"source":"crossing","span":{"start":Time::ZERO,"duration":duration},
      "transform":{"x":x,"width":800,"height":450}
    })
  };
  let mut fade = layer("faded", 400);
  fade["motion"] = json!({"kind":"inline","animation":{"duration":duration,"channels":[
    {"property":"opacity","keys":[{"at":Time::ZERO,"value":0},{"at":Time::seconds(1),"value":1}]}
  ]}});
  let edit = app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"create","id":"pair","name":"Pair","object":{
      "kind":"scene_2d","size":size,"duration":duration,"layers":[layer("normal",-400),fade]}},
    {"op":"replace","id":"opening","object":{"kind":"shot","size":size,"source":"pair","duration":duration}}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"] && v["ready"] == true)?;
  let before = documents(&project)?;
  let sample = |name: &str, ms: u64| -> Result<image::RgbImage> {
    let at = json!(Time::millis(ms));
    let stable = app.wait(|v| {
      let rows = &v["inspector_rows"];
      v["at"] == at
        && v["pending"] == 0
        && v["ready"] == true
        && rows["ready"] == rows["visible"]
        && ["normal", "faded"]
          .iter()
          .all(|s| rows["links"][format!("portrait-{s}")].is_array())
    })?;
    assert_eq!(stable["token"], edit["token"]);
    let frame = app.capture(name)?;
    let cut = |id: &str| {
      let center = &stable["inspector_rows"]["links"][format!("portrait-{id}")];
      let [x, y] = [0, 1].map(|i| center[i].as_f64().unwrap().round() as u32);
      image::imageops::crop_imm(&frame, x - 18, y - 18, 36, 36).to_image()
    };
    let full = cut("normal");
    let faded = cut("faded");
    let different = full
      .pixels()
      .zip(faded.pixels())
      .filter(|(a, b)| a != b)
      .count();
    ensure!(
      different < 12,
      "{name}: {different} thumbnail pixels changed"
    );
    let color = full
      .pixels()
      .filter(|p| p.0.iter().max().unwrap() - p.0.iter().min().unwrap() > 30)
      .count();
    ensure!(color > 100, "no drawing");
    Ok(image::imageops::crop_imm(&frame, 223, 125, 381, 170).to_image())
  };
  app.send(seek(0, 1))?;
  sample("before-entrance", 0)?;
  app.send(seek(1, 2))?;
  let half = sample("halfway", 500)?;
  app.click_control("eye-pair-faded")?;
  assert_ne!(sample("muted", 500)?, half);
  app.click_control("eye-pair-faded")?;
  assert_eq!(sample("restored", 500)?, half);
  let opened = app.click_control("portrait-faded")?;
  assert_eq!(opened["source"], "crossing");
  assert_eq!(opened["at"], json!(Time::millis(500)));
  app.send(json!({"op":"source_back"}))?;
  sample("back", 500)?;
  assert_eq!(documents(&project)?, before);
  app.quit()
}

#[test]
fn open_complete_nested_scenes_before_individual_overlays() -> Result<()> {
  use review_core::Time;
  let (_tmp, project, app) = fixture("scene-portraits", 860, 588)?;
  let start = app.ready()?;
  let duration = json!({"ticks":5,"scale":2});
  let size = json!({"width":1600,"height":900});
  let layer = |id: &str, source: &str, x: i32, offset: u64| {
    json!({"id":id,"source":source,"span":{"start":Time::ZERO,"duration":duration},
      "offset":Time::millis(offset),"transform":{"x":x,"width":800,"height":450}})
  };
  // Two uses of the same animated scene, with different input times.
  // In authored stack order the loose drawing covers both.
  let changed = app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"create","id":"split","name":"Split screen","object":{
      "kind":"scene_2d","size":size,"duration":duration,"layers":[
        layer("left", "crossing", -400, 250),
        layer("right", "crossing", 400, 1000),
        layer("border", "forest", 0, 0)
      ]}},
    {"op":"replace","id":"opening","object":{
      "kind":"shot","size":size,"source":"split","duration":duration}}
  ]}))?;
  app.wait(|v| v["token"] == changed["token"] && v["ready"] == true)?;
  app.send(seek(1, 2))?;
  let at = json!(Time::millis(500));
  let before = documents(&project)?;
  let visible = app.wait(|v| {
    let rows = &v["inspector_rows"];
    v["at"] == at
      && v["ready"] == true
      && v["pending"] == 0
      && rows["ready"] == rows["visible"]
      && ["left", "right"]
        .iter()
        .all(|key| rows["links"][format!("portrait-{key}")].is_array())
  })?;
  assert_eq!(visible["layer_browser"]["scenes_first"], true);
  let samples = visible["inspector_rows"]["samples"].as_array().unwrap();
  for key in ["left", "right"] {
    assert!(
      samples
        .iter()
        .any(|s| s["id"] == "split" && s["layer"] == key && s["time"] == at)
    );
  }
  let preview = app.capture("two-performances")?;
  let flat = app.click_control("layer-tree")?;
  assert_eq!(flat["layer_browser"]["scenes_first"], false);
  assert!(flat["inspector_rows"]["links"]["pose-split-border"].is_array());
  let restored = app.click_control("layer-tree")?;
  assert_eq!(restored["layer_browser"], visible["layer_browser"]);
  for (side, millis) in [("left", 750), ("right", 1500)] {
    let inside = app.click_control(&format!("portrait-{side}"))?;
    assert_eq!(inside["source"], "crossing");
    assert_eq!(inside["at"], json!(Time::millis(millis)));
    app.send(json!({"op":"source_back"}))?;
    let back = app.ready()?;
    for field in ["source", "placement", "token", "at", "layer_browser"] {
      assert_eq!(back[field], visible[field], "{field}");
    }
  }
  let solo = app.click_control("solo-split-right")?;
  assert_eq!(solo["token"], visible["token"]);
  let single = app.capture("one-performance")?;
  let bounds = |im: &image::RgbImage| image::imageops::crop_imm(im, 223, 125, 381, 170).to_image();
  assert_ne!(bounds(&preview), bounds(&single));
  app.click_control("solo-split-right")?;
  assert_eq!(bounds(&preview), bounds(&app.capture("both-again")?));
  assert_eq!(before, documents(&project)?);
  app.quit()
}

#[test]
fn open_the_pose_on_the_selected_layer_and_switch_to_shared_motion() -> Result<()> {
  use review_core::Time;
  let (_tmp, project, app) = fixture("layer-performance", 860, 588)?;
  let start = app.ready()?;
  let ms = Time::millis;
  let size = json!({"width":1600,"height":900});
  let pane = |id: &str, x: i32, value: Value| {
    json!({
      "id":id,"source":"crossing","span":{"start":ms(0),"duration":ms(2500)},
      "offset":ms(250),"controls":{"scene":"crossing","values":{"hide":value}},
      "transform":{"x":x,"width":800,"height":450}
    })
  };
  let keyed =
    json!({"keys":[{"at":ms(0),"value":1},{"at":ms(500),"value":1},{"at":ms(1250),"value":0}]});
  let changed = app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"set_rig","id":"crossing","rig":{"morphs":[
      {"id":"hide","keys":[{"at":ms(0),"value":0}],"control":{"min":0,"max":1},
        "opacity_targets":{"cabin":-1}}
    ]}},
    {"op":"create","id":"wall","name":"Views","object":{
      "kind":"scene_2d","size":size,"duration":ms(2500),"layers":[
        pane("left",-400,keyed),pane("right",400,json!(0))
      ]}},
    {"op":"replace","id":"opening","object":{
      "kind":"shot","size":size,"source":"wall","duration":ms(2500)}}
  ]}))?;
  app.wait(|v| v["token"] == changed["token"] && v["ready"] == true)?;
  app.send(seek(1, 2))?;
  let saved = documents(&project)?;
  let cut = app.ready()?;
  let picture = |name: &str| -> Result<image::RgbImage> {
    Ok(image::imageops::crop_imm(&app.capture(name)?, 223, 125, 381, 170).to_image())
  };
  let placed = app.click_control("portrait-left")?;
  assert_eq!(placed["source"], "crossing");
  assert_eq!(placed["performance"]["link"]["layer"], "left");
  assert_eq!(placed["at"], json!(ms(750)));
  assert_eq!(placed["shown_performance_at"], json!(ms(500)));
  let hidden = picture("hidden")?;
  let shared = app.click_control("use-performance")?;
  assert_eq!(shared["performance"]["enabled"], false);
  assert!(shared["shown_performance_at"].is_null());
  let defaults = picture("shared")?;
  assert_ne!(hidden, defaults);
  app.click_control("use-performance")?;
  assert_eq!(picture("again")?, hidden);

  app.send(json!({"op":"inspect_input","id":"cabin","at":ms(0)}))?;
  assert!(app.ready()?["performance"].is_null());
  app.send(json!({"op":"source_back"}))?;
  assert_eq!(picture("returned")?, hidden);
  app.send(seek(3, 2))?;
  assert_eq!(app.ready()?["shown_performance_at"], json!(ms(1250)));
  let later = picture("later")?;
  app.send(json!({"op":"use_performance","enabled":false}))?;
  assert_eq!(picture("later-shared")?, later);
  app.send(json!({"op":"use_performance","enabled":true}))?;
  app.send(seek(3, 1))?;
  assert!(app.ready()?["shown_performance_at"].is_null());
  app.send(json!({"op":"source_back"}))?;
  let back = app.ready()?;
  assert_eq!(back["at"], cut["at"]);
  assert!(back["performance"].is_null());
  let other = app.click_control("portrait-right")?;
  assert_eq!(other["performance"]["link"]["layer"], "right");
  assert_eq!(other["at"], placed["at"]);
  assert_eq!(picture("other")?, defaults);
  app.send(json!({"op":"select_source","id":"crossing","at":ms(750)}))?;
  assert!(app.ready()?["performance"].is_null());
  assert_eq!(picture("from-library")?, defaults);
  assert_eq!(app.ready()?["token"], changed["token"]);
  assert_eq!(documents(&project)?, saved);

  // Follow the same occurrence from the frame outline. The source row
  // opens the posed picture. A child drawing enters its posing scene.
  app.send(json!({"op":"select_source","id":null}))?;
  app.send(seek(1, 2))?;
  app.send(json!({"op":"frame_inputs","open":true}))?;
  let frame = app.wait(|v| v["ready"] == true && v["frame_inputs"]["layers"].is_array())?;
  let inputs = frame["frame_inputs"]["rows"].as_array().unwrap();
  let row = inputs
    .iter()
    .position(|r| r["layer"] == "left" && r["id"] == "crossing")
    .unwrap();
  app.send(
    json!({"op":"inspect_frame_input","row":row,"id":"crossing","at":frame["frame_inputs"]["at"]}),
  )?;
  assert_eq!(app.ready()?["performance"], placed["performance"]);
  assert_eq!(picture("frame-posed")?, hidden);
  app.send(json!({"op":"source_back"}))?;
  let frame = app.ready()?;
  let right = inputs
    .iter()
    .position(|r| r["layer"] == "right" && r["id"] == "crossing")
    .unwrap();
  let inner = frame["frame_inputs"]["layers"]
    .as_array()
    .unwrap()
    .iter()
    .find(|l| {
      l["layer"] == "cabin" && inputs[l["row"].as_u64().unwrap() as usize]["parent"] == right
    })
    .unwrap();
  app.send(
    json!({"op":"inspect_frame_layer","row":inner["row"],"path":inner["path"],
    "token":frame["token"],"at":frame["frame_inputs"]["at"]}),
  )?;
  let focused = app.ready()?;
  assert_eq!(focused["performance"], other["performance"]);
  assert_eq!(focused["expanded_layer"], json!(["crossing", "cabin"]));
  app.send(json!({"op":"source_back"}))?;
  app.send(json!({"op":"frame_inputs","open":false}))?;
  assert_eq!(app.ready()?["at"], cut["at"]);
  assert_eq!(documents(&project)?, saved);

  // The performance lives on the parent, outside the open source's
  // dependency tree. A change to just this control must replace the frame.
  let open = json!({"op":"inspect_performance","owner":"wall","layer":"right","source":"crossing","at":ms(500)});
  let mut wrong = open.clone();
  wrong["source"] = json!("cabin");
  assert!(app.send(wrong).is_err());
  app.send(open)?;
  assert_eq!(picture("read-only-action")?, defaults);
  let current = app.ready()?;
  let update = |token: &Value, value: Value| -> Result<Value> {
    let next=app.send(json!({"op":"apply","token":token,"edits":[
      {"op":"set_layer_control","id":"wall","layer":"right","scene":"crossing","control":"hide","value":value}
    ]}))?;
    app.wait(|v| v["token"] == next["token"] && v["ready"] == true && v["held_token"].is_null())
  };
  let refreshed = update(&current["token"], json!(1))?;
  assert_eq!(picture("live-override")?, hidden);
  let cleared = update(&refreshed["token"], Value::Null)?;
  assert!(cleared["performance"].is_null());
  assert_eq!(picture("removed-override")?, defaults);
  app.quit()
}

#[test]
fn keep_the_controlled_subject_above_filmed_captions_and_camera_values() -> Result<()> {
  use review_core::Time;
  let (_tmp, project, app) = fixture("controlled-layers", 860, 588)?;
  let base = app.ready()?;
  let size = json!({"width":1600,"height":900});
  let duration = Time::millis(2500);
  let span = json!({"start":Time::ZERO,"duration":duration});
  let layer =
    |id: &str, source: &str| json!({"id":id,"source":source,"span":span,"transform":size});
  let mut actor = layer("child", "crossing");
  actor["controls"] = json!({"scene":"crossing","values":{"hide":0.5}});
  let changed=app.send(json!({"op":"apply","token":base["token"],"edits":[
    {"op":"set_rig","id":"crossing","rig":{"morphs":[
      {"id":"hide","keys":[{"at":Time::ZERO,"value":0}],"control":{"min":0,"max":1},"opacity_targets":{"cabin":-1}}
    ]}},
    {"op":"create","id":"actor","name":"Actor","object":{"kind":"scene_2d","size":size,"duration":duration,"layers":[actor]}},
    {"op":"create","id":"ink","name":"Drawing","object":{"kind":"scene_2d","size":size,"duration":duration,"layers":[layer("line","forest")]}},
    {"op":"create","id":"caption","name":"Caption","object":{"kind":"shot","size":size,"duration":duration,"source":"ink"}},
    {"op":"create","id":"card","name":"Card","object":{"kind":"clip","source":"caption","span":span}},
    {"op":"create","id":"page","name":"First light","object":{"kind":"scene_2d","size":size,"duration":duration,"layers":[
       layer("left","crossing"),layer("right","actor"),layer("a","card"),layer("b","card"),layer("c","card"),layer("d","card")
    ]}},
    {"op":"replace","id":"opening","object":{"kind":"shot","size":size,"source":"page","duration":duration,
      "motion":{"kind":"inline","animation":{"duration":duration,"channels":[{"property":"zoom","keys":[{"at":Time::ZERO,"value":1},{"at":Time::millis(1500),"value":1.4}]}]}},
      "post":[{"kind":"overlay","layer":layer("finish","forest")}]}}
  ]}))?;
  let v =
    app.wait(|v| v["ready"] == true && v["token"] == changed["token"] && v["pending"] == 0)?;
  let raw = documents(&project)?;
  let status = &v["layer_browser"];
  assert_eq!(status["controls_first"], true);
  let shown = |v: &Value, id: &str| v["inspector_rows"]["links"][id].is_array();
  assert!(shown(&v, "camera-details"));
  assert!(shown(&v, "portrait-right"));
  assert!(shown(&v, "portrait-left"));
  app.capture("layer-priority")?;
  // The shot and scene share a title. Each still has a separate target.
  for (control, source) in [("input", "page"), ("open-shot", "opening")] {
    let inspected = app.click_control(control)?;
    assert_eq!(inspected["source"], source);
    assert_eq!(inspected["at"], v["at"]);
    app.send(json!({"op":"source_back"}))?;
    let restored = app.ready()?;
    assert_eq!(restored["at"], v["at"]);
    assert_eq!(restored["layer_browser"], *status);
  }
  let flat = app.click_control("layer-tree")?;
  assert_eq!(flat["layer_browser"]["controls_first"], false);
  assert!(shown(&flat, "portrait-d"));
  app.click_control("layer-tree")?;
  app.click_control("camera-details")?;
  app.reveal_inspector("camera-details")?;
  app.click_control("camera-details")?;
  app.reveal_inspector("portrait-right")?;
  let actor = app.click_control("portrait-right")?;
  assert_eq!(actor["source"], "actor");
  app.send(json!({"op":"source_back"}))?;
  let back = app.ready()?;
  assert_eq!(back["at"], v["at"]);
  assert_eq!(back["layer_browser"], *status);
  assert_eq!(raw, documents(&project)?);
  app.quit()
}

#[test]
fn show_an_only_scene_before_finishing_controls_without_a_stack_switch() -> Result<()> {
  use review_core::Time;
  let (_tmp, project, app) = fixture("only-scene", 860, 560)?;
  let base = app.ready()?;
  let size = json!({"width":1600,"height":900});
  let duration = Time::millis(2500);
  let span = json!({"start":Time::ZERO,"duration":duration});
  let layer =
    |id: &str, source: &str| json!({"id":id,"source":source,"span":span,"transform":size});
  let next=app.send(json!({"op":"apply","token":base["token"],"edits":[
    {"op":"create","id":"solo","name":"Only scene","object":{"kind":"scene_2d","size":size,
     "duration":duration,"layers":[layer("subject","crossing")]}},
    {"op":"replace","id":"opening","object":{"kind":"shot","size":size,"source":"solo","duration":duration,
      "post":[{"kind":"blur","sigma":1},{"kind":"exposure","stops":0.2},
              {"kind":"overlay","layer":layer("veil","forest")}]}}
  ]}))?;
  let shown =
    app.wait(|v| v["token"] == next["token"] && v["ready"] == true && v["pending"] == 0)?;
  let links = &shown["inspector_rows"]["links"];
  assert!(links["portrait-subject"].is_array());
  assert!(links["layer-tree"].is_null());
  let files = documents(&project)?;
  let subject = app.click_control("portrait-subject")?;
  assert_eq!(subject["source"], "crossing");
  app.send(json!({"op":"source_back"}))?;
  assert_eq!(app.ready()?["at"], shown["at"]);
  assert_eq!(files, documents(&project)?);
  app.quit()
}

#[test]
fn find_the_current_scene_when_the_cast_leaves_the_frame() -> Result<()> {
  use review_core::Time;
  let (_tmp, project, app) = fixture("layer-entrances", 860, 588)?;
  let start = app.ready()?;
  let size = json!({"width":1600,"height":900});
  let duration = Time::millis(2500);
  let placed = |id: &str, source: &str, from: u64, ms: u64| {
    json!({
      "id":id,"source":source,"transform":size,
      "span":{"start":Time::millis(from),"duration":Time::millis(ms)}
    })
  };
  let mut off = placed("unused", "crossing", 0, 2500);
  off["visible"] = json!(false);
  let edit = app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"create","id":"handoff","name":"Entrance","object":{
      "kind":"scene_2d","size":size,"duration":duration,"layers":[
        placed("light","crossing",1000,1000),
        placed("first","crossing",0,1000),
        placed("second","crossing",0,1000),
        placed("third","crossing",0,1000),
        off,
        placed("floor","forest",0,2300)
      ]}},
    {"op":"replace","id":"opening","object":{
      "kind":"shot","size":size,"source":"handoff","duration":duration}}
  ]}))?;
  app.wait(|v| v["ready"] == true && v["token"] == edit["token"])?;
  let before = documents(&project)?;
  let at = |ms: u64, name: &str| -> Result<Value> {
    app.send(seek(ms, 1000))?;
    let v = app.capture_layout(name)?;
    assert_eq!(v["at"], json!(Time::millis(ms)));
    assert_eq!(v["token"], edit["token"]);
    Ok(v)
  };
  let first = |v: &Value, id: &str| {
    let links = &v["inspector_rows"]["links"];
    let y = links[format!("pose-handoff-{id}")][1]
      .as_f64()
      .expect("current layer above fold");
    for other in ["light", "first", "second", "third", "unused", "floor"] {
      if let Some(next) = links[format!("pose-handoff-{other}")][1].as_f64() {
        assert!(y <= next, "{other} is above {id}");
      }
    }
  };
  let late = at(1000, "arrival")?;
  first(&late, "light");
  assert_eq!(late["layer_browser"]["shown"], 6);
  first(&app.click_control("eye-handoff-light")?, "light");
  first(&app.click_control("eye-handoff-light")?, "light");
  let opened = app.click_control("portrait-light")?;
  assert_eq!(opened["source"], "crossing");
  assert_eq!(opened["at"], json!(Time::ZERO));
  app.send(json!({"op":"source_back"}))?;
  first(&app.capture_layout("returned")?, "light");
  first(&app.click_control("layer-tree")?, "floor");
  first(&app.click_control("layer-tree")?, "light");
  first(&at(500, "earlier")?, "third");
  first(&at(2000, "only-floor")?, "floor");
  let gap = at(2400, "after-exit")?;
  assert_eq!(gap["layer_browser"]["shown"], 6);
  assert_eq!(documents(&project)?, before);
  app.quit()
}

#[test]
fn read_a_placed_pose_before_entry_and_after_exit_without_moving_the_cut() -> Result<()> {
  use review_core::Time;
  let (_tmp, project, app) = fixture("held-controls", 860, 588)?;
  let start = app.ready()?;
  let duration = Time::millis(2500);
  let size = json!({"width":1600,"height":900});
  let changed=app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"set_rig","id":"crossing","rig":{"morphs":[
      {"id":"hide","keys":[{"at":Time::ZERO,"value":0}],"control":{"min":0,"max":1},"opacity_targets":{"cabin":-1}}
    ]}},
    {"op":"create","id":"visits","name":"Two visits","object":{
      "kind":"scene_2d","size":size,"duration":duration,"layers":[
       {"id":"early","source":"crossing","transform":size,"span":{"start":Time::ZERO,"duration":Time::millis(500)}},
       {"id":"late","source":"crossing","transform":size,"span":{"start":Time::millis(500),"duration":Time::millis(1000)},
        "offset":Time::millis(250),"controls":{"scene":"crossing","values":{"hide":{"keys":[
          {"at":Time::ZERO,"value":0.25},{"at":Time::millis(950),"value":1.0}
        ]}}}}
      ]}},
    {"op":"replace","id":"opening","object":{"kind":"shot","size":size,"duration":duration,"source":"visits"}}
  ]}))?;
  app.wait(|v| v["ready"] == true && v["token"] == changed["token"])?;
  let before = documents(&project)?;
  app.send(seek(1, 1))?;
  let selected = app.click_control("pose-visits-late")?;
  assert_eq!(selected["expanded_layer"], json!(["visits", "late"]));
  assert!(
    app
      .send(json!({"op":"pointer_test","from":"missing-target"}))
      .is_err()
  );
  assert_eq!(selected["layer_browser"]["tree"], true);
  let read = |t: u64, name: &str, target: Time| -> Result<Value> {
    app.send(seek(t, 4))?;
    let v = app.capture_layout(name)?;
    let links = &v["inspector_rows"]["links"];
    assert!(links["control-source-visits-late"].is_array());
    let input = app.click_control("portrait-late")?;
    assert_eq!(input["at"], json!(target));
    assert_eq!(input["source"], "crossing");
    assert_eq!(input["performance"]["link"]["layer"], "late");
    app.send(json!({"op":"source_back"}))?;
    let returned = app.ready()?;
    assert_eq!(returned["at"], v["at"]);
    assert_eq!(returned["token"], changed["token"]);
    Ok(links["portrait-late"].clone())
  };
  let entry = read(1, "before", Time::millis(250))?;
  let exit = read(8, "after", Time::new(29, 24)?)?;
  assert_eq!(entry, exit);
  assert_eq!(documents(&project)?, before);
  app.quit()
}
