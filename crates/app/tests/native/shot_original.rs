//! A and B share presentation slots. A is an unprocessed recording
//! with a different source clock. B retains the complete working cut.
use super::*;
use review_core::Time;

fn pane(image: &image::RgbImage, a: bool) -> image::RgbImage {
  image::imageops::crop_imm(image, if a { 278 } else { 704 }, 190, 390, 235).to_image()
}

fn key(app: &Hidden, key: &str) -> Result<Value> {
  app.send(json!({"op":"key_test","key":key}))?;
  app.ready()
}

#[test]
fn match_the_original_and_the_full_edit_across_a_live_camera_and_grade_change() -> Result<()> {
  let (_tmp, project, app) = fixture("shot-original", 1400, 890)?;
  let t = Time::millis;
  let start = app.ready()?;
  let size = json!({"width":1280,"height":720});
  // A second sequence provides an independent, ungraded view of the
  // same recording. The next placement makes lens comparison available.
  let result=app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"create","id":"clean","name":"No crop","object":{"kind":"shot","source":"ridge",
      "duration":t(1500),"size":size}},
    {"op":"create","id":"control","name":"Reference roll","object":{"kind":"sequence","size":size,
      "frame_duration":t(40),"shots":[{"id":"neutral","shot":"clean"},{"id":"proposed","shot":"opening"}]}},
    {"op":"set_camera","id":"opening","camera":{"zoom":1.7,"x":24.,"roll":-6.}},
    {"op":"insert_post","id":"film","index":0,"effect":{"kind":"grade","id":"print","grade":{"exposure":-1.}}}
  ]}))?;
  app.wait(|v| v["token"] == result["token"])?;
  app.send(json!({"op":"select_sequence","id":"control"}))?;
  app.send(seek(1, 1))?;
  app.send(json!({"op":"compare_shot_cameras"}))?;
  let reference = pane(&app.capture("source-control")?, true);
  key(&app, "b")?;
  app.send(json!({"op":"select_sequence","id":"film"}))?;
  app.send(seek(3, 4))?;
  app.send(json!({"op":"compare_shot_cameras"}))?;
  let edited = pane(&app.capture("edit-control")?, false);
  assert!(reference != edited);
  let single = key(&app, "b")?;
  assert_eq!(single["can_compare_shot_original"], true);
  let before = documents(&project)?;
  let v = app.click_control("compare-shot-original")?;
  assert_eq!(v["reference"]["kind"], "shot_original");
  assert_eq!(v["sides"], 2);
  assert_eq!(v["at"], single["at"]);
  assert_eq!(v["guides"], false);
  assert!(v["audition"].is_null() && v["shown_shot_cameras"].is_null());
  assert_eq!(v["reference_strip"], 0);
  let src = &v["shown_original"];
  assert_eq!(src["source"], "ridge");
  assert_eq!(src["source_at"], json!(t(1000)));
  assert_eq!(src["clip"], "summit");
  assert_eq!(src["clip_at"], json!(t(750)));
  assert_eq!(src["at"], json!(t(750)));
  assert_eq!(src["camera"]["roll"], -6.);
  assert!(src["outline"]["corners"].is_array());
  let pair = app.capture("pair")?;
  assert!(pane(&pair, true) == reference);
  assert!(pane(&pair, false) == edited);
  let guided = key(&app, "g")?;
  assert_eq!(guided["guides"], true);
  assert_eq!(guided["presented"], v["presented"]);
  let gate = app.capture("gate")?;
  assert!(pane(&gate, true) != reference);
  assert!(pane(&gate, false) == edited);
  key(&app, "g")?;
  assert!(pane(&app.capture("clean")?, true) == reference);
  assert_eq!(documents(&project)?, before);

  // A live edit must update the actual lens, not detach a version on A.
  let update = app.send(json!({"op":"apply","token":v["token"],"edits":[
    {"op":"set_camera","id":"opening","camera":{"zoom":1.25,"roll":4.}},
    {"op":"set_grade","id":"film","pass":"print","grade":{"exposure":0.5}}
  ]}))?;
  let changed = app.wait(|r| r["token"] == update["token"] && r["ready"] == true)?;
  assert_eq!(changed["shown_original"]["source_at"], src["source_at"]);
  assert_eq!(changed["shown_original"]["camera"]["zoom"], 1.25);
  assert_eq!(changed["shown_zoom"], json!({"a":[],"b":[1.25]}));
  assert_ne!(changed["shown_original"]["outline"], src["outline"]);
  let after = app.capture("revised")?;
  assert!(pane(&after, true) == reference);
  assert!(pane(&after, false) != edited);
  let saved = documents(&project)?;
  app.send(json!({"op":"color_panel","open":true,"focus":{"owner":"film","pass":"print"}}))?;
  app.ready()?;
  let scopes = app.click_control("scopes")?;
  for side in ["a", "b"] {
    assert!(scopes["color_scopes"][side]["samples"].as_u64().unwrap() > 0);
  }
  let done = key(&app, "b")?;
  assert!(done["shown_original"].is_null());
  assert_eq!(done["sides"], 1);
  assert_eq!(documents(&project)?, saved);
  app.quit()
}

#[test]
fn keep_the_source_of_the_displayed_transition_and_show_gaps_for_composites() -> Result<()> {
  let (_tmp, project, app) = fixture("original-overlap", 860, 560)?;
  let t = Time::millis;
  let start = app.ready()?;
  let size = json!({"width":1280,"height":720});
  let update=app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"create","id":"hold","name":"Hold","object":{"kind":"shot","source":"summit","offset":t(200),"size":size,"duration":t(1400),
      "time_map":[{"at":t(0),"input":t(0)},{"at":t(400),"input":t(600)},{"at":t(1400),"input":t(600)}]}},
    {"op":"create","id":"still","name":"Morning","object":{"kind":"shot","source":"sky","size":size,"duration":t(1200)}},
    {"op":"create","id":"mix","name":"Mixed shots","object":{"kind":"sequence","size":size,"frame_duration":t(40),
      "shots":[{"id":"out","shot":"hold"},{"id":"in","shot":"opening"},{"id":"scene","shot":"wide"},{"id":"photo","shot":"still"}]}},
    {"op":"set_transition","id":"mix","placement":"in","transition":{"from":"out","duration":t(600)}}
  ]}))?;
  app.wait(|v| v["token"] == update["token"])?;
  let saved = documents(&project)?;
  app.send(json!({"op":"select_sequence","id":"mix"}))?;
  app.send(seek(4, 5))?;
  app.send(json!({"op":"frame_inputs","open":true}))?;
  app.ready()?;
  let first = app.click_control("frame-original")?;
  assert_eq!(first["shown_original"]["placement"], "out");
  assert_eq!(first["a_placement"], "out");
  assert_eq!(first["shown_original"]["source_at"], json!(t(1050)));
  assert_eq!(first["shown_original"]["clip_at"], json!(t(800)));
  app.send(seek(11, 10))?;
  let incoming = app.ready()?;
  assert_eq!(incoming["shown_original"]["placement"], "in");
  assert_eq!(incoming["shown_original"]["source_at"], json!(t(550)));
  app.capture("incoming")?;
  app.send(json!({"op":"delay_video_test","blocked":true,"paused":true}))?;
  app.send(json!({"op":"inspect_transition","placement":"out"}))?;
  let waiting = app.view()?;
  assert_eq!(waiting["ready"], false);
  assert_eq!(waiting["a_placement"], "out");
  assert_eq!(waiting["shown_original"], incoming["shown_original"]);
  app.send(json!({"op":"delay_video_test","blocked":false,"paused":true}))?;
  let outgoing = app.ready()?;
  assert_eq!(outgoing["at"], incoming["at"]);
  assert_eq!(outgoing["frame_inputs"], incoming["frame_inputs"]);
  assert_eq!(outgoing["shown_original"]["placement"], "out");
  assert_eq!(outgoing["shown_original"]["source_at"], json!(t(1050)));
  assert_eq!(outgoing["shown_original"]["at"], json!(t(1100)));
  app.capture("outgoing")?;
  app.send(json!({"op":"delay_video_test","blocked":true,"paused":true}))?;
  app.send(seek(4, 1))?;
  let late = app.view()?;
  assert_eq!(late["ready"], false);
  assert_eq!(late["shown_original"], outgoing["shown_original"]);
  assert_eq!(late["frame_inputs"]["held"], true);
  app.send(json!({"op":"delay_video_test","blocked":false,"paused":true}))?;
  let gap = app.ready()?;
  assert_eq!(gap["shot"], "wide");
  assert_eq!(gap["a_gap"], "no_original");
  assert!(gap["a_placement"].is_null());
  assert_eq!(gap["sides"], 2);
  assert!(gap["shown_original"].is_null() && gap["shown_a_at"].is_null());
  assert!(gap["shown_b_at"].is_object());
  app.capture("gap")?;
  app.send(seek(7, 1))?;
  let photo = app.ready()?;
  assert_eq!(photo["shown_original"]["source"], "sky");
  assert!(photo["shown_original"]["clip"].is_null());
  assert!(photo["shown_original"]["source_at"].is_null());
  app.capture("still")?;
  let single = app.click_control("frame-original")?;
  assert!(single["reference"].is_null());
  app.send(json!({"op":"select_source","id":"opening","at":t(475)}))?;
  app.ready()?;
  app.send(json!({"op":"compare_shot_original"}))?;
  let isolated = app.ready()?;
  assert_eq!(isolated["shown_original"]["source_at"], json!(t(725)));
  assert!(isolated["shown_original"]["placement"].is_null());
  app.capture("shot")?;
  app.send(json!({"op":"mode","mode":"canvas"}))?;
  let canvas = app.ready()?;
  assert!(canvas["reference"].is_null());
  assert_eq!(canvas["at"], isolated["at"]);
  assert!(app.send(json!({"op":"compare_shot_original"})).is_err());
  app.send(json!({"op":"select_source","id":"wide"}))?;
  app.send(json!({"op":"mode","mode":"camera"}))?;
  assert_eq!(app.ready()?["can_compare_shot_original"], false);
  assert!(app.send(json!({"op":"compare_shot_original"})).is_err());
  assert_eq!(documents(&project)?, saved);
  app.quit()
}

#[test]
fn return_through_the_clip_and_original_to_the_paired_timeline() -> Result<()> {
  let (_tmp, project, app) = fixture("camera-return", 1100, 760)?;
  let saved = documents(&project)?;
  app.ready()?;
  app.send(seek(3, 4))?;
  app.send(json!({"op":"frame_inputs","open":true}))?;
  app.send(json!({"op":"compare_shot_original"}))?;
  let paired = key(&app, "g")?;
  assert_eq!(paired["guides"], true);
  let single = app.click_control("frame-input-1")?;
  assert_eq!(single["source"], "summit");
  assert!(single["reference"].is_null());
  app.send(json!({"op":"compare_framing"}))?;
  let clip = key(&app, "2")?;
  assert_eq!(clip["clip_view"], "gate");
  assert_eq!(clip["reference"]["kind"], "clip_framing");
  let raw = app.click_control("frame-input-1")?;
  assert_eq!(raw["source"], "ridge");
  assert_eq!(raw["at"], json!(Time::seconds(1)));
  assert!(raw["reference"].is_null());
  app.send(seek(3, 2))?;
  let parent = app.click_control("frame-back")?;
  for field in ["at", "source", "reference", "clip_view", "suggested_frame"] {
    assert_eq!(parent[field], clip[field], "{field}");
  }
  let returned = app.click_control("frame-back")?;
  for field in [
    "at",
    "sequence",
    "placement",
    "reference",
    "shown_original",
    "guides",
    "token",
  ] {
    assert_eq!(paired[field], returned[field], "{field}");
  }
  app.capture("back")?;

  // The original pair still works inside the shot. Closing it deliberately
  // there must not reopen it at the previous stop.
  let direct = app.click_control("frame-input-0")?;
  assert_eq!(direct["source"], "opening");
  assert_eq!(direct["reference"], paired["reference"]);
  key(&app, "b")?;
  let closed = app.click_control("frame-back")?;
  assert!(closed["reference"].is_null());

  app.send(json!({"op":"compare_shot_cameras"}))?;
  let proposed = key(&app, "g")?;
  app.click_control("frame-input-2")?;
  let back = key(&app, "escape")?;
  assert_eq!(back["reference"], proposed["reference"]);
  assert_eq!(back["shown_shot_cameras"], proposed["shown_shot_cameras"]);
  assert_eq!(back["guides"], true);
  assert_eq!(documents(&project)?, saved);
  app.quit()
}

#[test]
fn revalidate_a_return_after_an_edit_and_respect_explicit_navigation() -> Result<()> {
  let (_tmp, project, app) = fixture("camera-return-live", 1100, 760)?;
  let start = app.ready()?;
  app.send(seek(3, 4))?;
  let open = || -> Result<Value> {
    app.send(json!({"op":"compare_shot_original"}))?;
    let paired = app.ready()?;
    app.send(json!({"op":"inspect_input","id":"ridge","at":{"ticks":1,"scale":1}}))?;
    assert!(app.ready()?["reference"].is_null());
    Ok(paired)
  };
  let prior = open()?;
  let result = app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"set_camera","id":"opening","camera":{"zoom":1.75,"roll":2.}}]}))?;
  app.wait(|v| v["token"] == result["token"])?;
  app.send(json!({"op":"source_back"}))?;
  let live = app.ready()?;
  assert_eq!(live["shown_original"]["camera"]["zoom"], 1.75);
  assert_ne!(
    live["shown_original"]["outline"],
    prior["shown_original"]["outline"]
  );
  key(&app, "b")?;
  let saved = documents(&project)?;

  open()?;
  app.send(json!({"op":"select_source","id":"sky"}))?;
  app.send(json!({"op":"source_back"}))?;
  assert!(app.ready()?["reference"].is_null());
  open()?;
  app.send(json!({"op":"compare_base"}))?;
  let history = app.wait(|v| v["reference"]["kind"] == "base" && v["ready"] == true)?;
  app.send(json!({"op":"source_back"}))?;
  let back = app.ready()?;
  assert_eq!(back["reference"], history["reference"]);
  key(&app, "b")?;
  assert_eq!(documents(&project)?, saved);

  app.send(json!({"op":"compare_shot_cameras"}))?;
  app.send(json!({"op":"inspect_input","id":"ridge","at":{"ticks":1,"scale":1}}))?;
  app.ready()?;
  let removed = app.send(json!({"op":"apply","token":result["token"],"edits":[
    {"op":"set_suggested_camera","id":"summit","suggestion":null}]}))?;
  app.wait(|v| v["token"] == removed["token"])?;
  app.send(json!({"op":"source_back"}))?;
  let stale = app.ready()?;
  assert_eq!(stale["suggested_shots"], 0);
  assert!(stale["reference"].is_null());
  app.quit()
}
