use super::*;

fn jackets(frame: &image::RgbImage) -> [usize; 2] {
  // The ski edges are also blue-green. Count the two jacket fills, with
  // room for display conversion and antialiasing.
  let mut counts = [0, 0];
  for y in 125..530 {
    for x in 283..1070 {
      let [r, g, b] = frame.get_pixel(x, y).0.map(i16::from);
      counts[0] += usize::from((r - 243).abs() < 18 && (g - 88).abs() < 18 && (b - 57).abs() < 18);
      counts[1] += usize::from((r - 36).abs() < 18 && (g - 164).abs() < 18 && (b - 174).abs() < 18);
    }
  }
  counts
}

fn change(scope: &str, layer: &str, mode: &str) -> Value {
  json!({"op":"preview_layer","owner":"downhill","scope":scope,"layer":layer,"mode":mode})
}

#[test]
fn inspect_one_skier_and_restore_every_individual_eye() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_motion(&project)?;
  let out = capture_directory("isolation")?;
  let docs =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let before = docs();
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  app.send(seek(7, 1))?;
  let first = app.ready()?;
  let pose = || app.send(json!({"op":"pose","scene":"downhill","at":seek(9,2)["at"]}));
  let expected = pose()?;
  assert!(app.send(change("branch", "lead-helmet", "solo")).is_err());
  let all = app.capture("both")?;
  let [red, teal] = jackets(&all);
  assert!(red > 500 && teal > 300, "{red} and {teal}");
  app.send(change("layer", "lead-glove", "hidden"))?;
  let gloved = app.capture("one-glove-off")?;
  let group = app.click_inspector("branch-solo-downhill-lead-skis")?;
  assert_eq!(group["solo_scope"], "branch");
  assert_eq!(group["solo"], json!(["downhill", "lead-skis"]));
  let lead = app.capture("lead-only")?;
  assert_eq!(group["solo_frame"]["b"], "applied");
  let check = (308..394)
    .map(|x| lead.get_pixel(x, 158)[0])
    .collect::<Vec<_>>();
  let (lo, hi) = (*check.iter().min().unwrap(), *check.iter().max().unwrap());
  ensure!(
    lo > 35 && hi > lo + 5,
    "missing transparency backing {lo}..{hi}"
  );
  let [lead_red, lead_teal] = jackets(&lead);
  ensure!(
    lead_red > red / 2 && lead_teal < teal / 10,
    "single subject {lead_red} and {lead_teal}"
  );
  let shown = app.click_control("end-layer-solo")?;
  assert_eq!(shown["hidden"], json!([["downhill", "lead-glove"]]));
  assert!(shown["solo"].is_null());
  ensure!(monitor_distance(&gloved, &app.capture("glove-still-off")?) < 0.1);
  let hidden = app.click_control("branch-eye-downhill-lead-skis")?;
  assert_eq!(
    hidden["hidden_branches"],
    json!([["downhill", "lead-skis"]])
  );
  let [echo_red, echo_teal] = jackets(&app.capture("lead-hidden")?);
  ensure!(
    echo_red < red / 10 && echo_teal > teal / 2,
    "other subject {echo_red} and {echo_teal}"
  );
  assert_eq!(pose()?, expected);
  let temp = app.click_control("branch-solo-downhill-lead-skis")?;
  assert_eq!(temp["hidden_branches"], hidden["hidden_branches"]);
  ensure!(monitor_distance(&lead, &app.capture("temporarily-solo")?) < 0.1);
  // Inspect the glove under the temporary solo. Its own eye changes
  // without discarding the mute of the whole skier underneath it.
  app.send(change("layer", "lead-glove", "shown"))?;
  let clear = app.click_control("end-layer-solo")?;
  assert_eq!(clear["hidden_branches"], hidden["hidden_branches"]);
  assert_eq!(clear["hidden"], json!([]));
  app.send(change("layer", "lead-glove", "hidden"))?;
  assert_eq!(
    jackets(&app.capture("lead-still-hidden")?),
    [echo_red, echo_teal]
  );
  app.click_control("branch-eye-downhill-lead-skis")?;
  ensure!(monitor_distance(&gloved, &app.capture("back")?) < 0.1);
  let row = app.click_control("pose-downhill-lead-skis")?;
  assert_eq!(row["expanded_layer"][1], "lead-skis");
  let root = app.click_control("solo-downhill-lead-skis")?;
  assert_eq!(root["solo_scope"], "layer");
  let [a, b] = jackets(&app.capture("skis-only")?);
  assert!(a < red / 10 && b < teal / 10, "{a} and {b}");
  app.click_control("end-layer-solo")?;
  app.click_control("branch-solo-downhill-lead-skis")?;
  app.click_control("eye-downhill-lead-skis")?;
  let skis = app.capture("no-skis")?;
  ensure!(jackets(&skis)[0] > red / 2);
  ensure!(monitor_distance(&skis, &lead) > 0.25);
  app.click_control("eye-downhill-lead-skis")?;
  ensure!(monitor_distance(&lead, &app.capture("lead-restored")?) < 0.1);
  app.send(json!({"op":"layer_tree","scene":"downhill","enabled":false}))?;
  app.click_control("end-layer-solo")?;
  app.send(change("layer", "lead-glove", "shown"))?;
  let restored = app.ready()?;
  ensure!(monitor_distance(&all, &app.capture("restored")?) < 0.1);
  assert_eq!(restored["token"], first["token"]);
  assert_eq!(restored["at"], first["at"]);
  app.send(seek(1, 1))?;
  let elsewhere = app.capture("outside")?;
  app.send(change("branch", "lead-skis", "solo"))?;
  let outside = app.ready()?;
  assert_eq!(outside["solo_frame"]["b"], "outside");
  ensure!(monitor_distance(&elsewhere, &app.capture("outside-solo")?) < 0.1);
  app.send(seek(6, 1))?;
  assert_eq!(app.ready()?["solo_frame"]["b"], "applied");
  app.send(change("branch", "lead-glove", "solo"))?;
  for layer in ["lead-glove", "lead-pole"] {
    app.send(change("layer", layer, "hidden"))?;
  }
  assert_eq!(app.ready()?["solo_frame"]["b"], "empty");
  app.capture("empty")?;
  let cleared = app.click_control("end-layer-solo")?;
  assert!(cleared["solo_frame"]["b"].is_null());
  assert_eq!(before, docs());
  app.quit()
}

#[test]
fn compare_membership_while_rebinding_an_actor() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_motion(&project)?;
  let out = capture_directory("isolated-sides")?;
  let app = Hidden::open(&dir, &project, 860, 580, &out)?;
  app.send(seek(3, 1))?;
  let original = app.ready()?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"orbit","yaw":13.,"pitch":-21.,"zoom":1.1}))?;
  app.send(json!({"op":"layer_details","scene":"downhill","layer":"lead-helmet"}))?;
  app.send(json!({"op":"motion_trails","enabled":true}))?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(change("branch", "lead-skis", "solo"))?;
  let both = app.wait(|v| {
    v["ready"] == true
      && v["motion_trails"]["a"]["show_part"] == true
      && v["motion_trails"]["b"]["show_part"] == true
  })?;
  assert_eq!(both["solo_frame"], json!({"a":"applied","b":"applied"}));
  app.capture("before")?;
  let mut scene = app.send(json!({"op":"object","id":"downhill"}))?["object"].clone();
  let helmet = scene["rig"]["constraints"]
    .as_array_mut()
    .unwrap()
    .iter_mut()
    .find(|link| link["layer"] == "lead-helmet")
    .unwrap();
  helmet["target"]["layer"] = json!("echo-coat");
  app.send(json!({"op":"play"}))?;
  let playing = app.wait(|v| v["playing"] == true && v["at"] != original["at"])?;
  let edited = app.send(json!({"op":"apply","token":original["token"],"edits":[
    {"op":"replace","id":"downhill","object":scene}
  ]}))?;
  let live =
    app.wait(|v| v["token"] == edited["token"] && v["layer_browser"]["root"] == "echo-skis")?;
  assert_eq!(live["clock_generation"], playing["clock_generation"]);
  assert_eq!(live["playing"], true);
  app.send(json!({"op":"pause"}))?;
  let split = app.wait(|v| {
    v["ready"] == true
      && v["motion_trails"]["a"]["show_part"] == true
      && v["motion_trails"]["b"]["show_part"] == false
  })?;
  assert_eq!(split["solo"], both["solo"]);
  app.capture("split")?;
  let freed = app.click_control("end-layer-solo")?;
  assert_eq!(freed["observer"], both["observer"]);
  assert_eq!(freed["at"], split["at"]);
  assert_eq!(freed["token"], edited["token"]);
  let revealed = app.wait(|v| v["motion_trails"]["b"]["show_part"] == true)?;
  assert_eq!(
    revealed["motion_trails"]["b"]["exact"],
    split["motion_trails"]["b"]["exact"]
  );
  app.capture("restored")?;
  app.quit()
}

#[test]
fn keep_an_unmatched_subject_readable_and_drop_a_disappearing_filter() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_motion(&project)?;
  let out = capture_directory("actor-small")?;
  let app = Hidden::open(&dir, &project, 860, 580, &out)?;
  app.send(seek(3, 1))?;
  let initial = app.ready()?;
  let select =
    |layer: &str| app.send(json!({"op":"layer_details","scene":"downhill","layer":layer}));
  select("lead-helmet")?;
  let focused = app.click_control("part-tracks")?;
  assert_eq!(focused["scene_lanes"]["branch"], "lead-skis");
  let mut scene = app.send(json!({"op":"object","id":"downhill"}))?["object"].clone();
  let attach = |stage: &mut Value, child: &str, parent: &str| {
    let link = stage["rig"]["constraints"]
      .as_array_mut()
      .unwrap()
      .iter_mut()
      .find(|link| link["layer"] == child)
      .unwrap();
    link["target"]["layer"] = json!(parent);
  };
  attach(&mut scene, "lead-spray", "lead-helmet");
  attach(&mut scene, "lead-helmet", "echo-coat");
  app.send(json!({"op":"play"}))?;
  let playing = app.wait(|v| v["playing"] == true && v["at"] != initial["at"])?;
  let change_parent = app.send(json!({"op":"apply","token":initial["token"],"edits":[
    {"op":"replace","id":"downhill","object":scene}
  ]}))?;
  let changed = app.wait(|v| {
    v["token"] == change_parent["token"] && v["scene_lanes"]["selection_outside"] == true
  })?;
  assert_eq!(changed["scene_lanes"]["layers"], 18);
  assert_eq!(changed["scene_lanes"]["rows"], 36);
  assert_eq!(changed["playing"], true);
  assert_eq!(changed["clock_generation"], playing["clock_generation"]);
  app.send(json!({"op":"pause"}))?;
  app.capture("outside")?;
  let limb = app.click_control("subtree-tracks")?;
  assert_eq!(limb["scene_lanes"]["branch"], "lead-helmet");
  assert_eq!(limb["scene_lanes"]["rows"], 4);
  assert_eq!(limb["scene_lanes"]["selection_in_view"], true);
  app.send(json!({"op":"compare_base"}))?;
  let before = app.capture("normal-pair")?;
  app.send(change("branch", "lead-helmet", "solo"))?;
  let pair = app.ready()?;
  assert_eq!(pair["solo_frame"], json!({"a":"missing","b":"applied"}));
  assert_eq!(pair["scene_lanes"]["layers"], 2);
  let after = app.capture("missing")?;
  let difference = |range: std::ops::Range<u32>| {
    range
      .flat_map(|x| (153..292).map(move |y| (x, y)))
      .map(|(x, y)| before.get_pixel(x, y)[0].abs_diff(after.get_pixel(x, y)[0]) as u64)
      .sum::<u64>()
  };
  assert_eq!(difference(195..407), 0);
  assert!(difference(428..626) > 100_000);
  let undo = app.send(json!({"op":"undo","token":change_parent["token"]}))?;
  let clean = app.wait(|v| v["token"] == undo["token"] && v["ready"] == true)?;
  assert!(clean["solo"].is_null() && clean["scene_lanes"]["branch"].is_null());
  assert_eq!(clean["scene_lanes"]["layers"], 45);
  assert_eq!(clean["expanded_layer"], focused["expanded_layer"]);
  assert_eq!(clean["at"], pair["at"]);
  let selected = clean["scene_lanes"]["selected_row"].as_u64().unwrap();
  assert_eq!(clean["scene_lanes"]["selection_in_view"], true);
  let name = format!("lane-name-{selected}");
  let revealed = app.wait(|v| v["inspector_rows"]["links"][&name].is_array())?;
  app.capture("undone")?;
  // A deliberate scroll to the bottom should survive a later update.
  let point = &revealed["inspector_rows"]["links"]["timeline-scene"];
  app.send(json!({"op":"scroll_test","at":point,"delta":-6000.}))?;
  app.wait(|v| {
    v["scene_lanes"]["selection_in_view"] == false
      && v["inspector_rows"]["links"]["lane-name-89"].is_array()
  })?;
  let redo = app.send(json!({"op":"redo","token":clean["token"]}))?;
  let scrolled = app.wait(|v| v["token"] == redo["token"] && v["ready"] == true)?;
  assert_eq!(scrolled["scene_lanes"]["selection_in_view"], false);
  assert!(scrolled["inspector_rows"]["links"]["lane-name-89"].is_array());
  app.capture("scrolled")?;
  app.click_control("scene-unpin")?;
  app.quit()
}

#[test]
fn keep_outer_titles_and_the_other_camera_out_of_a_subject_solo() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_composition(&project)?;
  let out = capture_directory("subject")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let preview = |owner: &str, layer: &str, mode: &str| {
    app.send(json!({"op":"preview_layer","owner":owner,"layer":layer,"mode":mode}))
  };
  let original = app.ready()?;
  for (ticks, owner, labels) in [
    (2250, "opening", ["letters", "location"]),
    (3990, "film", ["plate", "stamp"]),
  ] {
    app.send(seek(ticks, 1000))?;
    let both = app.capture(&format!("full-{owner}"))?;
    preview("windows", "nw", "solo")?;
    let state = app.ready()?;
    assert_eq!(state["solo_frame"]["b"], "applied");
    let selected = app.capture(&format!("pane-{owner}"))?;
    ensure!(monitor_distance(&both, &selected) > 2.);
    for layer in labels {
      preview(owner, layer, "hidden")?;
    }
    let clean = app.capture(&format!("clean-{owner}"))?;
    ensure!(
      monitor_distance(&selected, &clean) < 0.05,
      "outer lettering leaked through {owner}"
    );
    app.click_control("end-layer-solo")?;
    let without = app.capture(&format!("hidden-{owner}"))?;
    ensure!(monitor_distance(&both, &without) > 0.1);
    for layer in labels {
      preview(owner, layer, "shown")?;
    }
    ensure!(monitor_distance(&both, &app.capture(&format!("restored-{owner}"))?) < 0.05);
  }
  let restored = app.ready()?;
  assert_eq!(restored["token"], original["token"]);
  assert!(restored["solo"].is_null());
  assert_eq!(restored["hidden"], json!([]));
  app.quit()
}
