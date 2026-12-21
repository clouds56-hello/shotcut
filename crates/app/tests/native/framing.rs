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
  assert!(restored["reference"].is_null());
  app.send(json!({"op":"source_back"}))?;
  let back = app.ready()?;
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
  let range = json!({"start":time(0),"duration":time(6000)});
  let size = json!({"width":640,"height":360});
  let keys = [0, 1000, 2000, 3000, 4000, 5000, 6000].map(|ms| {
    json!({
      "at":time(ms),"value":1.1+ms as f64/10000.,"easing":"monotone"
    })
  });
  let edits = json!([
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
  ]);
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
  let cues = app.send(json!({"op":"camera_keys","id":"reframe"}))?;
  assert_eq!(cues[1]["at"], json!(time(500)));
  assert_eq!(cues[2]["authored_at"], json!(time(3000)));
  app.capture("opening")?;
  let v = app.click_control("timeline-camera-key")?;
  assert_eq!(v["at"], json!(time(500)));
  let v = app.click_control("next-camera-key")?;
  assert_eq!(v["at"], json!(time(1000)));
  let v = app.click_control("next-camera-key")?;
  assert_eq!(v["at"], json!(time(3000)));
  let v = app.click_control("next-camera-key")?;
  assert_eq!(v["at"], json!(time(3960)));
  assert_eq!(v["placement"], "back");
  assert_eq!(v["transition"]["inspecting"], "out");
  let previous = app.click_control("prev-camera-key")?;
  assert_eq!(previous["at"], json!(time(3000)));
  app.send(seek(9, 2))?;
  app.ready()?;
  let back = app.click_control("next-camera-key")?;
  assert_eq!(back["at"], json!(time(6500)));
  assert_eq!(back["placement"], "back");
  app.send(json!({"op":"timeline","zoom":4.0,"start":0.75}))?;
  app.capture("zoom")?;
  assert_eq!(app.view()?["token"], json!(status.token));
  assert_eq!(documents(&project)?, saved);
  let edit = app.send(json!({"op":"apply","token":status.token,
    "edits":[{"op":"set_motion","id":"reframe","motion":null}]}))?;
  app.wait(|v| v["token"] == edit["token"] && v["camera_keys"] == 0)?;
  assert_eq!(app.ready()?["at"], json!(time(6500)));
  app.quit()
}
