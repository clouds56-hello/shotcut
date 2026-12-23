use super::*;

/// Start the comparison from inside the input. No visit to History
/// or to the parked placement should be required to explain the pair.
#[test]
fn compare_an_unchanged_input_in_the_changed_shot_that_uses_it() -> Result<()> {
  let (_tmp, project, app) = fixture("source-context", 860, 560)?;
  let t = Time::millis;
  let start = app.ready()?;
  let edit = app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"set_lens","id":"wide","lens":{"focus_distance":3600,"aperture":48}},
    {"op":"set_audio","id":"film","audio":[{"id":"music","source":"bells","span":{"start":t(0),"duration":t(8500)}}]},
    {"op":"set_transition","id":"film","placement":"passengers","transition":{"from":"valley","duration":t(500)}},
    {"op":"replace","id":"summit","object":{"kind":"clip","source":"ridge","span":{"start":t(125),"duration":t(2500)}}}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  app.send(seek(4, 1))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.send(json!({"op":"orbit","yaw":-22.,"pitch":13.,"zoom":1.2}))?;
  app.send(json!({"op":"motion_point","scene":"crossing","layer":"cabin","uv":[0.41,0.52]}))?;
  let before = app.wait(path_ready)?;
  let docs = documents(&project)?;
  let source = |id: &str, at| -> Result<Value> {
    app.send(json!({"op":"select_source","id":id,"at":t(at)}))?;
    app.ready()
  };
  let raw = source("crossing", 3250)?;
  assert_eq!(raw["source_context"]["matches"], 1);
  assert!(raw["source_context"]["change"].is_null());
  app.send(json!({"op":"compare_base"}))?;
  let pair = app.wait(|v| {
    v["ready"] == true
      && v["sides"] == 2
      && v["changes"]["pending"] == false
      && v["source_context"]["target"]["changes"].is_number()
  })?;
  assert_eq!(pair["history_panel"], false);
  assert!(pair["revision_numbers"]["reference"].is_number());
  assert_eq!(
    pair["revision_numbers"]["reference"],
    pair["revision_numbers"]["working_base"]
  );
  assert_eq!(pair["sequence_at"], before["at"]);
  let context = &pair["source_context"];
  assert_eq!(context["change"], "unchanged");
  assert_eq!(context["target"]["placement"], "valley");
  assert_eq!(context["target"]["number"], 2);
  assert_eq!(context["target"]["shot"], "wide");
  assert_eq!(context["target"]["at"], json!(t(5750)));
  assert!(context["target"]["changes"].as_u64().unwrap() > 0);
  assert_eq!(app.click_control("timeline-return")?["at"], before["at"]);
  let direct = source("summit", 800)?;
  assert_eq!(direct["source_context"]["change"], "changed");
  let via = source("opening", 800)?;
  assert_eq!(via["source_context"]["change"], "input_changed");
  let cause = &via["source_context"]["difference"];
  assert_eq!(cause["at"]["object"], "summit");
  assert_eq!(cause["at"]["part"], "selection");
  // The replacement also drops the notes, moments, score and
  // suggested framing. Only the trim changes the authored shot.
  assert_eq!(cause["components"], 5);
  assert_eq!(via["source_context"]["target"]["changes"], 1);
  assert_eq!(cause, &direct["source_context"]["difference"]);
  let details = app.click_control("source-difference")?;
  assert_eq!(details["history_panel"], true);
  assert_eq!(details["changes"]["focus"], cause["at"]);
  for field in ["at", "sequence_at", "source", "sides", "token"] {
    assert_eq!(details[field], via[field]);
  }
  app.capture("input-change")?;
  app.send(json!({"op":"history_panel","open":false}))?;
  let motion = source("ride", 3250)?;
  assert_eq!(motion["source_context"]["target"]["layer"], "cabin");
  app.capture("from-driver")?;
  app.press_control("matching-shot")?;
  let back = app.wait(path_ready)?;
  assert!(back["source_context"].is_null());
  assert_eq!(back["sides"], 2);
  assert_eq!(back["at"], json!(t(5750)));
  assert_eq!(back["transition"]["inspecting"], "valley");
  assert_eq!(back["expanded_layer"], before["expanded_layer"]);
  assert_eq!(
    back["motion_trails"]["point"],
    before["motion_trails"]["point"]
  );
  assert_eq!(back["mode"], "scene");
  assert_eq!(back["observer"], before["observer"]);
  app.capture("in-shot")?;
  assert_eq!(documents(&project)?, docs);
  app.quit()
}

#[test]
fn show_choices_for_repeated_stills_and_ignore_disabled_or_other_films() -> Result<()> {
  let (_tmp, project, app) = fixture("source-choices", 1400, 803)?;
  let t = Time::millis;
  let initial = app.ready()?;
  let mut crossing = app.send(json!({"op":"object","id":"crossing"}))?["object"].clone();
  let layers = crossing["layers"].as_array_mut().unwrap();
  let mut hidden = layers
    .iter()
    .find(|layer| layer["id"] == "cabin")
    .unwrap()
    .clone();
  hidden["id"] = json!("hidden-car");
  hidden["visible"] = json!(false);
  layers.push(hidden);
  let edit = app.send(json!({"op":"apply","token":initial["token"],"edits":[
    {"op":"replace","id":"crossing","object":crossing},
    {"op":"create","id":"short","name":"Teaser","object":{
      "kind":"sequence","size":{"width":640,"height":360},"frame_duration":t(40),
      "shots":[{"id":"dawn","shot":"opening"},{"id":"last","shot":"detail"}]
    }}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let docs = documents(&project)?;
  let source = || -> Result<Value> {
    app.send(json!({"op":"select_source","id":"cabin"}))?;
    app.ready()
  };
  app.send(json!({"op":"select_sequence","id":"film"}))?;
  app.send(seek(4, 1))?;
  app.send(json!({"op":"inspector_panel","open":false}))?;
  let choices = source()?;
  let context = &choices["source_context"];
  assert_eq!(context["matches"], 2);
  assert!(context["target"].is_null());
  assert_eq!(choices["inspector"], false);
  app.capture("two-uses")?;
  app.click_control("matching-uses")?;
  let key = format!("occurrence-{}", context["first_match"]);
  let list = app.wait(|v| v["inspector_rows"]["links"][&key].is_array())?;
  assert_eq!(list["inspector"], true);
  assert_eq!(list["source"], "cabin");
  assert_eq!(list["sequence_at"], json!(t(4000)));
  app.capture("pick-a-use")?;
  let chosen = app.click_control(&key)?;
  assert_eq!(chosen["placement"], "valley");
  assert_eq!(chosen["at"], json!(t(4000)));
  assert_eq!(chosen["expanded_layer"], json!(["crossing", "cabin"]));
  app.send(json!({"op":"select_sequence","id":"short"}))?;
  app.send(seek(1, 1))?;
  let single = source()?;
  let target = &single["source_context"]["target"];
  assert_eq!(target["timing"], "middle");
  assert_eq!(target["at"], json!(t(4000)));
  assert_eq!(target["placement"], "last");
  let chosen = app.click_control("matching-shot")?;
  assert_eq!(chosen["at"], target["at"]);
  assert_eq!(chosen["sequence"], "short");
  assert_eq!(chosen["expanded_layer"], json!(["crossing", "cabin"]));
  assert_eq!(documents(&project)?, docs);
  app.quit()
}
