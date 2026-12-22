use super::*;
use review_core::Time;

fn scene_fixture(
  label: &str,
  width: u32,
  height: u32,
  create: fn(&Path) -> Result<()>,
) -> Result<(tempfile::TempDir, Hidden)> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  create(&project)?;
  let out = capture_directory(label)?;
  let app = Hidden::open(&dir, &project, width, height, &out)?;
  Ok((tmp, app))
}

fn documents(tmp: &tempfile::TempDir) -> [Vec<u8>; 2] {
  ["first-light.review", "take.changes"]
    .map(|file| fs::read(tmp.path().join("sample").join(file)).unwrap())
}

fn edit(app: &Hidden, edits: Value) -> Result<Value> {
  let next = app.send(json!({"op":"apply","token":app.view()?["token"],"edits":edits}))?;
  app.wait(|v| v["token"] == next["token"] && v["pending"] == 0)
}

fn sequence(id: &str, name: &str) -> Value {
  json!({"op":"create","id":id,"name":name,"object":{"kind":"sequence","size":{"width":1280,"height":720},
    "frame_duration":{"ticks":1,"scale":24},"shots":[{"id":"start","shot":"detail"},{"id":"repeat","shot":"detail"}]}})
}

fn same(left: &Value, right: &Value, fields: &[&str]) {
  for field in fields {
    assert_eq!(left[field], right[field], "{field}");
  }
}

#[test]
fn each_input_has_one_home_and_routes_through_the_filmed_clip() -> Result<()> {
  let (dir, app) = scene_fixture("collections", 1400, 890, review_demo::create_composition)?;
  app.send(seek(3, 1))?;
  let origin = app.ready()?;
  let before = documents(&dir);
  let click = |name: &str| app.click_control(name);
  let back = || -> Result<Value> {
    app.send(json!({"op":"source_back"}))?;
    app.ready()
  };
  let mut seen = std::collections::BTreeSet::new();
  for scope in ["assets", "clips", "scenes", "shots"] {
    let tab = click(&format!("scope-{scope}"))?;
    assert_eq!(tab["scope"], scope);
    same(
      &origin,
      &tab,
      &[
        "sequence",
        "at",
        "placement",
        "mode",
        "token",
        "clock_generation",
      ],
    );
    let rows = app.send(json!({"op":"find_sources","filter":{"scope":scope}}))?;
    assert_eq!(tab["library_counts"][scope], rows["total"]);
    assert_eq!(tab["library_totals"][scope], rows["total"]);
    assert_eq!(tab["library_size"], rows["total"]);
    for hit in rows["items"].as_array().unwrap() {
      assert_eq!(hit["scope"], scope);
      assert!(seen.insert(hit["id"].as_str().unwrap().to_owned()));
    }
    app.capture(scope)?;
  }
  for name in ["windows", "crossing", "split", "near-view", "detail"] {
    assert!(seen.contains(name));
  }
  assert!(!seen.contains("film"));
  let from_cut = click("open-shot")?;
  assert_eq!(from_cut["scope"], "shots");
  assert_eq!(from_cut["source"], origin["shot"]);
  assert_eq!(from_cut["at"], origin["local"]);
  let unchanged = back()?;
  same(&origin, &unchanged, &["sequence", "at", "placement"]);
  let shot = click("source-row-detail")?;
  assert_eq!(shot["source"], "detail");
  assert_eq!(shot["scope"], "shots");
  assert_eq!(shot["sequence_at"], origin["at"]);
  ensure!(shot["occurrences"].as_u64().unwrap() > 0);
  app.capture("shot")?;
  let scene = click("input")?;
  assert_eq!(scene["source_path"], json!(["detail", "crossing"]));
  assert_eq!(scene["scope"], "scenes");
  assert_eq!(scene["at"], json!(Time::millis(3500)));
  assert_eq!(scene["mode"], "canvas");
  let siblings = click("related-shots")?;
  assert_eq!(siblings["scope"], "shots");
  assert_eq!(siblings["library_size"], 2);
  assert_eq!(siblings["library_filter"]["source"], "crossing");
  assert_eq!(siblings["source"], "crossing");
  app.capture("filming-crossing")?;
  click("related-shots")?;
  let restored = back()?;
  same(
    &shot,
    &restored,
    &["source", "at", "mode", "scope", "sequence_at"],
  );
  let cut = click("sequence-film")?;
  same(&origin, &cut, &["at", "placement", "mode", "source"]);
  app.send(json!({"op":"inspect_input","id":"near-view","at":Time::millis(500)}))?;
  let selection = app.ready()?;
  assert_eq!(selection["scope"], "clips");
  let reference = click("clip-original")?;
  assert_eq!(reference["scope"], "shots");
  assert_eq!(reference["source"], "detail");
  assert_eq!(reference["at"], json!(Time::millis(750)));
  let set = click("input")?;
  assert_eq!(set["scope"], "scenes");
  assert_eq!(
    set["source_path"],
    json!(["near-view", "detail", "crossing"])
  );
  assert_eq!(set["at"], json!(Time::millis(4250)));
  app.capture("through-clip")?;
  same(&back()?, &reference, &["source", "at", "scope", "mode"]);
  same(&back()?, &selection, &["source", "at", "scope", "mode"]);
  same(
    &back()?,
    &cut,
    &["at", "placement", "scope", "source", "token"],
  );
  assert!(before == documents(&dir));
  Ok(())
}

#[test]
fn four_top_tabs_preserve_the_side_of_a_transition_while_an_inactive_cut_moves() -> Result<()> {
  let (dir, app) = scene_fixture("four-tabs", 860, 580, review_demo::create)?;
  let t = Time::millis;
  let add = edit(
    &app,
    json!([
      sequence("a","A"),sequence("b","B"),sequence("c","C"),
      {"op":"set_audio","id":"film","audio":[]},
      {"op":"set_transition","id":"film","placement":"passengers","transition":{"from":"valley","duration":t(500)}}
    ]),
  )?;
  assert_eq!(add["sequence"], "film");
  let click = |name: &str| app.click_control(name);
  let before = documents(&dir);
  app.send(seek(23, 4))?;
  app.send(json!({"op":"inspect_transition","placement":"valley"}))?;
  app.send(json!({"op":"scene_lanes","scene":"crossing"}))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"orbit","yaw":28.,"pitch":10.,"zoom":1.3}))?;
  app.send(json!({"op":"layer_details","scene":"crossing","layer":"cabin"}))?;
  app.send(json!({"op":"timeline","zoom":4.,"start":0.54}))?;
  let film = app.ready()?;
  assert_eq!(film["transition"]["inspecting"], "valley");
  app.capture("all-four")?;
  let a = click("sequence-a")?;
  assert_eq!(a["mode"], "camera");
  assert_eq!(a["zoom"], 1.);
  assert!(a["scene_lanes"].is_null());
  assert_eq!(a["at"], json!(Time::ZERO));
  app.send(seek(17, 4))?;
  let a = app.ready()?;
  assert_eq!(a["placement"], "repeat");
  click("sequence-b")?;
  app.send(seek(1, 2))?;
  click("sequence-c")?;
  let back = click("sequence-film")?;
  same(
    &film,
    &back,
    &[
      "sequence",
      "placement",
      "local",
      "at",
      "mode",
      "observer",
      "expanded_layer",
      "zoom",
      "timeline_start",
    ],
  );
  assert_eq!(back["scene_lanes"]["scene"], "crossing");
  assert_eq!(back["transition"]["inspecting"], "valley");
  app.send(json!({"op":"inspect_input","id":"crossing","at":t(800)}))?;
  let out = click("sequence-film")?;
  assert_eq!(out["transition"]["inspecting"], "valley");
  same(
    &back,
    &out,
    &["placement", "local", "at", "mode", "expanded_layer"],
  );
  let old = click("sequence-b")?;
  assert_eq!(old["at"], json!(t(500)));
  assert!(before == documents(&dir));
  let changed = edit(
    &app,
    json!([{"op":"rename","id":"a","name":"Same edit"},{"op":"rename","id":"c","name":"Same edit"},
    {"op":"reorder","id":"a","order":["repeat","start"]},
    {"op":"reorder","id":"film","order":["valley","passengers","dawn"]}]),
  )?;
  same(&changed, &old, &["sequence", "at", "placement"]);
  let current = documents(&dir);
  app.capture("renamed")?;
  let moved = click("sequence-a")?;
  same(&a, &moved, &["sequence", "placement", "local"]);
  assert_eq!(moved["at"], json!(t(1250)));
  let shifted = click("sequence-film")?;
  assert_eq!(shifted["at"], json!(t(3250)));
  assert_eq!(shifted["transition"]["inspecting"], "valley");
  same(
    &shifted,
    &film,
    &["local", "zoom", "observer", "expanded_layer"],
  );
  app.send(json!({"op":"library_panel","open":false}))?;
  app.send(json!({"op":"inspector_panel","open":false}))?;
  let wide = click("sequence-b")?;
  same(&old, &wide, &["sequence", "at", "placement"]);
  app.capture("no-panels")?;
  assert!(current == documents(&dir));
  app.send(json!({"op":"undo","token":changed["token"]}))?;
  app.wait(|v| v["token"] != changed["token"])?;
  let undone = click("sequence-film")?;
  same(
    &film,
    &undone,
    &[
      "sequence",
      "placement",
      "local",
      "at",
      "mode",
      "observer",
      "expanded_layer",
      "zoom",
    ],
  );
  assert_eq!(undone["transition"]["inspecting"], "valley");
  let removed = edit(&app, json!([{"op":"remove","id":"film"}]))?;
  assert_eq!(removed["sequence"], "a");
  same(&removed, &a, &["at", "placement", "local"]);
  Ok(())
}

#[test]
fn sequence_overflow_can_be_browsed_during_playback_and_after_renaming() -> Result<()> {
  let (dir, app) = scene_fixture("all-tabs", 860, 580, review_demo::create)?;
  let edits = (0..24)
    .map(|i| {
      sequence(
        &format!("cut-{i:02}"),
        "A long edit title that repeats across all sequences",
      )
    })
    .collect::<Vec<_>>();
  let start = edit(&app, json!(edits))?;
  assert_eq!(start["sequence"], "film");
  assert_eq!(start["sequences"].as_array().unwrap().len(), 25);
  let links = |v: &Value, k: &str| v["inspector_rows"]["links"][k].is_array();
  let last = app.wait(|v| links(v, "sequence-film") && links(v, "all-sequences"))?;
  ensure!(!links(&last, "sequence-cut-00"));
  app.capture("last")?;
  let before = documents(&dir);
  app.send(json!({"op":"play"}))?;
  let playing = app.wait(|v| v["playing"] == true && v["presented"].as_u64().unwrap() > 2)?;
  app.send(json!({"op":"scroll_test","at":last["inspector_rows"]["links"]["sequence-film"],"delta":8000.0}))?;
  let visible = app.wait(|v| links(v, "sequence-cut-00") && v["at"] != playing["at"])?;
  assert_eq!(visible["sequence"], "film");
  assert!(!links(&visible, "sequence-film"));
  app.send(json!({"op":"pause"}))?;
  let first = app.click_control("sequence-cut-00")?;
  assert_eq!(first["sequence"], "cut-00");
  app.capture("first")?;
  let menu = app.click_control("all-sequences")?;
  assert!(links(&menu, "choose-sequence-cut-00"));
  app.capture("menu")?;
  let hit = &menu["inspector_rows"]["links"]["choose-sequence-cut-00"];
  app.send(json!({"op":"scroll_test","at":hit,"delta":-2000.0}))?;
  let near = app.click_control("choose-sequence-cut-22")?;
  assert_eq!(near["sequence"], "cut-22");
  assert!(links(&near, "sequence-cut-22"));
  assert!(!links(&near, "choose-sequence-cut-22"));
  app.capture("chosen")?;
  let chosen = app.click_control("all-sequences")?;
  assert!(links(&chosen, "choose-sequence-cut-22"));
  let at = chosen["at"].clone();
  app.send(json!({"op":"pointer_test","from":[50,471]}))?;
  let closed = app.wait(|v| !links(v, "choose-sequence-cut-22"))?;
  assert_eq!(closed["at"], at);
  assert!(documents(&dir) == before);
  let changed = edit(&app, json!([{"op":"rename","id":"cut-22","name":"Ending"}]))?;
  assert_eq!(changed["sequence"], "cut-22");
  assert_eq!(changed["at"], at);
  app.send(json!({"op":"select_sequence","id":"cut-04"}))?;
  app.wait(|v| links(v, "sequence-cut-04"))?;
  app.capture("agent")?;
  app.send(json!({"op":"key_test","key":"ctrl-tab"}))?;
  app.wait(|v| v["sequence"] == "cut-05")?;
  app.send(json!({"op":"key_test","key":"ctrl-shift-tab"}))?;
  app.wait(|v| v["sequence"] == "cut-04")?;
  Ok(())
}

#[test]
fn follow_and_return_recover_partial_rows_without_overriding_a_manual_scroll() -> Result<()> {
  let (dir, app) = scene_fixture("return-row", 1400, 890, review_demo::create)?;
  edit(&app, json!(shortlist::selections()))?;
  let before = documents(&dir);
  app.click_control("scope-clips")?;
  let scroll = |delta: f32| app.send(json!({"op":"scroll_test","at":[95,350],"delta":delta}));
  let follow = |id: &str| -> Result<Value> {
    app.send(json!({"op":"inspect_input","id":id,"at":Time::millis(150)}))?;
    app.ready()
  };
  let back = || -> Result<Value> {
    app.send(json!({"op":"source_back"}))?;
    app.ready()
  };
  scroll(-3700.)?;
  let start = app.wait(|v| v["library_start"].as_u64().unwrap() > 40 && v["pending"] == 0)?;
  let top = start["library_first"].clone();
  ensure!(start["library_offset"].as_f64().unwrap() % 54. > 0.);
  // The wheel moved the test pointer into the list. Park it in the
  // monitor for both captures so hover styling is identical.
  let leave = || app.send(json!({"op":"scroll_test","at":[600,300],"delta":0.0}));
  leave()?;
  let screen = app.capture("start")?;
  let takeaway = follow("turn-200")?;
  ensure!(takeaway["library_start"].as_u64().unwrap() > 170);
  let raw = app.click_control("clip-original")?;
  assert_eq!(raw["source"], "cabin");
  assert_eq!(raw["scope"], "assets");
  let fields = [
    "library_first",
    "library_start",
    "library_offset",
    "scope",
    "source",
    "at",
  ];
  same(&back()?, &takeaway, &fields);
  same(&back()?, &start, &fields);
  leave()?;
  let same_row = app.capture("returned")?;
  let column =
    |image: &image::RgbImage| image::imageops::crop_imm(image, 0, 101, 249, 476).to_image();
  assert!(
    column(&screen) == column(&same_row),
    "the visible list moved after returning"
  );
  // The height above the timeline determines where the selection lands.
  // Check the actual wheel movement relative to that position.
  let revealed = follow("turn-200")?;
  let pixels = 1180.;
  let expected = revealed["library_offset"].as_f64().unwrap() - f64::from(pixels);
  scroll(pixels)?;
  let manual = app.wait(|v| {
    (v["library_offset"].as_f64().unwrap() - expected).abs() < 0.5 && v["pending"] == 0
  })?;
  let kept = back()?;
  same(
    &kept,
    &manual,
    &["scope", "library_first", "library_start", "library_offset"],
  );
  follow("turn-009")?;
  app.click_control("scope-shots")?;
  let chosen = back()?;
  assert_eq!(chosen["scope"], "shots");
  app.click_control("scope-clips")?;
  same(&app.ready()?, &kept, &fields);
  assert!(documents(&dir) == before);
  follow("turn-121")?;
  app.click_control("clip-original")?;
  edit(
    &app,
    json!([{"op":"remove","id":"turn-121"},{"op":"remove","id":top}]),
  )?;
  let current = documents(&dir);
  let shortened = app.ready()?;
  assert_eq!(shortened["source_path"], json!(["cabin"]));
  let back_to_cut = back()?;
  assert_eq!(back_to_cut["scope"], "clips");
  assert!(back_to_cut["source"].is_null());
  assert_eq!(back_to_cut["library_first"], kept["library_first"]);
  assert_ne!(back_to_cut["library_start"], kept["library_start"]);
  assert!(documents(&dir) == current);
  Ok(())
}

#[test]
fn shots_are_unique_even_when_unplaced_and_when_the_same_shot_has_two_marks() -> Result<()> {
  let (dir, app) = scene_fixture("shot-uses", 1400, 890, review_demo::create)?;
  let detail = app.send(json!({"op":"object","id":"detail"}))?["object"].clone();
  edit(
    &app,
    json!([
      {"op":"remove","id":"film"},
      {"op":"create","id":"unused","name":"On the lift","object":detail},
      sequence("pair","Two takes")
    ]),
  )?;
  let original = documents(&dir);
  let click = |name: &str| app.click_control(name);
  let sources = click("scope-shots")?;
  assert_eq!(sources["library_size"], 4);
  app.capture("same-name")?;
  click("filters")?;
  click("filter-usage")?;
  click("filter-usage-3")?;
  let one = app.wait(|v| v["library_size"] == 1 && v["library_counting"] == false)?;
  assert_eq!(one["library_first"], "detail");
  click("filters")?;
  click("source-row-detail")?;
  app.send(seek(5, 4))?;
  let details = click("jump-uses")?;
  assert_eq!(details["occurrences"], 2);
  app.capture("both")?;
  let point = click("occurrence-1")?;
  assert_eq!(point["at"], json!(Time::millis(4250)));
  assert_eq!(point["placement"], "repeat");
  assert_eq!(point["local"], json!(Time::millis(1250)));
  assert_eq!(point["scope"], "shots");
  click("filter-reset")?;
  let unplaced = click("source-row-unused")?;
  assert_eq!(unplaced["occurrences"], 0);
  assert!(unplaced["inspector_rows"]["links"]["jump-uses"].is_null());
  app.capture("unused")?;
  let pair = click("sequence-pair")?;
  same(&pair, &point, &["sequence", "at", "placement", "local"]);
  assert!(documents(&dir) == original);
  let none = edit(&app, json!([{"op":"remove","id":"pair"}]))?;
  assert!(none["sequence"].is_null());
  assert_eq!(none["sequences"], json!([]));
  let shot = click("source-row-unused")?;
  assert_eq!(shot["source"], "unused");
  app.capture("no-sequences")?;
  let new = edit(&app, json!([sequence("later", "New assembly")]))?;
  assert_eq!(new["source"], "unused");
  let cut = click("sequence-later")?;
  assert_eq!(cut["sequence"], "later");
  assert_eq!(cut["placement"], "start");
  Ok(())
}
