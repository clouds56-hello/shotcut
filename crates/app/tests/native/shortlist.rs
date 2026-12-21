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
