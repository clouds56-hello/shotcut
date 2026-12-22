use super::*;

fn key(app: &Hidden, key: &str) -> Result<Value> {
  app.send(json!({"op":"key_test","key":key}))?;
  app.ready()
}

#[test]
fn follow_a_proposal_then_film_a_copy_without_altering_the_source() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("framing")?;
  let docs = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  let before = docs()?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let start = app.ready()?;
  let select = json!({"op":"select_source","id":"summit"});
  app.send(select.clone())?;
  let selected = app.ready()?;
  assert_eq!(selected["clip_view"], "original");
  assert_eq!(selected["suggested_frame"]["source"], "ridge");
  assert_eq!(
    selected["suggested_frame"]["source_at"],
    json!({"ticks":1,"scale":4})
  );
  let sample = app.send(json!({"op":"camera_suggestion_at","id":"summit","at":selected["at"]}))?;
  for margins in ["source_margins_px", "guide_margins_px"] {
    assert!(sample[margins].is_object());
    assert_eq!(sample[margins], selected["suggested_frame"][margins]);
  }
  let original = app.capture("original")?;
  let gate = app.click_control("clip-gate")?;
  assert_eq!(gate["clip_view"], "gate");
  assert_eq!(gate["shown_zoom"], json!({"a":[],"b":[]}));
  assert_eq!(gate["at"], selected["at"]);
  let overlay = app.capture("gate")?;
  ensure!(monitor_distance(&original, &overlay) > 8.);
  let framed = app.click_control("clip-framed")?;
  assert_eq!(framed["clip_view"], "framed");
  let moved = app.capture("proposed")?;
  ensure!(monitor_distance(&original, &moved) > 16.);
  let pair = app.click_control("compare-framing")?;
  assert_eq!(pair["sides"], 2);
  assert_eq!(
    pair["reference"],
    json!({"kind":"clip_framing","clip":"summit"})
  );
  assert_eq!(pair["a_at"], pair["at"]);
  assert_eq!(pair["a_duration"], pair["duration"]);
  assert_eq!(pair["b_duration"], pair["duration"]);
  assert_ne!(pair["a_duration"], start["duration"]);
  assert!(app.send(json!({"op":"mode","mode":"scene"})).is_err());
  assert_eq!(app.ready()?["reference"], pair["reference"]);
  app.capture("pair")?;
  let middle = app.click_control("framing-key-1")?;
  assert_eq!(middle["at"], json!({"ticks":19,"scale":20}));
  assert_eq!(middle["a_at"], middle["at"]);
  assert_eq!(middle["suggested_frame"]["camera"]["zoom"], 1.46);
  assert_eq!(middle["shown_zoom"], json!({"a":[],"b":[1.46]}));
  app.capture("middle")?;
  assert_eq!(key(&app, "2")?["clip_view"], "gate");
  app.capture("gate-pair")?;
  assert_eq!(key(&app, "1")?["sides"], 1);
  assert_eq!(key(&app, "3")?["clip_view"], "framed");
  assert_eq!(key(&app, "b")?["sides"], 2);
  app.send(json!({"op":"inspect_input","id":"ridge","at":{"ticks":6,"scale":5}}))?;
  let raw = app.ready()?;
  assert!(raw["reference"].is_null() && raw["clip_view"].is_null());
  app.send(json!({"op":"source_back"}))?;
  let restored = app.ready()?;
  assert_eq!(restored["source"], "summit");
  assert_eq!(restored["at"], middle["at"]);
  assert_eq!(restored["clip_view"], "framed");
  assert_eq!(restored["reference"], pair["reference"]);
  app.send(json!({"op":"source_back"}))?;
  let back = app.ready()?;
  assert!(back["reference"].is_null());
  assert_eq!(back["at"], start["at"]);
  assert!(back["source"].is_null());
  ensure!(before == docs()?, "inspection wrote a document");

  app.send(select.clone())?;
  app.send(json!({"op":"play"}))?;
  let running = app.wait(|v| v["playing"] == true && v["at"] != selected["at"])?;
  app.send(json!({"op":"clip_view","mode":"gate"}))?;
  let viewing = app.wait(|v| v["clip_view"] == "gate" && v["ready"] == true)?;
  assert_eq!(running["clock_generation"], viewing["clock_generation"]);
  assert_eq!(viewing["playing"], true);
  app.send(json!({"op":"compare_framing"}))?;
  let active = app.wait(|v| v["sides"] == 2 && v["ready"] == true)?;
  assert_eq!(active["playing"], true);
  let edit = app.send(json!({"op":"apply","token":selected["token"],"edits":[
    {"op":"set_suggested_camera","id":"summit","suggestion":{"note":"Look beyond the right edge.",
      "keys":[{"at":{"ticks":0,"scale":1},"zoom":1.4,"center":[0.81,0.5],"roll":-6.}]}}
  ]}))?;
  let live = app.wait(|v| v["token"] == edit["token"] && v["ready"] == true)?;
  assert_eq!(active["clock_generation"], live["clock_generation"]);
  assert_eq!(live["playing"], true);
  assert_eq!(live["suggested_frame"]["outside"], true);
  assert!(
    live["suggested_frame"]["source_margins_px"]["right"]
      .as_f64()
      .unwrap()
      < 0.
  );
  assert!(live["suggested_frame"]["guide_margins_px"].is_null());
  assert_eq!(live["a_at"], live["at"]);
  assert_eq!(live["reference"], pair["reference"]);
  app.send(json!({"op":"pause"}))?;
  app.send(seek(0, 1))?;
  app.capture("edge")?;
  let remove=app.send(json!({"op":"apply","token":edit["token"],"edits":[{"op":"set_suggested_camera","id":"summit","suggestion":null}]}))?;
  let single = app.wait(|v| v["token"] == remove["token"] && v["ready"] == true)?;
  assert!(
    single["reference"].is_null()
      && single["suggested_frame"].is_null()
      && single["clip_view"].is_null()
  );
  assert_eq!(single["sides"], 1);
  ensure!(monitor_distance(&original, &app.capture("removed")?) < 0.5);
  let undo = app.send(json!({"op":"undo","token":remove["token"]}))?;
  app.wait(|v| v["token"] == undo["token"] && v["clip_view"] == "original")?;
  app.send(json!({"op":"clip_view","mode":"framed"}))?;
  app.send(json!({"op":"compare","revision":selected["base"]}))?;
  let revision = app.ready()?;
  assert_eq!(revision["sides"], 2);
  app.capture("revision")?;
  app.send(json!({"op":"compare","revision":null}))?;
  let again = app.send(json!({"op":"undo","token":undo["token"]}))?;
  app.wait(|v| v["token"] == again["token"] && v["clip_view"] == "framed")?;
  ensure!(monitor_distance(&moved, &app.capture("restored")?) < 0.5);
  app.send(json!({"op":"source_back"}))?;
  app.send(seek(0, 1))?;
  let clean = app.capture("film")?;
  let apply = app.send(json!({"op":"apply","token":again["token"],"edits":[
    {"op":"apply_suggested_camera","id":"opening","clip":"summit"},
    {"op":"set_suggested_camera","id":"summit","suggestion":null}
  ]}))?;
  app.wait(|v| v["token"] == apply["token"] && v["ready"] == true)?;
  let adopted = app.capture("copy")?;
  ensure!(monitor_distance(&clean, &adopted) > 13.);
  let undone = app.send(json!({"op":"undo","token":apply["token"]}))?;
  app.wait(|v| v["token"] == undone["token"] && v["ready"] == true)?;
  ensure!(monitor_distance(&clean, &app.capture("unchanged")?) < 0.5);
  assert!(docs()?.1 == before.1);
  app.quit()?;

  let small = Hidden::open(&dir, &project, 930, 630, &out)?;
  let current = docs()?;
  small.send(select)?;
  small.click_control("clip-gate")?;
  let comparing = small.click_control("compare-framing")?;
  assert_eq!(comparing["sides"], 2);
  small.capture("small")?;
  small.click_control("clip-view-original")?;
  small.capture("single")?;
  ensure!(docs()? == current);
  small.quit()
}

pub(super) fn repeated_camera() -> Value {
  let time = review_core::Time::millis;
  let range = json!({"start":time(0),"duration":time(6000)});
  let size = json!({"width":640,"height":360});
  // The square-ish artwork needs about 1.69× to cover a wide gate.
  // Keep the animated range above that floor, then test coverage alone.
  let keys = [0, 1000, 2000, 3000, 4000, 5000, 6000].map(|ms| {
    json!({
      "at":time(ms),"value":1.7+ms as f64/10000.,"easing":"monotone"
    })
  });
  json!([
    {"op":"create","id":"still","name":"Still","object":{"kind":"clip","source":"cabin","span":range}},
    {"op":"create","id":"reframe","name":"Reframe","object":{"kind":"shot","source":"still","size":size,
      "duration":time(4000),"offset":time(1000),"camera":{"keep_covered":true},
      "motion":{"kind":"input","animation":{"duration":time(6000),"channels":[{"property":"zoom","keys":keys}]}},
      "time_map":[
        {"at":time(0),"input":time(0)},{"at":time(1000),"input":time(2000)},
        {"at":time(2000),"input":time(2000)},{"at":time(4000),"input":time(4000)}
      ]}},
    {"op":"create","id":"twice","name":"Two passes","object":{"kind":"sequence","size":size,
      "frame_duration":time(40),"shots":[{"id":"out","shot":"reframe"},{"id":"back","shot":"reframe",
      "transition":{"from":"out","duration":time(500)}}]}}
  ])
}

#[test]
fn review_camera_keys_on_both_sides_of_a_join_without_editing() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("camera-keys")?;
  let work = review_store::WorkingCopy::open(project.join("take.changes"))?;
  let time = review_core::Time::millis;
  let edits = repeated_camera();
  let status = work
    .apply(
      work.status()?.token,
      review_store::Actor::Agent,
      &serde_json::from_value::<Vec<_>>(edits)?,
    )?
    .status;
  let saved = documents(&project)?;
  let app = Hidden::open(&dir, &project, 1430, 920, &out)?;
  app.send(json!({"op":"select_sequence","id":"twice"}))?;
  let initial = app.ready()?;
  assert_eq!(initial["camera_keys"], 10);
  assert_eq!(initial["timeline_speed"], 2.);
  assert_eq!(initial["speed_scale_max"], 2.);
  let zoom = |v: &Value| v["camera_zoom"].as_f64().expect("timeline camera zoom");
  assert!((zoom(&initial) - 1.8).abs() < 1e-8);
  let range = initial["camera_zoom_range"].clone();
  assert!((range[0].as_f64().unwrap() - 1.8).abs() < 1e-8);
  assert!((range[1].as_f64().unwrap() - 2.2).abs() < 1e-8);
  let cues = app.send(json!({"op":"camera_keys","id":"reframe"}))?;
  assert_eq!(cues[1]["at"], json!(time(500)));
  assert_eq!(cues[2]["authored_at"], json!(time(3000)));
  app.capture("opening")?;
  let controls = &app.view()?["inspector_rows"]["links"];
  let row = controls["timeline-camera"][1].as_f64().unwrap();
  let low = controls["timeline-camera-key"][1].as_f64().unwrap();
  assert!(low > row + 2., "a key below the midpoint should sit lower");
  let v = app.click_control("timeline-camera-key")?;
  assert_eq!(v["at"], json!(time(500)));
  assert!((zoom(&v) - 1.9).abs() < 1e-8);
  let v = app.click_control("next-camera-key")?;
  assert_eq!(v["at"], json!(time(1000)));
  assert!((zoom(&v) - 2.0).abs() < 1e-8);
  assert_eq!(v["timeline_holding"], true);
  assert_eq!(v["timeline_speed"], 0.);
  app.send(seek(3, 2))?;
  assert_eq!(zoom(&app.ready()?), zoom(&v));
  // Six full output slots inside one hold. Each picture should have
  // an amber input clock and a separate mint camera symbol next to it.
  app.send(json!({"op":"timeline","zoom":31.25,"start":1.4/7.5}))?;
  let held = app.capture("frame-clock")?;
  let v = app.view()?;
  let track = &v["inspector_rows"]["links"]["timeline-shots"];
  let middle = track[0].as_f64().context("shot lane center")?;
  let y = track[1].as_f64().context("shot lane height")?.round() as u32;
  let step = (f64::from(held.width()) - middle - 15.) / 3.;
  for slot in [-2.5, -1.5, -0.5, 0.5, 1.5, 2.5] {
    let center = (middle + slot * step).round() as u32;
    let mut clock = 0;
    let mut lens = 0;
    for pixel in image::imageops::crop_imm(&held, center + 6, y - 3, 82, 30)
      .to_image()
      .pixels()
    {
      let [r, g, b] = pixel.0.map(i16::from);
      clock += usize::from(r > 170 && r > g + 30 && g > b + 24);
      lens += usize::from(g > 145 && g > r + 54 && b > r + 40);
    }
    ensure!(
      clock > 20 && lens > 4,
      "missing frame details in slot {slot}: {clock}, {lens}"
    );
  }
  assert_eq!(v["at"], json!(time(1500)));
  app.send(json!({"op":"timeline","zoom":1.,"start":0.}))?;
  let v = app.click_control("next-camera-key")?;
  assert_eq!(v["at"], json!(time(3000)));
  let v = app.click_control("next-camera-key")?;
  assert_eq!(v["at"], json!(time(3960)));
  assert_eq!(v["placement"], "back");
  assert_eq!(v["transition"]["inspecting"], "out");
  // An exclusive key navigates to the last playable frame.
  assert!((zoom(&v) - 2.196).abs() < 1e-8);
  assert_eq!(v["timeline_speed"], 1.);
  app.send(json!({"op":"timeline","zoom":31.25,"start":3.8/7.5}))?;
  app.capture("frame-join")?;
  app.send(json!({"op":"timeline","zoom":1.,"start":0.}))?;
  app.send(json!({"op":"inspect_transition","placement":"back"}))?;
  let incoming = app.ready()?;
  assert_eq!(incoming["at"], v["at"]);
  assert!((zoom(&incoming) - 1.892).abs() < 1e-8);
  assert_eq!(incoming["timeline_speed"], 2.);
  app.send(json!({"op":"inspect_transition","placement":"out"}))?;
  app.ready()?;
  let previous = app.click_control("prev-camera-key")?;
  assert_eq!(previous["at"], json!(time(3000)));
  app.send(seek(9, 2))?;
  app.ready()?;
  let back = app.click_control("next-camera-key")?;
  assert_eq!(back["at"], json!(time(6500)));
  assert_eq!(back["placement"], "back");
  app.send(json!({"op":"timeline","zoom":4.0,"start":0.75}))?;
  app.capture("zoom")?;
  assert_eq!(app.view()?["camera_zoom_range"], range);
  // Only 1× sections remain visible. Keep the common 2× scale.
  assert_eq!(app.view()?["speed_scale_max"], 2.);
  assert_eq!(app.view()?["token"], json!(status.token));
  assert_eq!(documents(&project)?, saved);
  let edit = app.send(json!({"op":"apply","token":status.token,
    "edits":[{"op":"set_motion","id":"reframe","motion":null}]}))?;
  app.wait(|v| v["token"] == edit["token"] && v["camera_keys"] == 0)?;
  let reset = app.ready()?;
  assert_eq!(reset["at"], json!(time(6500)));
  let covered = (640. / 400.) / (360. / 380.);
  assert!((zoom(&reset) - covered).abs() < 1e-8);
  assert_eq!(
    reset["camera_zoom_range"],
    json!([zoom(&reset), zoom(&reset)])
  );
  assert!(reset["inspector_rows"]["links"]["timeline-camera"].is_array());
  assert!(reset["inspector_rows"]["links"]["timeline-camera-key"].is_null());
  app.capture("coverage")?;
  app.send(json!({"op":"apply","token":edit["token"],
    "edits":[{"op":"set_camera","id":"reframe","camera":{"zoom":1.7}}]}))?;
  let fixed = app.wait(|v| v["camera_zoom"] == 1.7)?;
  assert_eq!(fixed["camera_keys"], 0);
  assert_eq!(fixed["camera_zoom_range"], json!([1.7, 1.7]));
  assert_eq!(app.ready()?["at"], json!(time(6500)));
  app.quit()
}

/// In a join, both cameras must sample their own input clocks. Only the
/// reference image borrows a proposal. Other shots stay visible in sync.
#[test]
fn compare_shot_cameras_through_a_hold_and_both_sides_of_a_join() -> Result<()> {
  let (_tmp, project, app) = fixture("shot-camera-pair", 1400, 890)?;
  let start = app.ready()?;
  let t = review_core::Time::millis;
  let size = json!({"width":1280,"height":720});
  let edits = json!([
    {"op":"create","id":"hold","name":"Stay with the peak","object":{"kind":"shot","source":"summit",
      "size":size,"offset":t(200),"duration":t(1400),
      "time_map":[{"at":t(0),"input":t(0)},{"at":t(400),"input":t(600)},{"at":t(1400),"input":t(600)}]}},
    {"op":"create","id":"pair","name":"Two framings","object":{"kind":"sequence","size":size,
      "frame_duration":t(40),"shots":[{"id":"out","shot":"hold"},{"id":"in","shot":"opening"},{"id":"other","shot":"wide"}]}},
    {"op":"set_transition","id":"pair","placement":"in","transition":{"from":"out","duration":t(600)}},
    {"op":"set_transition","id":"pair","placement":"other","transition":{"from":"in","duration":t(400)}}
  ]);
  let edited = app.send(json!({"op":"apply","token":start["token"],"edits":edits}))?;
  app.wait(|v| v["token"] == edited["token"])?;
  let snapshot = documents(&project)?;
  let select = |id: &str| app.send(json!({"op":"select_sequence","id":id}));
  let goto = |at| -> Result<Value> {
    app.send(json!({"op":"seek","at":t(at)}))?;
    app.ready()
  };
  select("pair")?;
  let single = goto(400)?;
  assert_eq!(single["suggested_shots"], 2);
  assert!(single["shown_shot_cameras"].is_null());
  let paired = app.click_control("compare-shot-cameras")?;
  assert_eq!(paired["reference"]["kind"], "shot_cameras");
  assert_eq!(paired["sides"], 2);
  assert_eq!(paired["at"], single["at"]);
  assert_eq!(paired["shown_a_at"], paired["shown_b_at"]);
  assert_eq!(paired["reference_strip"], 0);
  assert!(
    app
      .send(json!({"op":"compare_by","mode":"timeline"}))
      .is_err()
  );
  let held = goto(800)?;
  assert_eq!(held["shown_shot_cameras"].as_array().unwrap().len(), 1);
  assert_eq!(held["shown_shot_cameras"][0]["placement"], "out");
  assert_eq!(held["shown_zoom"]["a"].as_array().unwrap().len(), 1);
  assert_eq!(held["shown_zoom"]["b"].as_array().unwrap().len(), 1);
  let join = goto(1100)?;
  app.capture("both")?;
  let samples = join["shown_shot_cameras"].as_array().unwrap();
  assert_eq!(samples.len(), 2);
  for (index, placement, shot, local, clip) in [
    (0, "out", "hold", 1100, 800),
    (1, "in", "opening", 300, 300),
  ] {
    let r = &samples[index];
    assert_eq!(r["placement"], placement);
    let query = app.send(json!({"op":"shot_framing_at","id":shot,"at":t(local)}))?;
    assert_eq!(r["framing"], query);
    assert_eq!(r["framing"]["suggested"]["at"], json!(t(clip)));
    let actual = app.send(json!({"op":"picture","shot":shot,"at":t(local)}))?;
    assert_eq!(r["framing"]["authored"], actual["camera"]);
    assert_eq!(join["shown_zoom"]["b"][index], actual["camera"]["zoom"]);
    assert_eq!(
      join["shown_zoom"]["a"][index],
      r["framing"]["suggested"]["camera"]["zoom"]
    );
  }
  app.send(json!({"op":"guides","visible":true}))?;
  assert_eq!(app.ready()?["shown_guide"]["placement"], "in");
  app.send(json!({"op":"inspect_transition","placement":"out"}))?;
  let inspected = app.ready()?;
  assert_eq!(inspected["shown_guide"]["placement"], "out");
  assert_eq!(inspected["presented"], join["presented"]);
  assert_eq!(inspected["shown_guide"]["at"], json!(t(1100)));
  assert_eq!(inspected["shown_shot_cameras"], join["shown_shot_cameras"]);
  assert_eq!(inspected["shown_zoom"], join["shown_zoom"]);
  let painted = app.capture_layout("inspected-lenses")?;
  assert_eq!(painted["shown_zoom"], inspected["shown_zoom"]);
  for key in ["monitor-zoom-a", "monitor-zoom-b"] {
    assert!(painted["inspector_rows"]["links"][key].is_array());
  }
  app.send(json!({"op":"delay_video_test","blocked":true,"paused":true}))?;
  app.send(json!({"op":"seek","at":t(3100)}))?;
  let late = app.view()?;
  assert_eq!(late["ready"], false);
  assert_eq!(late["shown_guide"], inspected["shown_guide"]);
  assert_eq!(late["shown_shot_cameras"], inspected["shown_shot_cameras"]);
  assert_eq!(late["shown_zoom"], join["shown_zoom"]);
  app.send(json!({"op":"delay_video_test","blocked":false,"paused":true}))?;
  let partial = app.ready()?;
  assert_eq!(partial["shown_shot_cameras"][0]["placement"], "in");
  assert!(partial["shown_shot_cameras"][1]["framing"].is_null());
  assert_eq!(partial["shown_zoom"]["a"][1], partial["shown_zoom"]["b"][1]);
  app.capture("one")?;
  assert!(partial["shown_guide"].is_null());
  let other = goto(3600)?;
  assert_eq!(other["shown_a_at"], other["shown_b_at"]);
  assert_eq!(other["shown_shot_cameras"][0]["placement"], "other");
  assert!(other["shown_shot_cameras"][0]["framing"].is_null());
  app.capture("neither")?;
  select("film")?;
  let first = goto(600)?;
  assert_eq!(first["reference"]["kind"], "shot_cameras");
  assert_eq!(first["suggested_shots"], 1);
  app.send(json!({"op":"select_source","id":"opening","at":t(475)}))?;
  let source = app.ready()?;
  assert_eq!(source["reference"]["kind"], "shot_cameras");
  assert!(source["shown_shot_cameras"][0]["placement"].is_null());
  assert_eq!(
    source["shown_shot_cameras"][0]["framing"]["suggested"]["at"],
    json!(t(475))
  );
  app.send(json!({"op":"mode","mode":"canvas"}))?;
  let canvas = app.ready()?;
  assert!(canvas["reference"].is_null() && canvas["shown_shot_cameras"].is_null());
  assert_eq!(canvas["at"], source["at"]);
  assert!(app.send(json!({"op":"compare_shot_cameras"})).is_err());
  app.send(json!({"op":"source_back"}))?;
  let returned = app.ready()?;
  assert_eq!(returned["at"], first["at"]);
  assert_eq!(documents(&project)?, snapshot);
  app.quit()
}

#[test]
fn refresh_a_suggestion_in_the_visible_pair_without_changing_the_shot() -> Result<()> {
  let (_tmp, project, app) = fixture("shot-camera-live", 860, 560)?;
  let t = review_core::Time::millis;
  app.ready()?;
  app.send(seek(3, 4))?;
  let before = app.ready()?;
  let pair = app.click_control("compare-shot-cameras")?;
  let sample = |v: &Value| v["shown_shot_cameras"][0]["framing"].clone();
  let original = sample(&pair);
  let marked = key(&app, "g")?;
  assert!(marked["shown_guide"].is_object());
  key(&app, "g")?;
  app.wait(|v| {
    v["inspector_rows"]["links"]["guide-reading"].is_array()
      && v["inspector_rows"]["links"]["compare-shot-cameras"].is_array()
  })?;
  let previous = app.capture("opening")?;
  let change = |token: &Value, suggestion: Value| -> Result<Value> {
    let reply = app.send(json!({"op":"apply","token":token,"edits":[
      {"op":"set_suggested_camera","id":"summit","suggestion":suggestion}
    ]}))?;
    app.wait(|v| v["token"] == reply["token"])?;
    app.ready()
  };
  let updated = change(
    &before["token"],
    json!({
      "gate":{"width":640,"height":1280},"keys":[{"at":t(0),"center":[0.72,0.6],"zoom":2.3}]
    }),
  )?;
  assert_eq!(updated["at"], before["at"]);
  assert_eq!(sample(&updated)["authored"], original["authored"]);
  assert_eq!(
    sample(&updated)["suggested"]["gate"],
    original["suggested"]["gate"]
  );
  assert_eq!(sample(&updated)["suggested"]["camera"]["zoom"], 2.3);
  let after = app.capture("update")?;
  let pixels = |im: &image::RgbImage, x| image::imageops::crop_imm(im, x, 160, 160, 74).to_image();
  assert!(pixels(&previous, 220) != pixels(&after, 220));
  assert!(pixels(&previous, 445) == pixels(&after, 445));
  let removed = change(&updated["token"], Value::Null)?;
  assert!(removed["reference"].is_null() && removed["shown_shot_cameras"].is_null());
  assert_eq!(removed["sides"], 1);
  assert_eq!(removed["at"], before["at"]);
  assert!(app.send(json!({"op":"compare_shot_cameras"})).is_err());
  let undo = app.send(json!({"op":"undo","token":removed["token"]}))?;
  app.wait(|v| v["token"] == undo["token"])?;
  let snapshot = documents(&project)?;
  app.send(json!({"op":"compare_shot_cameras"}))?;
  let resumed = app.ready()?;
  assert_eq!(sample(&resumed), sample(&updated));
  app.click_control("compare-shot-cameras")?;
  app.send(json!({"op":"compare_base"}))?;
  app.wait(|v| v["sides"] == 2 && v["ready"] == true)?;
  assert!(app.send(json!({"op":"compare_shot_cameras"})).is_err());
  assert_eq!(app.ready()?["reference"]["kind"], "base");
  assert_eq!(documents(&project)?, snapshot);
  app.quit()
}

#[test]
fn visit_both_guide_peaks_at_one_output_time_and_refresh_after_an_edit() -> Result<()> {
  let (_tmp, project, app) = fixture("guide-peaks", 1400, 890)?;
  let start = app.ready()?;
  let t = review_core::Time::millis;
  let size = json!({"width":1280,"height":720});
  let keys = json!([{"at":t(0),"zoom":1.,"center":[0.5,0.5]}]);
  let edits = json!([
    {"op":"create","id":"left","name":"Arriving","object":{"kind":"shot","source":"summit","size":size,
      "duration":t(1400),"camera":{"zoom":2.}}},
    {"op":"create","id":"right","name":"Leaving","object":{"kind":"shot","source":"summit","size":size,
      "offset":t(800),"duration":t(900),"camera":{"zoom":2.}}},
    {"op":"create","id":"pair","name":"One peak per shot","object":{"kind":"sequence","size":size,
      "frame_duration":t(40),"shots":[{"id":"first","shot":"left"},{"id":"second","shot":"right",
      "transition":{"from":"first","duration":t(600)}}]}},
    {"op":"set_suggested_camera","id":"summit","suggestion":{"keys":keys,
      "note":"The narrow guide crosses the left side during the dissolve.",
      "guides":[{"at":t(600),"bounds":[0.4,0.4,0.6,0.6]},{"at":t(840),"bounds":[0.1,0.4,0.6,0.6]},
      {"at":t(1120),"bounds":[0.4,0.4,0.6,0.6]},{"at":t(1260),"bounds":null}]}}
  ]);
  let edited = app.send(json!({"op":"apply","token":start["token"],"edits":edits}))?;
  app.wait(|v| v["token"] == edited["token"])?;
  let snapshot = documents(&project)?;
  let ready = |id: &str| {
    app.wait(|v| {
      v["ready"] == true
        && v["framing_review"]["state"] == "ready"
        && v["framing_review"]["id"] == id
    })
  };
  let step = |forward| app.send(json!({"op":"step_framing_range","forward":forward}));
  let select = |id: &str| app.send(json!({"op":"select_sequence","id":id}));
  select("pair")?;
  app.send(seek(0, 1))?;
  assert!(step(true).is_err());
  app.send(json!({"op":"compare_shot_cameras"}))?;
  let reviewed = ready("pair")?;
  let d = &reviewed["framing_review"];
  let query = app.send(json!({"op":"framing_ranges","id":"pair"}))?;
  for field in ["measured", "pictures", "frames"] {
    assert_eq!(d[field], query[field]);
  }
  assert_eq!(d["ranges"], 2);
  assert_eq!(d["next"], query["ranges"][0]);
  assert!(d["previous"].is_null() && d["current"].is_null());
  assert!(step(false).is_err());
  app.capture("before")?;
  let order = app.click_control("order-b")?;
  for i in 0..2 {
    let outside = &order["shot_order"]["rows"][i]["outside"];
    assert_eq!(outside["count"], 1);
    assert_eq!(outside["peak"], query["ranges"][i]);
  }
  let outgoing = app.click_control("order-peak-0")?;
  let incoming = app.click_control("order-peak-1")?;
  assert_eq!(outgoing["at"], json!(t(840)));
  assert_eq!(incoming["at"], outgoing["at"]);
  assert_eq!(outgoing["transition"]["inspecting"], "first");
  assert_eq!(incoming["transition"]["inspecting"], "second");
  assert_eq!(outgoing["shown_zoom"], incoming["shown_zoom"]);
  assert_eq!(incoming["framing_review"]["current"], 2);
  app.capture("ordered")?;
  app.send(seek(0, 1))?;
  app.ready()?;
  let first = app.click_control("next-guide-range")?;
  assert_eq!(first["at"], json!(t(840)));
  assert_eq!(first["transition"]["inspecting"], "first");
  assert_eq!(first["framing_review"]["current"], 1);
  assert_eq!(first["framing_review"]["next"], query["ranges"][1]);
  app.wait(|v| v["inspector_rows"]["links"]["guide-reading"].is_array())?;
  app.capture("first")?;
  let second = app.click_control("next-guide-range")?;
  assert_eq!(second["at"], first["at"]);
  assert_eq!(second["transition"]["inspecting"], "second");
  assert_eq!(second["framing_review"]["current"], 2);
  assert_eq!(second["shown_shot_cameras"], first["shown_shot_cameras"]);
  app.capture("second")?;
  assert!(step(true).is_err());
  let back = app.click_control("prev-guide-range")?;
  assert_eq!(back["transition"]["inspecting"], "first");
  assert!(step(false).is_err());
  app.send(json!({"op":"select_source","id":"left","at":t(0)}))?;
  let left = ready("left")?;
  assert_eq!(left["framing_review"]["ranges"], 1);
  assert!(left["shot_order"]["rows"][0]["outside"].is_null());
  assert!(
    app
      .send(json!({"op":"visit_framing_peak","sequence":"pair","placement":"first"}))
      .is_err()
  );
  assert!(left["framing_review"]["next"]["placement"].is_null());
  step(true)?;
  let moved = app.ready()?;
  assert_eq!(moved["at"], json!(review_core::Time::new(5, 6)?));
  assert_eq!(moved["framing_review"]["current"], 1);
  app.capture("source")?;
  app.send(json!({"op":"source_back"}))?;
  ready("pair")?;
  select("film")?;
  select("pair")?;
  let return_to_cut = ready("pair")?;
  assert_eq!(return_to_cut["framing_review"]["ranges"], 2);
  assert_eq!(snapshot, documents(&project)?);
  let cleared = app.send(json!({"op":"apply","token":edited["token"],"edits":[
    {"op":"set_suggested_camera","id":"summit","suggestion":{"keys":keys}}
  ]}))?;
  app.wait(|v| v["token"] == cleared["token"])?;
  let empty = ready("pair")?;
  assert_eq!(empty["framing_review"]["measured"], 0);
  assert!(empty["shot_order"]["rows"][0]["outside"].is_null());
  assert!(
    app
      .send(json!({"op":"visit_framing_peak","sequence":"pair","placement":"first"}))
      .is_err()
  );
  assert_eq!(app.view()?["at"], empty["at"]);
  assert_eq!(empty["framing_review"]["ranges"], 0);
  assert!(step(true).is_err() && step(false).is_err());
  app.capture("empty")?;
  let undo = app.send(json!({"op":"undo","token":cleared["token"]}))?;
  app.wait(|v| v["token"] == undo["token"])?;
  let restored = ready("pair")?;
  assert_eq!(restored["framing_review"]["ranges"], 2);
  assert_eq!(
    restored["shot_order"]["rows"][0]["outside"]["peak"],
    query["ranges"][0]
  );
  app.send(json!({"op":"compare","revision":null}))?;
  assert!(app.ready()?["framing_review"].is_null());
  assert!(step(true).is_err());
  app.quit()
}

#[test]
fn compare_the_same_recorded_line_inside_a_letterboxed_gate() -> Result<()> {
  let (_tmp, project, app) = fixture("guide-gate", 1400, 803)?;
  let start = app.ready()?;
  let t = review_core::Time::millis;
  let edits = json!([
    {"op":"set_suggested_camera","id":"summit","suggestion":{
      "keys":[{"at":t(0),"center":[0.5,0.5],"zoom":1.18,"roll":-6.}],
      "guides":[{"at":t(0),"bounds":[0.53,0.25,0.5301,0.7]},{"at":t(800),"bounds":null},
        {"at":t(1200),"bounds":[0.3,0.41,0.65,0.68]}]}},
    {"op":"create","id":"portrait","name":"Vertical","object":{"kind":"shot","source":"summit",
      "size":{"width":360,"height":640},"duration":t(1800),"camera":{"zoom":1.1,"roll":8.}}},
    {"op":"create","id":"letterbox","name":"Portrait on film","object":{"kind":"sequence",
      "size":{"width":1280,"height":720},"frame_duration":t(40),"shots":[{"id":"only","shot":"portrait"}]}}
  ]);
  let result = app.send(json!({"op":"apply","token":start["token"],"edits":edits}))?;
  app.wait(|v| v["token"] == result["token"])?;
  let saved = documents(&project)?;
  app.send(json!({"op":"select_sequence","id":"letterbox"}))?;
  app.send(json!({"op":"guides","visible":false}))?;
  app.send(seek(1, 5))?;
  app.ready()?;
  app.send(json!({"op":"compare_shot_cameras"}))?;
  let open = app.ready()?;
  assert_eq!(open["guides"], false);
  assert!(open["shown_guide"].is_null());
  let clean = app.capture("clean")?;
  let show = app.click_control("guides")?;
  assert_eq!(show["guides"], true);
  assert_eq!(show["presented"], open["presented"]);
  assert_eq!(show["shown_guide"]["placement"], "only");
  for side in ["a", "b"] {
    let extent = &show["shown_guide"][side]["extent"];
    assert!((0.31..0.32).contains(&extent[0].as_f64().unwrap()));
    assert_eq!(extent[1], 1.);
  }
  assert_ne!(
    show["shown_guide"]["a"]["corners"],
    show["shown_guide"]["b"]["corners"]
  );
  let guided = app.capture("recorded")?;
  let pane = |im: &image::RgbImage| image::imageops::crop_imm(im, 265, 164, 840, 290).to_image();
  for center in [473u32, 899] {
    let mut changed = 0;
    for y in 164..454 {
      for x in center - 200..=center + 200 {
        if guided.get_pixel(x, y) != clean.get_pixel(x, y) {
          ensure!(
            x.abs_diff(center) <= 68,
            "guide spilled past the portrait gate at {x}"
          );
          changed += 1;
        }
      }
    }
    ensure!(changed > 30, "no line at {center}");
  }
  let hide = key(&app, "g")?;
  assert_eq!(hide["guides"], false);
  assert!(hide["shown_guide"].is_null());
  ensure!(pane(&clean) == pane(&app.capture("hidden")?));
  app.send(json!({"op":"guides","visible":true}))?;
  app.send(json!({"op":"delay_video_test","blocked":true,"paused":true}))?;
  app.send(seek(9, 10))?;
  let held = app.view()?;
  assert_eq!(held["ready"], false);
  assert_eq!(held["shown_guide"], show["shown_guide"]);
  ensure!(pane(&guided) == pane(&app.readback("held")?));
  app.send(json!({"op":"delay_video_test","blocked":false,"paused":true}))?;
  let missing = app.ready()?;
  assert_eq!(missing["guides"], true);
  assert!(missing["shown_guide"].is_null());
  let gap = app.capture("missing")?;
  key(&app, "g")?;
  ensure!(pane(&gap) == pane(&app.capture("no-measure")?));
  app.send(seek(7, 5))?;
  key(&app, "g")?;
  assert!(app.ready()?["shown_guide"].is_object());
  app.capture("wide")?;
  let canvas = key(&app, "2")?;
  assert!(canvas["reference"].is_null() && canvas["shown_guide"].is_null());
  assert_eq!(canvas["guides"], false);
  key(&app, "g")?;
  key(&app, "1")?;
  app.send(json!({"op":"compare_shot_cameras"}))?;
  assert_eq!(app.ready()?["guides"], false);
  let closed = key(&app, "b")?;
  assert_eq!(closed["guides"], true);
  assert_eq!(saved, documents(&project)?);
  app.quit()
}

/// A hollow diamond must stay under the pointer while its successive
/// members visit different zoom factors and sub-frame times.
#[test]
fn cycle_grouped_zoom_keys_without_moving_the_pointer() -> Result<()> {
  let (_tmp, project, app) = fixture("camera-group", 1020, 690)?;
  let initial = app.ready()?;
  let t = review_core::Time::millis;
  let size = json!({"width":640,"height":360});
  let keys = [
    (0, 1.1),
    (1000, 1.15),
    (1010, 1.85),
    (1025, 1.34),
    (2800, 1.53),
    (9000, 1.22),
  ]
  .map(|(ms, value)| json!({"at":t(ms),"value":value}));
  let change=app.send(json!({"op":"apply","token":initial["token"],"edits":[
    {"op":"create","id":"moves","name":"Several turns","object":{
      "kind":"shot","source":"sky","size":size,"duration":t(9000),
      "motion":{"kind":"inline","animation":{"duration":t(9000),"channels":[{"property":"zoom","keys":keys}]}}
    }},
    {"op":"create","id":"tight","name":"Tight keys","object":{
      "kind":"sequence","size":size,"frame_duration":t(20),
      "shots":[{"id":"turn","shot":"moves"}]
    }}
  ]}))?;
  app.wait(|v| v["token"] == change["token"])?;
  let saved = documents(&project)?;
  app.send(json!({"op":"select_sequence","id":"tight"}))?;
  app.capture("overview")?;
  let link = |v: &Value| v["inspector_rows"]["links"]["timeline-camera-key"].clone();
  let point = link(&app.view()?);
  assert!(point.is_array());
  for (ms, value) in [(1000, 1.15), (1010, 1.85), (1025, 1.34), (1000, 1.15)] {
    app.send(json!({"op":"pointer_test","from":point}))?;
    let v = app.ready()?;
    assert_eq!(v["at"], json!(t(ms)));
    assert_eq!(v["camera_zoom"], value);
    assert_eq!(link(&v), point);
  }
  app.send(json!({"op":"timeline","zoom":90.,"start":0.1085}))?;
  app.capture("spaced")?;
  assert_ne!(link(&app.view()?), point);
  assert_eq!(app.click_control("next-camera-key")?["at"], json!(t(1010)));
  assert_eq!(documents(&project)?, saved);
  app.quit()
}
