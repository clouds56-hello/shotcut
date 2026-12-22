use super::*;
use review_core::Time;

pub(super) fn selections() -> Vec<Value> {
  (1..=204).map(|i|{
    let quality=match i{1=>Some(0),2=>None,_=>Some(80+i%20)};
    json!({"op":"create","id":format!("turn-{i:03}"),"name":format!("Turn {i:03}"),
      "object":{"kind":"clip","source":if i<=120{"ridge"}else{"cabin"},
        "span":{"start":Time::millis(i*10),"duration":Time::millis(500)},
        "image_quality":quality,"moments":[{"at":Time::millis(250),"text":format!("spray {i:03}")}]
      }
    })
  }).collect()
}

fn clips(app: &Hidden, expected: usize) -> Result<Value> {
  app.wait(|v| {
    v["library_counting"] == false
      && v["library_problem"].is_null()
      && v["library_size"] == expected
      && v["pending"] == 0
  })
}

#[test]
fn shortlist_follows_a_cut_and_keeps_the_top_take_and_monitor() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("shortlist")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let before = app.ready()?;
  let add = app.send(json!({"op":"apply","token":before["token"],"edits":selections()}))?;
  app.wait(|v| v["token"] == add["token"])?;
  app.send(seek(4, 1))?;
  app.send(json!({"op":"scope","scope":"clips"}))?;
  clips(&app, 205)?;
  let snapshot = || -> Result<_> {
    Ok((
      fs::read(project.join("first-light.review"))?,
      fs::read(project.join("take.changes"))?,
    ))
  };
  let protected = snapshot()?;
  let click = |key: &str| app.click_control(key);
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  let scroll = |dy: f64| app.send(json!({"op":"scroll_test","at":[80,357],"delta":dy}));
  scroll(-3700.)?;
  let parked = app.wait(|v| v["library_start"].as_u64().unwrap() > 30 && v["pending"] == 0)?;
  click("filters")?;
  click("filter-usage")?;
  click("filter-usage-1")?;
  clips(&app, 204)?;
  click("filter-quality")?;
  app.capture("quality")?;
  click("filter-quality-4")?;
  click("filter-sort")?;
  click("filter-sort-3")?;
  let result = clips(&app, 202)?;
  assert_eq!(result["library_counts"]["clips"], 202);
  assert_eq!(result["library_totals"]["clips"], 205);
  assert_eq!(result["library_first"], "turn-019");
  assert_eq!(result["library_filter"]["order"], "quality");
  app.capture("narrowed")?;
  click("filters")?;
  scroll(-2800.)?;
  let visible = app.wait(|v| v["library_start"].as_u64().unwrap() > 20 && v["pending"] == 0)?;
  let top = visible["library_first"].clone();
  assert_ne!(top, "turn-200");
  for field in [
    "source",
    "placement",
    "at",
    "sequence",
    "token",
    "clock_generation",
  ] {
    assert_eq!(visible[field], parked[field], "{field}");
  }
  assert!(visible["tiles"].as_u64().unwrap() < 55);
  assert!(protected == snapshot()?);
  let raised = app.send(json!({"op":"apply","token":add["token"],"edits":[
    {"op":"set_clip_quality","id":"turn-200","image_quality":100},
    {"op":"rename","id":"turn-003","name":"New title"}
  ]}))?;
  app.wait(|v| {
    v["token"] == raised["token"] && v["library_first"] == top && v["library_counting"] == false
  })?;
  let size = json!({"width":320,"height":180});
  let used=app.send(json!({"op":"apply","token":raised["token"],"edits":[
    {"op":"create","id":"fast","name":"Fast","object":{"kind":"shot","size":size,"source":"turn-019","duration":Time::millis(500)}},
    {"op":"create","id":"teaser","name":"Teaser","object":{"kind":"sequence","size":size,"frame_duration":Time::millis(40),"shots":[{"id":"turn","shot":"fast"}]}}
  ]}))?;
  let updated = clips(&app, 201)?;
  assert_eq!(updated["token"], used["token"]);
  assert_eq!(updated["library_totals"]["shots"], 4);
  assert_eq!(updated["library_totals"]["clips"], 205);
  assert_eq!(updated["library_first"], top);
  assert_eq!(updated["sequence"], "film");
  let protected = snapshot()?;
  click("filters")?;
  click("usage-here")?;
  assert_eq!(clips(&app, 202)?["library_first"], "turn-200");
  key("escape")?;
  app.send(json!({"op":"select_sequence","id":"teaser"}))?;
  // Both timelines have 202 unused matches. The teaser includes turn-019
  // and frees the opening selection, which the main cut still uses.
  clips(&app, 202)?;
  key("cmd-f")?;
  app.send(json!({"op":"text_test","text":"spray 019"}))?;
  key("enter")?;
  clips(&app, 0)?;
  app.send(json!({"op":"select_sequence","id":"film"}))?;
  let one = clips(&app, 1)?;
  assert_eq!(one["library_first"], "turn-019");
  app.capture("one")?;
  app.send(json!({"op":"pointer_test","from":[90,191]}))?;
  let opened = app.wait(|v| v["source"] == "turn-019" && v["ready"] == true)?;
  assert_eq!(opened["at"], json!(Time::millis(250)));
  key("escape")?;
  assert_eq!(clips(&app, 202)?["source"], "turn-019");
  click("filter-reset")?;
  let restored = clips(&app, 205)?;
  assert_eq!(restored["library_first"], parked["library_first"]);
  assert_eq!(restored["source"], "turn-019");
  click("same-source")?;
  let from = clips(&app, 121)?;
  assert_eq!(from["library_filter"]["source"], "ridge");
  ensure!(
    from["library_start"].as_u64().unwrap() < 18 && from["library_end"].as_u64().unwrap() > 18,
    "Selected clip is outside the visible list"
  );
  app.capture("same-source")?;
  app.send(json!({"op":"scope","scope":"assets"}))?;
  assert_eq!(clips(&app, 9)?["source"], "turn-019");
  app.send(json!({"op":"scope","scope":"clips"}))?;
  assert_eq!(clips(&app, 121)?["at"], opened["at"]);
  click("same-source")?;
  let back = clips(&app, 205)?;
  assert_eq!(back["library_first"], parked["library_first"]);
  assert_eq!(back["library_filter"]["order"], "relevance");
  app.send(json!({"op":"inspect_input","id":"ridge","at":Time::millis(640)}))?;
  app.wait(|v| v["source"] == "ridge" && v["ready"] == true)?;
  click("same-source")?;
  let near = clips(&app, 121)?;
  // The earlier opening selection adds one row before turn-064.
  ensure!(
    near["library_start"].as_u64().unwrap() <= 64 && near["library_end"].as_u64().unwrap() > 64
  );
  assert_eq!(near["source"], "ridge");
  assert_eq!(near["at"], json!(Time::millis(640)));
  app.capture("recording")?;
  assert!(protected == snapshot()?);
  app.quit()
}

#[test]
fn small_library_choices_distinguish_an_unrated_input_from_zero() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("compact-filters")?;
  let app = Hidden::open(&dir, &project, 860, 580, &out)?;
  let v = app.ready()?;
  let added = app.send(json!({"op":"apply","token":v["token"],"edits":selections()}))?;
  app.wait(|v| v["token"] == added["token"])?;
  let click = |key: &str| app.click_control(key);
  let key = |key: &str| app.send(json!({"op":"key_test","key":key}));
  click("filters")?;
  click("filter-type")?;
  app.capture("types")?;
  click("filter-type-3")?;
  assert_eq!(clips(&app, 1)?["library_first"], "bells");
  app.send(json!({"op":"scope","scope":"clips"}))?;
  clips(&app, 205)?;
  app.capture("list")?;
  click("filters")?;
  click("filter-quality")?;
  click("filter-quality-1")?;
  assert_eq!(clips(&app, 1)?["library_first"], "turn-002");
  click("filter-quality")?;
  click("filter-quality-2")?;
  let scored = clips(&app, 204)?;
  assert_eq!(scored["library_totals"]["clips"], 205);
  app.capture("rated")?;
  click("filter-camera")?;
  click("filter-camera-1")?;
  assert_eq!(clips(&app, 1)?["library_first"], "summit");
  click("filter-usage")?;
  click("filter-usage-1")?;
  let none = clips(&app, 0)?;
  assert_eq!(none["library_counts"]["clips"], 0);
  assert_eq!(none["library_totals"]["clips"], 205);
  assert_eq!(none["library_totals"]["assets"], 9);
  app.capture("empty")?;
  click("filter-reset")?;
  click("filters")?;
  click("filter-quality")?;
  click("score-up")?;
  clips(&app, 193)?;
  app.capture("step")?;
  key("escape")?;
  key("escape")?;
  app.send(json!({"op":"scope","scope":"assets"}))?;
  assert_eq!(clips(&app, 1)?["library_first"], "bells");
  app.capture("assets")?;
  app.quit()
}

#[test]
fn recording_selections_work_without_placements_and_follow_trim_changes() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("recording-clips")?;
  let app = Hidden::open(&dir, &project, 1350, 840, &out)?;
  let start = app.ready()?;
  let take = app.send(json!({"op":"object","id":"ridge"}))?["object"].clone();
  let clip = |op: &str, id: &str, source: &str, offset| {
    json!({
      "op":op,"id":id,"name":id,
      "object":{"kind":"clip","source":source,
        "span":{"start":Time::millis(offset),"duration":Time::millis(500)},
        "image_quality":80}
    })
  };
  let edit = app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"create","id":"unused","name":"Second take","object":take},
    clip("create","lodge","unused",2250),clip("create","skiers","unused",1250),
    clip("create","still","cabin",700),clip("create","music","bells",3000)
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let snap = documents(&project)?;
  app.send(json!({"op":"select_source","id":"cabin"}))?;
  let still = app.ready()?;
  assert!(still["inspector_rows"]["links"]["next-clip-start"].is_null());
  assert!(still["inspector_rows"]["links"]["seek-source-clip-0"].is_null());
  let picture = app.click_control("open-source-clip-0")?;
  assert_eq!(picture["source"], "still");
  assert_eq!(picture["at"], json!(Time::ZERO));
  app.send(json!({"op":"select_source","id":"bells"}))?;
  let sound = app.click_control("seek-source-clip-0")?;
  assert_eq!(sound["at"], json!(Time::seconds(3)));
  assert_eq!(app.click_control("open-source-clip-0")?["source"], "music");
  app.send(json!({"op":"select_source","id":"unused"}))?;
  let parked = app.ready()?;
  app.capture("trims")?;
  let first = app.click_control("seek-source-clip-0")?;
  assert_eq!(first["at"], json!(Time::millis(1250)));
  let next = app.click_control("next-clip-start")?;
  assert_eq!(next["at"], json!(Time::millis(2250)));
  let back = app.click_control("previous-clip-start")?;
  assert_eq!(back["at"], first["at"]);
  app.send(seek(3, 2))?;
  app.ready()?;
  let inside = app.click_control("open-source-clip-0")?;
  assert_eq!(inside["source"], "skiers");
  assert_eq!(inside["at"], json!(Time::millis(250)));
  app.send(json!({"op":"source_back"}))?;
  let restored = app.ready()?;
  assert_eq!(restored["source"], "unused");
  assert_eq!(restored["at"], json!(Time::millis(1500)));
  assert_eq!(restored["sequence_at"], parked["sequence_at"]);
  app.click_control("same-source")?;
  clips(&app, 2)?;
  assert_eq!(documents(&project)?, snap);
  let mut change = clip("replace", "skiers", "unused", 600);
  change.as_object_mut().unwrap().remove("name");
  let moved = app.send(json!({"op":"apply","token":edit["token"],"edits":[change]}))?;
  let fresh = app.wait(|v| v["token"] == moved["token"] && v["ready"] == true)?;
  assert_eq!(fresh["at"], restored["at"]);
  let trimmed = app.click_control("seek-source-clip-0")?;
  assert_eq!(trimmed["at"], json!(Time::millis(600)));
  assert_eq!(trimmed["token"], moved["token"]);
  app.quit()
}

/// Counting is a background annotation. A source can have trims without
/// any authored route, or be used only outside the active sequence.
#[test]
fn unfiltered_rows_follow_the_selected_cut_without_hiding_unused_trims() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("row-uses")?;
  let app = Hidden::open(&dir, &project, 1300, 810, &out)?;
  let before = app.ready()?;
  let size = json!({"width":320,"height":180});
  let clip = |id: &str, start| {
    json!({"op":"create","id":id,"name":id,
      "object":{"kind":"clip","source":"ridge",
        "span":{"start":Time::millis(start),"duration":Time::millis(500)}}})
  };
  let added = app.send(json!({"op":"apply","token":before["token"],"edits":[
    clip("alternate", 1000),clip("spare", 1600),
    {"op":"create","id":"closer","name":"Closer","object":{"kind":"shot",
      "size":size,"source":"alternate","duration":Time::millis(500)}},
    {"op":"create","id":"teaser","name":"Teaser","object":{"kind":"sequence",
      "size":size,"frame_duration":Time::millis(40),
      "shots":[{"id":"first","shot":"closer"},{"id":"last","shot":"closer"}]}}
  ]}))?;
  let has = |v: &Value, key: &str| v["inspector_rows"]["links"][key].is_array();
  let scope = |name: &str| app.send(json!({"op":"scope","scope":name}));
  let tab = |name: &str| app.send(json!({"op":"select_sequence","id":name}));
  app.wait(|v| v["token"] == added["token"])?;
  let snapshot = documents(&project)?;
  scope("clips")?;
  let first = app.wait(|v| {
    has(v, "source-here-1-summit")
      && has(v, "source-total-2-alternate")
      && has(v, "source-row-spare")
      && v["ready"] == true
  })?;
  assert_eq!(first["sequence"], "film");
  assert_eq!(first["library_size"], 3);
  assert!(first["library_filter"]["usage"].is_null());
  assert!(!has(&first, "source-total-0-spare"));
  app.capture("other-cut")?;
  tab("teaser")?;
  scope("clips")?;
  let other = app.wait(|v| has(v, "source-here-2-alternate") && has(v, "source-total-1-summit"))?;
  assert!(!has(&other, "source-here-1-summit"));
  assert_eq!(other["library_size"], 3);
  app.send(json!({"op":"select_source","id":"ridge","at":Time::millis(1100)}))?;
  let seen = app.wait(|v| {
    v["ready"] == true
      && has(v, "source-here-3-ridge")
      && has(v, "trim-here-2-alternate")
      && has(v, "trim-total-1-summit")
  })?;
  assert_eq!(seen["at"], json!(Time::millis(1100)));
  app.capture("recording")?;
  tab("film")?;
  scope("clips")?;
  app.wait(|v| has(v, "source-here-1-summit"))?;
  assert_eq!(documents(&project)?, snapshot);
  let undo = app.send(json!({"op":"undo","token":added["token"]}))?;
  // The surviving row is identical before and after undo. Wait for the
  // new list to paint after the model reports its new size.
  let reverted = app.wait(|v| {
    v["token"] == undo["token"]
      && v["library_size"] == 1
      && v["library_end"] == 1
      && has(v, "source-here-1-summit")
      && !has(v, "source-row-alternate")
      && !has(v, "source-row-spare")
  })?;
  app.capture("after-undo")?;
  assert_eq!(reverted["library_first"], "summit");
  app.quit()
}
