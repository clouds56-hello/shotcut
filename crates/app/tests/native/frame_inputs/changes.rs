use super::*;

fn index(v: &Value, id: &str) -> usize {
  rows(v)
    .iter()
    .position(|r| r["id"] == id)
    .unwrap_or_else(|| panic!("missing {id}"))
}

fn change<'a>(v: &'a Value, id: &str) -> Option<&'a Value> {
  let i = index(v, id);
  v["frame_inputs"]["changes"]
    .as_array()
    .unwrap()
    .iter()
    .find(|c| c["row"] == i)
}

fn inspect(app: &Hidden, v: &Value, id: &str) -> Result<()> {
  let first = change(v, id).unwrap();
  let key = format!("frame-change-{}", first["row"]);
  let inside = app.click_control(&key)?;
  assert_eq!(inside["history_panel"], true);
  assert_eq!(inside["changes"]["focus"], first["at"]);
  for same in [
    "at",
    "sequence_at",
    "token",
    "source",
    "sides",
    "expanded_layer",
    "frame_inputs",
  ] {
    assert_eq!(inside[same], v[same], "{same}");
  }
  app.send(json!({"op":"history_panel","open":false}))?;
  app.ready()?;
  Ok(())
}

#[test]
fn follow_a_layer_and_an_input_without_leaving_the_displayed_frame() -> Result<()> {
  let (_tmp, project, app) = outline::setup("frame-changes", 1400, 803)?;
  let start = app.ready()?;
  let edit = app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"set_layer_name","id":"windows","layer":"ne","name":"Near passengers"},
    {"op":"set_opacity","id":"windows","layer":"ne","opacity":0.45},
    {"op":"set_lens","id":"wide","lens":{"focus_distance":3600,"aperture":42}},
    {"op":"rename","id":"caption-cue","name":"Crossfade title"},
    {"op":"set_text","id":"stamp","text":"West ridge"}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  app.send(seek(34, 10))?;
  app.send(json!({"op":"layer_details","scene":"windows","layer":"ne"}))?;
  let single = app.click_control("frame-inputs")?;
  assert!(single["frame_inputs"]["changes"].is_null());
  let docs = documents(&project)?;
  app.send(json!({"op":"compare_base"}))?;
  let pair = app.wait(|v| v["ready"] == true && v["frame_inputs"]["changes"].is_array())?;
  let local = change(&pair, "near-view").unwrap();
  assert_eq!(local["components"], 2);
  assert_eq!(local["level"], "layer");
  assert_eq!(local["at"]["object"], "windows");
  assert_eq!(local["at"]["item"], "ne");
  assert_eq!(local["at"]["part"], "opacity");
  assert_eq!(change(&pair, "windows").unwrap()["level"], "source");
  assert_eq!(change(&pair, "split").unwrap()["level"], "input");
  let indirect = change(&pair, "wide-view").unwrap();
  assert_eq!(indirect["level"], "input");
  assert_eq!(indirect["at"], json!({"object":"wide","part":"lens"}));
  assert!(change(&pair, "wide").is_none());
  assert!(change(&pair, "sign-view").is_none());
  assert!(change(&pair, "plate").is_none());
  assert_eq!(change(&pair, "stamp").unwrap()["at"]["part"], "title_text");
  let cues = rows(&pair)
    .iter()
    .enumerate()
    .filter(|(_, r)| r["id"] == "caption-cue")
    .collect::<Vec<_>>();
  assert_eq!(cues.len(), 2);
  for (i, r) in cues {
    assert_eq!(r["role"], "motion");
    assert!(
      pair["frame_inputs"]["changes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|link| link["row"] == i && link["level"] == "source" && link["at"]["part"] == "name")
    );
  }
  app.capture("differences")?;
  inspect(&app, &pair, "near-view")?;
  inspect(&app, &pair, "wide-view")?;
  let open = app.click_control(&format!("frame-fold-{}", indirect["row"]))?;
  let direct = change(&open, "wide").unwrap();
  assert_eq!(direct["level"], "source");
  assert_eq!(direct["at"], indirect["at"]);
  assert!(change(&open, "crossing").is_none());
  inspect(&app, &open, "wide")?;
  let source = app.click_control(&format!("frame-input-{}", local["row"]))?;
  assert_eq!(source["source"], "near-view");
  assert_eq!(source["source_context"]["change"], "unchanged");
  assert_eq!(source["frame_inputs"]["changes"], json!([]));
  let back = app.click_control("frame-back")?;
  assert_eq!(back["frame_inputs"], open["frame_inputs"]);
  assert_eq!(docs, documents(&project)?);
  let undo = app.send(json!({"op":"undo","token":edit["token"]}))?;
  let updated = app.wait(|v| {
    v["token"] == undo["token"]
      && v["ready"] == true
      && v["changes"]["pending"] == false
      && v["frame_inputs"]["changes"].is_array()
  })?;
  assert_eq!(updated["frame_inputs"]["changes"], json!([]));
  assert_eq!(updated["sides"], 2);
  app.quit()
}

#[test]
fn distinguish_two_uses_of_one_shot_from_their_shared_sound() -> Result<()> {
  let (_tmp, project, app) = fixture("frame-placements", 860, 560)?;
  let t = Time::millis;
  let start = app.ready()?;
  let create = app.send(json!({"op":"apply","token":start["token"],"edits":[
   {"op":"create","id":"twice","name":"Ridge twice","object":{
     "kind":"sequence","size":{"width":1280,"height":720},"frame_duration":t(40),
     "shots":[{"id":"left","shot":"opening"},{"id":"right","shot":"opening"}],
     "audio":[{"id":"bed","source":"bells","span":{"start":t(0),"duration":t(4000)}}]}}
  ]}))?;
  let saved = app.send(
    json!({"op":"publish","token":create["token"],"branch":"main","message":"Reuse the opening"}),
  )?;
  let edited=app.send(json!({"op":"apply","token":saved["token"],"edits":[
    {"op":"set_mix","id":"twice","placement":"bed","low_cut_hz":175},
    {"op":"set_transition","id":"twice","placement":"right","transition":{"from":"left","duration":t(800)}}
 ]}))?;
  app.wait(|v| v["token"] == edited["token"])?;
  let docs = documents(&project)?;
  app.send(json!({"op":"select_sequence","id":"twice"}))?;
  app.send(seek(2, 1))?;
  app.send(json!({"op":"frame_inputs","open":true}))?;
  app.send(json!({"op":"compare_base"}))?;
  let pair = app.wait(|v| v["ready"] == true && v["frame_inputs"]["changes"].is_array())?;
  let marks = pair["frame_inputs"]["changes"].as_array().unwrap();
  assert_eq!(marks.len(), 2);
  assert_eq!(rows(&pair)[0]["placement"], "left");
  assert_eq!(marks[0]["level"], "placement");
  assert_eq!(
    marks[0]["at"],
    json!({"object":"twice","item":"right","part":"transition"})
  );
  let right = marks[0]["row"].as_u64().unwrap() as usize;
  assert_eq!(rows(&pair)[right]["id"], rows(&pair)[0]["id"]);
  assert_eq!(rows(&pair)[right]["placement"], "right");
  assert_eq!(marks[1]["level"], "sound");
  assert_eq!(
    marks[1]["at"],
    json!({"object":"twice","item":"bed","part":"low_cut"})
  );
  app.capture("repeated")?;
  app.press_control(&format!("frame-change-{right}"))?;
  let details = app.ready()?;
  assert_eq!(details["changes"]["focus"], marks[0]["at"]);
  assert_eq!(details["at"], pair["at"]);
  app.send(json!({"op":"history_panel","open":false}))?;
  app.send(json!({"op":"scroll_test","at":[76,177],"delta":-450.}))?;
  let audio = app.wait(|v| v["frame_inputs"]["offset"].as_f64().is_some_and(|y| y > 0.))?;
  inspect(&app, &audio, "bells")?;
  app.send(json!({"op":"compare","revision":null}))?;
  let ended = app.ready()?;
  assert!(ended["frame_inputs"]["changes"].is_null());
  assert_eq!(ended["token"], edited["token"]);
  assert_eq!(documents(&project)?, docs);
  app.quit()
}
