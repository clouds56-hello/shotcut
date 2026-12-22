#[path = "comparison/shots.rs"]
mod shots;
use super::*;

#[test]
fn compare_the_order_without_stretching_a_shorter_or_silent_edit() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("comparison")?;
  let project = dir.join("sample");
  review_demo::create_spatial(&project)?;
  let files =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let start = app.ready()?;
  let original = app.send(json!({"op":"object","id":"film"}))?["object"].clone();
  let mut short = original.clone();
  short["shots"] = json!([{"id":"follow","shot":"passing"},{"id":"alternate","shot":"arrival"}]);
  short["audio"] = json!([]);
  let replace = |token: &Value, film: &Value| {
    app.send(
      json!({"op":"apply","token":token,"edits":[{"op":"replace","id":"film","object":film}]}),
    )
  };
  let edited = replace(&start["token"], &short)?;
  app.wait(|v| v["token"] == edited["token"])?;
  let before = files();
  app.send(seek(1, 1))?;
  app.send(json!({"op":"compare_base"}))?;
  let matched = app.wait(|v| v["ready"] == true && v["sides"] == 2)?;
  assert_eq!(matched["alignment"], "placement");
  assert_eq!(matched["placement"], "follow");
  assert_eq!(matched["a_placement"], "follow");
  assert_eq!(matched["a_at"], seek(4, 1)["at"]);
  assert_eq!(matched["duration"], seek(6, 1)["at"]);
  app.capture("same-shot")?;
  app.send(seek(4, 1))?;
  let added = app.ready()?;
  assert_eq!(added["a_gap"], "no_placement");
  assert_eq!(added["shown_zoom"]["a"], json!([]));
  assert_eq!(added["shown_zoom"]["b"].as_array().unwrap().len(), 1);
  assert!(added["comparison_error"].is_null());
  app.send(json!({"op":"start_trace","capacity":4}))?;
  app.capture("new-placement")?;
  let gap = app.send(json!({"op":"finish_trace"}))?;
  assert_eq!(gap["loading_paints"], json!({"primary":0,"reference":0}));
  let timed = app.click_control("align-time")?;
  assert_eq!(timed["alignment"], "timeline");
  assert_eq!(timed["a_at"], timed["sequence_at"]);
  assert_eq!(timed["duration"], seek(9, 1)["at"]);
  assert_eq!(timed["a_placement"], "follow");
  assert_eq!(timed["placement"], "alternate");
  assert_eq!(timed["waveform"], 0);
  assert!(timed["reference_waveform"].as_u64().unwrap() > 100);
  assert!(timed["reference_strip"].as_u64().unwrap() > 6);
  assert_eq!(timed["audition"], "b");
  app.send(json!({"op":"audition","side":"a"}))?;
  let view = app.capture("order")?;
  // The two strips show the same material in a different order. A close
  // view of the red lift should be brighter in the opposite half of each.
  let count = |x, track: &str| {
    let center = timed["inspector_rows"]["links"][track][1]
      .as_f64()
      .unwrap()
      .round() as u32;
    // Center the sample in the picture area below each strip's caption.
    red_pixels(&image::imageops::crop_imm(&view, x, center - 2, 395, 28).to_image())
  };
  assert!(count(545, "reference-shots") > count(125, "reference-shots"));
  assert!(count(125, "timeline-shots") > count(545, "timeline-shots"));
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["audio_clock"] == true && v["audio_peak"].as_f64().is_some_and(|p| p > 0.001))?;
  let silent = app.send(json!({"op":"audition","side":"b"}))?;
  assert_eq!(silent["audio_clock"], false);
  assert_eq!(silent["playing"], true);
  app.send(json!({"op":"pause"}))?;
  app.send(json!({"op":"audition","side":"a"}))?;
  app.send(seek(7, 1))?;
  for mode in ["scene", "canvas", "camera"] {
    app.send(json!({"op":"mode","mode":mode}))?;
    let tail = app.ready()?;
    assert!(tail["placement"].is_null() && tail["shot"].is_null());
    assert_eq!(tail["b_gap"], "end");
    assert_eq!(tail["shown_zoom"]["b"], json!([]));
    assert_eq!(tail["shown_zoom"]["a"].as_array().unwrap().len(), 1);
    assert_eq!(tail["a_placement"], "pull-back");
    assert!(tail["comparison_error"].is_null());
  }
  app.capture("short-b")?;
  app.send(json!({"op":"timeline","zoom":4.,"start":0.75}))?;
  app.send(json!({"op":"audition","side":"b"}))?;
  app.capture("zoom-tail")?;
  let shot = app.wait(|v| v["inspector_rows"]["links"]["align-placement"].is_array())?;
  app
    .send(json!({"op":"pointer_test","from":shot["inspector_rows"]["links"]["align-placement"]}))?;
  let returned = app.ready()?;
  assert_eq!(returned["placement"], "alternate");
  assert!(returned["b_gap"].is_null());
  assert_eq!(returned["reference_strip"], 0);
  assert_eq!(returned["duration"], seek(6, 1)["at"]);
  app.send(json!({"op":"history_panel","open":true}))?;
  app.wait(|v| v["changes"]["count"].as_u64().unwrap_or_default() > 0)?;
  app.send(
    json!({"op":"inspect_change","at":{"object":"film","part":"placement","item":"pull-back"}}),
  )?;
  app.wait(|v| v["changes"]["reference_destinations"] == 1)?;
  assert_eq!(
    app.view()?["changes"]["at_playhead"],
    json!({"a":false,"b":false})
  );
  assert_eq!(app.view()?["at"], returned["at"]);
  app.capture("removed")?;
  click_destination(&app)?;
  let restored = app.ready()?;
  assert_eq!(restored["a_placement"], "pull-back");
  assert_eq!(restored["b_gap"], "end");
  assert_eq!(restored["alignment"], "timeline");
  assert_eq!(
    restored["changes"]["at_playhead"],
    json!({"a":true,"b":false})
  );
  app.capture("watching-deletion")?;
  app.send(seek(3, 1))?;
  let moved = app.ready()?;
  assert_eq!(moved["changes"]["focus"], restored["changes"]["focus"]);
  assert_eq!(
    moved["changes"]["at_playhead"],
    json!({"a":false,"b":false})
  );
  click_destination(&app)?;
  app.ready()?;
  app.send(json!({"op":"history_panel","open":false}))?;
  assert!(before == files());

  let mut long = original.clone();
  long["shots"]
    .as_array_mut()
    .unwrap()
    .push(json!({"id":"again","shot":"passing"}));
  let longer = replace(&edited["token"], &long)?;
  app.wait(|v| v["token"] == longer["token"])?;
  let after = files();
  app.send(json!({"op":"timeline","zoom":1.,"start":0.}))?;
  app.send(json!({"op":"compare_by","mode":"timeline"}))?;
  app.send(seek(10, 1))?;
  let tail = app.ready()?;
  assert_eq!(tail["a_gap"], "end");
  assert_eq!(tail["placement"], "again");
  assert!(tail["comparison_error"].is_null());
  app.send(json!({"op":"audition","side":"a"}))?;
  app.capture("short-a")?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["audio_clock"] == true && v["at"] != tail["at"])?;
  assert_eq!(app.view()?["audio_peak"], 0.);
  app.send(json!({"op":"compare","revision":null}))?;
  let finished = app.send(json!({"op":"pause"}))?;
  assert!(finished["alignment"].is_null() && finished["audition"].is_null());
  assert!(after == files());
  app.quit()
}

fn click_destination(app: &Hidden) -> Result<()> {
  let state = app.wait(|v| {
    v["inspector_rows"]["links"]["first-destination"].is_array() && v["changes"]["pending"] == false
  })?;
  app.send(
    json!({"op":"pointer_test","from":state["inspector_rows"]["links"]["first-destination"]}),
  )?;
  Ok(())
}

#[test]
fn a_removed_sequence_plays_from_history_and_restores_the_live_bookmark() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("earlier-film")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let files =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let app = Hidden::open(&dir, &project, 960, 680, &out)?;
  let start = app.ready()?;
  let original = app.send(json!({"op":"object","id":"film"}))?["object"].clone();
  let edited = app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"remove","id":"film"},
    {"op":"create","id":"new","name":"New edit","object":original}
  ]}))?;
  app.wait(|v| v["token"] == edited["token"])?;
  app.send(seek(4, 1))?;
  let live = app.ready()?;
  assert_eq!(live["sequence"], "new");
  let before = files();
  app.send(json!({"op":"history_panel","open":true}))?;
  app.send(json!({"op":"compare_base"}))?;
  let absent = app.wait(|v| v["changes"]["count"] == 2 && v["ready"] == true)?;
  assert_eq!(absent["a_gap"], "no_sequence");
  let only_live = shots::changed(&app, 3)?;
  assert_eq!(only_live["changes"]["shots"]["target"]["side"], "b");
  app.send(json!({"op":"inspect_change","at":{"object":"film","part":"object"}}))?;
  app.wait(|v| v["changes"]["reference_destinations"] == 3)?;
  app.capture("deleted-sequence")?;
  click_destination(&app)?;
  let earlier = app.ready()?;
  assert_eq!(earlier["sequence"], "film");
  assert_eq!(earlier["reference_only"], true);
  assert_eq!(earlier["b_gap"], "no_sequence");
  assert_eq!(earlier["a_placement"], "dawn");
  assert_eq!(earlier["timeline_speed"], 1.);
  assert_eq!(earlier["input_timing"]["speed"], earlier["timeline_speed"]);
  assert_eq!(earlier["audition"], "a");
  assert!(
    app
      .send(json!({"op":"compare_by","mode":"placement"}))
      .is_err()
  );
  let old = shots::changed(&app, 3)?;
  assert_eq!(old["changes"]["shots"]["sequence"], "film");
  assert_eq!(old["changes"]["shots"]["target"]["side"], "a");
  app.capture("in-history")?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["audio_clock"] == true && v["at"] != earlier["at"])?;
  assert!(before == files());
  let update = app.send(json!({"op":"apply","token":edited["token"],"edits":[
    {"op":"reorder","id":"new","order":["passengers","dawn","valley"]}
  ]}))?;
  let again = app.wait(|v| v["token"] == update["token"])?;
  assert_eq!(again["sequence"], "film");
  assert_eq!(again["playing"], true);
  let after = files();
  app.send(json!({"op":"pause"}))?;
  app.send(json!({"op":"compare","revision":null}))?;
  let revived = app.ready()?;
  assert_eq!(revived["sequence"], "new");
  assert_eq!(revived["placement"], live["placement"]);
  assert_eq!(revived["local"], live["local"]);
  assert_ne!(revived["at"], live["at"]);
  assert_eq!(revived["reference_only"], false);
  assert!(after == files());
  app.quit()
}

#[test]
fn a_hard_cut_moved_into_a_dissolve_has_two_distinct_links() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("reorder")?;
  let project = dir.join("sample");
  review_demo::create_spatial(&project)?;
  let files =
    || ["first-light.review", "take.changes"].map(|name| fs::read(project.join(name)).unwrap());
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let start = app.ready()?;
  let mut film = app.send(json!({"op":"object","id":"film"}))?["object"].clone();
  film["shots"].as_array_mut().unwrap().swap(1, 2);
  film["shots"][1]["transition"] = json!({"from":"wide","duration":seek(1,1)["at"]});
  film["audio"][0]["span"]["duration"] = seek(8, 1)["at"].clone();
  let edit=app.send(json!({"op":"apply","token":start["token"],"edits":[{"op":"replace","id":"film","object":film}]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let before = files();
  let order = json!({"object":"film","part":"shot_order"});
  let join = json!({"object":"film","part":"transition","item":"pull-back"});
  let describe = |focus: &Value| {
    app.send(
      json!({"op":"describe_changes","from":{"kind":"base","token":edit["token"]},
    "to":{"kind":"working","token":edit["token"]},"focus":focus}),
    )
  };
  let moved = describe(&order)?;
  for (side, first) in [("before", "follow"), ("after", "pull-back")] {
    let uses = moved["uses"][side].as_array().unwrap();
    assert_eq!(uses.len(), 2);
    assert_eq!(uses[0]["placement"], first);
    assert!(!uses.iter().any(|u| u["placement"] == "wide"));
  }
  let changed = describe(&join)?;
  assert_eq!(
    changed["uses"]["before"][0]["span"],
    json!({"start":seek(6,1)["at"],"duration":seek(1,24)["at"]})
  );
  assert_eq!(
    changed["uses"]["after"][0]["span"],
    json!({"start":seek(2,1)["at"],"duration":seek(1,1)["at"]})
  );
  app.send(seek(1, 1))?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"history_panel","open":true}))?;
  app.wait(|v| v["changes"]["count"].as_u64().is_some_and(|n| n > 1))?;
  let inspect = |at: &Value, n: u32| -> Result<Value> {
    app.send(json!({"op":"inspect_change","at":at}))?;
    app.wait(|v| {
      v["changes"]["focus"] == *at
        && v["changes"]["destinations"] == n
        && v["changes"]["pending"] == false
    })
  };
  let parked = inspect(&order, 2)?;
  assert_eq!(
    parked["changes"]["at_playhead"],
    json!({"a":false,"b":false})
  );
  assert_eq!(parked["at"], seek(1, 1)["at"]);
  app.capture("moved")?;
  inspect(&join, 1)?;
  app.capture("compare")?;
  click_destination(&app)?;
  let blend = app.ready()?;
  assert_eq!(blend["placement"], "pull-back");
  assert_eq!(blend["at"], seek(5, 2)["at"]);
  assert_eq!(blend["a_at"], seek(13, 2)["at"]);
  assert_eq!(blend["changes"]["at_playhead"], json!({"a":false,"b":true}));
  app.capture("dissolve")?;
  let link = app.wait(|v| v["inspector_rows"]["links"]["earlier-destination"].is_array())?;
  app.send(
    json!({"op":"pointer_test","from":link["inspector_rows"]["links"]["earlier-destination"]}),
  )?;
  let cut = app.ready()?;
  assert_eq!(cut["alignment"], "timeline");
  assert_eq!(cut["at"], seek(6, 1)["at"]);
  assert_eq!(cut["a_placement"], "pull-back");
  assert_eq!(cut["changes"]["at_playhead"], json!({"a":true,"b":false}));
  app.capture("cut")?;
  app.send(json!({"op":"play"}))?;
  let beyond = app.wait(|v| v["playing"] == true && v["changes"]["at_playhead"]["a"] == false)?;
  assert_eq!(beyond["changes"]["focus"], join);
  app.send(json!({"op":"pause"}))?;
  assert!(files() == before);
  app.quit()
}

#[test]
fn independent_edits_open_at_one_time_and_keep_explicit_alignment() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("independent-cuts")?;
  let project = dir.join("sample");
  review_demo::create_spatial(&project)?;
  let app = Hidden::open(&dir, &project, 1270, 820, &out)?;
  let initial = app.ready()?;
  let mut film = app.send(json!({"op":"object","id":"film"}))?["object"].clone();
  film["shots"] = json!([{"id":"intro","shot":"passing"},{"id":"end","shot":"arrival"}]);
  film["audio"] = json!([]);
  let edit = app.send(json!({"op":"apply","token":initial["token"],"edits":[
    {"op":"replace","id":"film","object":film}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let before = documents(&project)?;
  app.send(seek(1, 1))?;
  app.send(json!({"op":"compare_base"}))?;
  let v = app.wait(|v| v["sides"] == 2 && v["ready"] == true)?;
  assert_eq!(v["alignment"], "timeline");
  assert_eq!(v["a_at"], v["sequence_at"]);
  assert!(v["a_gap"].is_null() && v["b_gap"].is_null());
  assert_eq!(v["placement"], "intro");
  assert_ne!(v["a_placement"], v["placement"]);
  app.capture("both")?;
  app.send(json!({"op":"compare_by","mode":"placement"}))?;
  let v = app.ready()?;
  assert_eq!(v["a_gap"], "no_placement");
  app.send(seek(2, 1))?;
  assert_eq!(app.ready()?["alignment"], "placement");
  app.send(json!({"op":"compare","revision":null}))?;
  app.ready()?;
  app.send(json!({"op":"compare","revision":initial["base"]}))?;
  let v = app.wait(|v| v["sides"] == 2 && v["ready"] == true)?;
  assert_eq!(v["alignment"], "timeline");
  assert!(v["a_gap"].is_null() && v["b_gap"].is_null());
  assert_eq!(v["token"], edit["token"]);
  assert_eq!(documents(&project)?, before);
  app.quit()
}

#[test]
fn history_follows_each_film_and_keeps_shared_and_unused_inputs_reachable() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("history-films")?;
  let app = Hidden::open(&dir, &project, 860, 560, &out)?;
  let start = app.ready()?;
  let film = |id: &str, shot: &str| {
    json!({
      "op":"create","id":id,"name":id,
      "object":{"kind":"sequence","size":{"width":1280,"height":720},
        "frame_duration":{"ticks":1,"scale":24},"shots":[{"id":"only","shot":shot}]}
    })
  };
  let added = app.send(json!({"op":"apply","token":start["token"],"edits":[
    film("ridge-cut","opening"),film("lift-cut","detail")
  ]}))?;
  let published = app.send(json!({"op":"publish","token":added["token"],
    "branch":"main","message":"Separate the summit and the lift"}))?;
  app.wait(|v| v["token"] == published["token"])?;
  let spare = app.send(json!({"op":"object","id":"opening"}))?["object"].clone();
  let edited = app.send(json!({"op":"apply","token":published["token"],"edits":[
    {"op":"rename","id":"ridge","name":"The summit"},
    {"op":"rename","id":"bells","name":"Morning music"},
    {"op":"create","id":"unused","name":"Alternate opening","object":spare}
  ]}))?;
  app.wait(|v| v["token"] == edited["token"])?;
  let before = documents(&project)?;
  let select = |id: &str| app.send(json!({"op":"select_sequence","id":id}));
  select("film")?;
  app.send(json!({"op":"history_panel","open":true}))?;
  app.send(json!({"op":"compare_base"}))?;
  let initial = app.wait(|v| v["changes"]["count"] == 3 && v["ready"] == true)?;
  let changes = shots::changed(&app, 0)?;
  assert!(changes["changes"]["shots"]["target"].is_null());
  assert_eq!(initial["changes"]["scope_sequence"], "film");
  assert_eq!(initial["changes"]["list_count"], 2);
  app.capture("opening")?;
  let visit = |key: &str| -> Result<Value> {
    app.click_control(key)?;
    app.wait(|v| v["changes"]["pending"] == false)
  };
  let first = visit("first-change")?;
  let second = visit("next-change")?;
  assert_ne!(first["changes"]["focus"], second["changes"]["focus"]);
  assert!(second["inspector_rows"]["links"]["next-change"].is_null());
  let previous = visit("previous-change")?;
  assert_eq!(previous["changes"]["focus"], first["changes"]["focus"]);
  visit("change-list")?;
  select("ridge-cut")?;
  let summit = visit("first-change")?;
  assert_eq!(summit["changes"]["focus"]["object"], "ridge");
  assert_eq!(summit["changes"]["list_count"], 1);
  assert_eq!(summit["changes"]["destinations"], 2);
  assert_eq!(summit["changes"]["shots"]["sequence"], "ridge-cut");
  assert_eq!(summit["changes"]["shots"]["count"], 0);
  select("lift-cut")?;
  let empty = app.ready()?;
  assert!(empty["changes"]["focus"].is_null());
  assert_eq!(empty["changes"]["list_count"], 0);
  assert_eq!(empty["changes"]["count"], 3);
  let none = shots::changed(&app, 0)?;
  assert!(none["changes"]["shots"]["target"].is_null());
  assert!(
    app
      .send(json!({"op":"visit_changed_shot","sequence":"ridge-cut","placement":"only"}))
      .is_err()
  );
  assert!(
    app
      .send(json!({"op":"visit_changed_shot","sequence":"lift-cut","placement":"only"}))
      .is_err()
  );
  assert_eq!(app.ready()?["at"], none["at"]);
  app.capture("untouched")?;
  let all = visit("changes-project")?;
  assert_eq!(all["changes"]["list_count"], 3);
  assert!(all["changes"]["scope_sequence"].is_null());
  select("film")?;
  assert_eq!(app.ready()?["changes"]["list_count"], 3);
  assert_eq!(visit("changes-sequence")?["changes"]["list_count"], 2);
  let address = json!({"object":"unused","part":"object"});
  app.send(json!({"op":"inspect_change","at":address}))?;
  let outside = app.wait(|v| v["changes"]["pending"] == false)?;
  assert_eq!(outside["changes"]["focus"], address);
  assert!(outside["changes"]["scope_sequence"].is_null());
  assert_eq!(outside["changes"]["list_count"], 3);
  assert_eq!(outside["changes"]["destinations"], 0);
  assert_eq!(documents(&project)?, before);
  visit("change-list")?;
  visit("changes-sequence")?;
  select("lift-cut")?;
  let refresh = app.send(json!({"op":"apply","token":edited["token"],"edits":[
    {"op":"rename","id":"cabin","name":"Lift car"}
  ]}))?;
  let live = app.wait(|v| v["token"] == refresh["token"] && v["changes"]["count"] == 4)?;
  assert_eq!(live["sequence"], "lift-cut");
  assert_eq!(live["changes"]["scope_sequence"], "lift-cut");
  assert_eq!(live["changes"]["list_count"], 1);
  let found = shots::changed(&app, 0)?;
  assert_eq!(found["changes"]["shots"]["sequence"], "lift-cut");
  let after = documents(&project)?;
  assert_eq!(
    visit("first-change")?["changes"]["focus"]["object"],
    "cabin"
  );
  app.capture("refreshed")?;
  assert_eq!(documents(&project)?, after);
  visit("change-list")?;

  // The same picture is placed at different times on two timelines.
  // An edit arriving from the agent must replace a metadata-only result.
  let changed = app.send(json!({"op":"apply","token":refresh["token"],"edits":[
    {"op":"set_post","id":"detail","post":[{"kind":"exposure","stops":0.28}]}
  ]}))?;
  app.wait(|v| v["token"] == changed["token"])?;
  let pair = documents(&project)?;
  let target = |v: &Value| v["changes"]["shots"]["target"].clone();
  let lift = shots::changed(&app, 1)?;
  assert_eq!(target(&lift)["placement"], "only");
  assert_eq!(target(&lift)["shot"], "detail");
  let filtered = app.click_control("filter-shot-changes")?;
  assert_eq!(filtered["changes"]["scope_placement"], "only");
  select("film")?;
  let shared = shots::changed(&app, 1)?;
  assert_eq!(target(&shared)["placement"], "passengers");
  assert_ne!(target(&shared)["at"], target(&lift)["at"]);
  select("ridge-cut")?;
  let empty = shots::changed(&app, 0)?;
  assert_eq!(empty["changes"]["shots"]["sequence"], "ridge-cut");
  assert!(empty["changes"]["scope_placement"].is_null());
  assert!(
    app
      .send(json!({"op":"visit_changed_shot","sequence":"film","placement":"passengers"}))
      .is_err()
  );
  assert_eq!(pair, documents(&project)?);
  app.quit()
}

/// The same shot shown side by side must have one pixel grid. A
/// fractional translation changes the filtering of even identical inputs.
#[test]
fn identical_panes_stay_registered_as_the_available_width_changes() -> Result<()> {
  let (_tmp, project, app) = fixture("paired-grid", 1400, 803)?;
  let snapshot = documents(&project)?;
  let base = app.ready()?;
  app.send(seek(3, 4))?;
  app.send(json!({"op":"compare","revision":base["base"]}))?;
  app.wait(|v| v["sides"] == 2 && v["ready"] == true)?;
  let read = |name: &str, left: u32, offset: u32| -> Result<()> {
    let image = app.capture(name)?;
    let mut difference = 0_u64;
    let mut peak = 0;
    let mut range = (255, 0);
    for y in 250..370 {
      for x in left..left + 240 {
        let a = image.get_pixel(x, y);
        let b = image.get_pixel(x + offset, y);
        for c in 0..3 {
          let d = a[c].abs_diff(b[c]);
          difference += u64::from(d);
          peak = peak.max(d);
          range = (range.0.min(a[c]), range.1.max(a[c]));
        }
      }
    }
    ensure!(range.1 - range.0 > 35, "missing picture in {name}");
    // Allow isolated rounding of the last bit by the texture sampler.
    ensure!(
      peak <= 1 && difference < 864,
      "shifted images in {name} · peak {peak} · total {difference}"
    );
    Ok(())
  };
  for scale in ["fit", "actual", "double"] {
    app.send(json!({"op":"monitor_zoom","scale":scale,"center":[0.447,0.355]}))?;
    read(scale, 350, 426)?;
  }
  app.send(json!({"op":"monitor_zoom","scale":"fit"}))?;
  app.send(json!({"op":"library_panel","open":false}))?;
  read("inspector", 165, 552)?;
  app.send(json!({"op":"inspector_panel","open":false}))?;
  read("open", 232, 692)?;
  assert_eq!(documents(&project)?, snapshot);
  app.quit()
}

/// A and the live edit reuse both shot IDs, but name different lenses.
/// Selecting an archived key must never inspect the working shot.
#[test]
fn inspect_both_clocks_in_a_dissolve_that_only_exists_in_history() -> Result<()> {
  let (_tmp, project, app) = fixture("reference-keys", 1400, 890)?;
  let start = app.ready()?;
  let t = review_core::Time::millis;
  let size = json!({"width":640,"height":360});
  let take = |id: &str, name: &str, zoom: f64, extent: u64| {
    json!({
    "op":"create","id":id,"name":name,"object":{
      "kind":"shot","source":"selection","duration":t(4000),"size":size,"camera":{"zoom":zoom},
      "time_map":[{"at":t(0),"input":t(0)},{"at":t(1000),"input":t(extent/4)},
        {"at":t(4000),"input":t(extent)}]
    }})
  };
  let added = app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"create","id":"selection","name":"Lift","object":{
      "kind":"clip","source":"cabin","span":{"start":t(0),"duration":t(6000)}
    }},
    take("slow","Approach",1.5,2000),
    take("fast","Departure",1.2,6000),
    {"op":"create","id":"earlier","name":"Earlier cut","object":{
      "kind":"sequence","size":size,"frame_duration":t(40),
      "shots":[{"id":"leave","shot":"slow"},
        {"id":"arrive","shot":"fast","transition":{"from":"leave","duration":t(500)}}]
    }}
  ]}))?;
  let saved = app
    .send(json!({"op":"publish","token":added["token"],"branch":"main","message":"Two clocks"}))?;
  let edit = app.send(json!({"op":"apply","token":saved["token"],"edits":[
    {"op":"remove","id":"earlier"},
    {"op":"rename","id":"slow","name":"Working shot"},
    {"op":"set_camera","id":"slow","camera":{"zoom":1.05}},
    {"op":"set_time_map","id":"slow","time_map":[]}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  app.send(json!({"op":"select_sequence","id":"film"}))?;
  app.send(seek(7, 2))?;
  let live = app.ready()?;
  let files = documents(&project)?;
  app.send(json!({"op":"compare_base"}))?;
  app.send(json!({"op":"visit_reference","sequence":"earlier","at":t(3750)}))?;
  app.send(json!({"op":"history_panel","open":false}))?;
  let incoming = app.ready()?;
  assert_eq!(incoming["reference_only"], true);
  assert_eq!(incoming["transition"]["inspecting"], "arrive");
  assert_eq!(incoming["camera_zoom"], 1.2);
  assert_eq!(incoming["timeline_speed"], 1.5);
  assert_eq!(incoming["b_gap"], "no_sequence");
  assert_eq!(incoming["shown_zoom"], json!({"a":[1.5,1.2],"b":[]}));
  app.capture("incoming")?;
  let first = app.click_control("timeline-outgoing")?;
  assert_eq!(first["transition"]["inspecting"], "leave");
  app.wait(|v| v["transition"]["samples_ready"] == true)?;
  assert_eq!(first["camera_zoom"], 1.5);
  assert_eq!(first["timeline_speed"], 0.5);
  assert_eq!(first["input_timing"]["speed"], 0.5);
  assert_eq!(first["input_timing"]["input"], json!(t(1875)));
  assert_eq!(first["shown_zoom"], incoming["shown_zoom"]);
  assert_eq!(first["at"], incoming["at"]);
  app.capture("outgoing")?;
  for mode in ["canvas", "scene", "camera"] {
    app.send(json!({"op":"mode","mode":mode}))?;
    let view = app.ready()?;
    assert_eq!(view["transition"]["inspecting"], "leave");
    assert_eq!(view["camera_zoom"], 1.5);
    if mode != "camera" {
      assert_eq!(view["a_placement"], "leave");
      assert_eq!(view["shown_zoom"], json!({"a":[1.5],"b":[]}));
    } else {
      assert_eq!(view["shown_zoom"], incoming["shown_zoom"]);
    }
    app.capture(mode)?;
  }
  let end = app.click_control("timeline-speed-end")?;
  assert_eq!(end["at"], json!(t(3960)));
  assert_eq!(end["transition"]["inspecting"], "leave");
  assert_eq!(end["timeline_speed"], 0.5);
  let switched = app.click_control("timeline-incoming")?;
  assert_eq!(switched["at"], end["at"]);
  assert_eq!(switched["timeline_speed"], 1.5);
  assert_eq!(switched["camera_zoom"], 1.2);

  // Navigate A when B is absent. A fresh jump to the start of a
  // dissolve inspects the incoming placement, including at zero weight.
  let head = app.click_control("prev-shot")?;
  assert_eq!(head["at"], json!(t(3500)));
  assert_eq!(head["transition"]["inspecting"], "arrive");
  assert_eq!(head["camera_zoom"], 1.2);
  assert_eq!(head["shown_zoom"], json!({"a":[1.5],"b":[]}));
  app.send(seek(3501, 1000))?;
  let tiny = app.ready()?;
  assert_eq!(tiny["shown_zoom"], incoming["shown_zoom"]);
  app.capture("first-blend")?;
  app.send(seek(3999, 1000))?;
  let last = app.ready()?;
  assert_eq!(last["shown_zoom"], incoming["shown_zoom"]);
  app.capture("last-blend")?;
  app.send(seek(7, 2))?;
  app.ready()?;
  let first = app.click_control("prev-shot")?;
  assert_eq!(first["at"], json!(t(0)));
  assert_eq!(first["camera_zoom"], 1.5);
  let next = app.click_control("next-shot")?;
  assert_eq!(next["at"], head["at"]);
  assert_eq!(next["camera_zoom"], 1.2);
  // The 7.5 second cut ends halfway through frame 187 at 25 fps.
  assert_eq!(app.click_control("next-shot")?["at"], json!(t(7480)));
  app.send(json!({"op":"select_source","id":"slow","at":t(275)}))?;
  let open = app.ready()?;
  assert_eq!(open["source"], "slow");
  assert_eq!(open["at"], json!(t(275)));
  app.capture("source")?;
  assert!(
    app
      .send(json!({"op":"select_shot","placement":"unknown"}))
      .is_err()
  );
  assert_eq!(app.ready()?["source"], "slow");
  app.send(json!({"op":"select_shot","placement":"leave"}))?;
  let jumped = app.ready()?;
  assert!(jumped["source"].is_null());
  assert_eq!(jumped["at"], first["at"]);
  assert_eq!(jumped["reference_only"], true);
  assert_eq!(jumped["camera_zoom"], first["camera_zoom"]);
  assert_eq!(documents(&project)?, files);
  app.send(json!({"op":"compare","revision":null}))?;
  let returned = app.ready()?;
  assert_eq!(returned["sequence"], live["sequence"]);
  assert_eq!(returned["at"], live["at"]);
  assert_eq!(returned["token"], live["token"]);
  assert_eq!(documents(&project)?, files);
  app.quit()
}
