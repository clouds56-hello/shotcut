use super::*;
use review_core::Time;

#[path = "frame_inputs/artwork.rs"]
mod artwork;
#[path = "frame_inputs/changes.rs"]
mod changes;
#[path = "frame_inputs/layers.rs"]
mod layers;
#[path = "frame_inputs/outline.rs"]
mod outline;

fn rows(v: &Value) -> &[Value] {
  v["frame_inputs"]["rows"]
    .as_array()
    .expect("open frame inputs")
}

fn sample<'a>(v: &'a Value, id: &str) -> &'a Value {
  rows(v)
    .iter()
    .find(|r| r["id"] == id)
    .unwrap_or_else(|| panic!("missing {id} in {:?}", rows(v)))
}

fn key(app: &Hidden, key: &str) -> Result<Value> {
  app.send(json!({"op":"key_test","key":key}))?;
  app.ready()
}

#[test]
fn open_the_held_take_at_its_original_time_then_resume_the_filtered_library() -> Result<()> {
  let (_tmp, project, app) = fixture("frame-browser", 860, 560)?;
  let start = app.ready()?;
  let add =
    app.send(json!({"op":"apply","token":start["token"],"edits":shortlist::selections()}))?;
  app.wait(|v| v["token"] == add["token"])?;
  app.send(json!({"op":"scope","scope":"clips"}))?;
  app.send(seek(3, 4))?;
  app.ready()?;
  key(&app, "cmd-f")?;
  app.send(json!({"op":"text_test","text":"turn"}))?;
  key(&app, "enter")?;
  app.wait(|v| v["library_size"] == 204)?;
  app.click_control("filters")?;
  app.click_control("filter-quality")?;
  app.click_control("filter-quality-4")?;
  app.click_control("filters")?;
  app.send(json!({"op":"scroll_test","at":[80,230],"delta":-2750.}))?;
  let parked =
    app.wait(|v| v["library_start"].as_u64().is_some_and(|i| i > 25) && v["pending"] == 0)?;
  assert!(parked["frame_inputs"].is_null());
  let docs = documents(&project)?;
  let current = app.click_control("frame-inputs")?;
  assert_eq!(current["at"], parked["at"]);
  assert_eq!(current["presented"], parked["presented"]);
  let t = Time::millis;
  assert_eq!(rows(&current).len(), 4);
  for (i, (id, role, parent, at)) in [
    ("opening", "shot", None, 750),
    ("summit", "source", Some(0), 750),
    ("ridge", "source", Some(1), 1000),
    ("bells", "sound", None, 750),
  ]
  .into_iter()
  .enumerate()
  {
    let row = &rows(&current)[i];
    assert_eq!(row["id"], id);
    assert_eq!(row["role"], role);
    assert_eq!(row["parent"], json!(parent));
    assert_eq!(row["at"], json!(t(at)));
  }
  app.capture("opening")?;
  assert!(
    app
      .send(json!({"op":"inspect_frame_input","row":2,"id":"bells"}))
      .is_err()
  );
  assert!(
    app
      .send(json!({"op":"inspect_frame_input","row":2,"id":"ridge","at":t(500)}))
      .is_err()
  );
  let block = |blocked| app.send(json!({"op":"delay_video_test","blocked":blocked,"paused":true}));
  block(true)?;
  app.send(seek(4, 1))?;
  let held = app.view()?;
  assert_eq!(held["ready"], false);
  assert_eq!(held["frame_inputs"]["held"], true);
  assert_eq!(held["frame_inputs"]["at"], json!(t(750)));
  assert_eq!(rows(&held), rows(&current));
  app.readback("waiting")?;
  app.press_control("frame-input-2")?;
  block(false)?;
  let source = app.ready()?;
  assert_eq!(source["source"], "ridge");
  assert_eq!(source["at"], json!(t(1000)));
  assert_eq!(source["sequence_at"], json!(t(750)));
  assert_eq!(
    source["frame_inputs"]["back"],
    json!({"id":"film","at":t(750)})
  );
  app.capture("recording")?;
  let returned = app.click_control("frame-back")?;
  assert_eq!(returned["at"], parked["at"]);
  assert_eq!(rows(&returned), rows(&current));
  app.click_control("frame-input-1")?;
  assert_eq!(app.ready()?["source"], "summit");
  let original = app.click_control("frame-input-1")?;
  assert_eq!(original["source"], "ridge");
  assert_eq!(original["at"], json!(t(1000)));
  assert_eq!(
    original["frame_inputs"]["back"],
    json!({"id":"summit","at":t(750)})
  );
  assert_eq!(key(&app, "escape")?["source"], "summit");
  let cut = key(&app, "escape")?;
  assert!(cut["source"].is_null());
  assert_eq!(rows(&cut), rows(&current));
  let sound = app.click_control("frame-input-3")?;
  assert_eq!(sound["source"], "bells");
  assert_eq!(sound["at"], parked["at"]);
  assert_eq!(sample(&sound, "bells")["at"], parked["at"]);
  app.click_control("frame-back")?;
  app.click_control("frame-inputs")?;
  let back = app.wait(|v| v["library_first"] == parked["library_first"] && v["pending"] == 0)?;
  for field in [
    "frame_inputs",
    "library_query",
    "library_filter",
    "library_first",
    "library_start",
    "scope",
    "at",
    "token",
  ] {
    assert_eq!(back[field], parked[field], "{field}");
  }
  app.capture("return")?;
  assert_eq!(docs, documents(&project)?);
  app.quit()
}

#[test]
fn retain_both_local_times_of_one_recording_during_a_dissolve() -> Result<()> {
  let (_tmp, project, app) = fixture("frame-overlap", 1400, 890)?;
  let start = app.ready()?;
  let t = Time::millis;
  let size = json!({"width":1280,"height":720});
  let edits = json!([
    {"op":"create","id":"hold","name":"Hold the ridge","object":{
      "kind":"shot","source":"summit","size":size,"offset":t(200),"duration":t(1400),
      "time_map":[{"at":t(0),"input":t(0)},{"at":t(400),"input":t(600)},{"at":t(1400),"input":t(600)}]}},
    {"op":"create","id":"both","name":"The ridge twice","object":{"kind":"sequence","size":size,
      "frame_duration":t(40),"shots":[{"id":"left","shot":"hold"},{"id":"right","shot":"opening"}]}},
    {"op":"set_transition","id":"both","placement":"right","transition":{"from":"left","duration":t(600)}}
  ]);
  let update = app.send(json!({"op":"apply","token":start["token"],"edits":edits}))?;
  app.wait(|v| v["token"] == update["token"])?;
  let docs = documents(&project)?;
  app.send(json!({"op":"select_sequence","id":"both"}))?;
  app.send(seek(4, 5))?;
  app.send(json!({"op":"frame_inputs","open":true}))?;
  let first = app.ready()?;
  assert_eq!(rows(&first).len(), 3);
  assert_eq!(rows(&first)[0]["placement"], "left");
  app.send(json!({"op":"compare_shot_cameras"}))?;
  app.send(seek(11, 10))?;
  let overlap = app.ready()?;
  assert!(overlap["frame_inputs"]["changes"].is_null());
  assert!(overlap["revision_numbers"]["reference"].is_null());
  assert_eq!(rows(&overlap).len(), 6);
  for (i, p, clip, recording) in [(0, "left", 800, 1050), (3, "right", 300, 550)] {
    let r = rows(&overlap);
    assert_eq!(r[i]["placement"], p);
    assert_eq!(r[i + 1]["at"], json!(t(clip)));
    assert_eq!(r[i + 2]["id"], "ridge");
    assert_eq!(r[i + 2]["at"], json!(t(recording)));
    assert_eq!(r[i + 2]["parent"], i + 1);
  }
  app.capture("two-samples")?;
  app.send(json!({"op":"inspect_transition","placement":"left"}))?;
  assert_eq!(rows(&app.ready()?), rows(&overlap));
  key(&app, "b")?;
  for (i, at) in [(2, 1050), (5, 550)] {
    app.send(json!({"op":"inspect_frame_input","row":i,"id":"ridge","at":t(1100)}))?;
    let original = app.ready()?;
    assert_eq!(original["at"], json!(t(at)));
    let back = app.click_control("frame-back")?;
    assert_eq!(rows(&back), rows(&overlap));
    assert_eq!(back["transition"]["inspecting"], "left");
  }
  let canvas = key(&app, "2")?;
  assert_eq!(rows(&canvas).len(), 3);
  assert_eq!(rows(&canvas)[0]["placement"], "left");
  assert_eq!(sample(&canvas, "ridge")["at"], json!(t(1050)));
  app.send(json!({"op":"inspect_transition","placement":"right"}))?;
  let right = app.ready()?;
  assert_eq!(rows(&right)[0]["placement"], "right");
  assert_eq!(sample(&right, "ridge")["at"], json!(t(550)));
  let film = key(&app, "1")?;
  assert_eq!(rows(&film), rows(&overlap));
  app.send(json!({"op":"play"}))?;
  let single = app.wait(|v| {
    v["playing"] == true
      && v["frame_inputs"]["rows"]
        .as_array()
        .is_some_and(|r| r.len() == 3)
  })?;
  assert_eq!(rows(&single)[0]["placement"], "right");
  assert_eq!(single["frame_inputs"]["at"], single["shown_b_at"]);
  app.press_control("frame-input-2")?;
  let original = app.ready()?;
  assert_eq!(original["playing"], false);
  assert_eq!(original["source"], "ridge");
  let at: Time = serde_json::from_value(original["sequence_at"].clone())?;
  assert_eq!(original["at"], json!(at.minus(t(550))?));
  assert_eq!(docs, documents(&project)?);
  app.quit()
}

#[test]
fn follow_nested_film_and_motion_through_preview_visibility() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_composition(&project)?;
  let out = capture_directory("frame-layers")?;
  let app = Hidden::open(&dir, &project, 1280, 780, &out)?;
  let docs = documents(&project)?;
  let t = Time::millis;
  app.send(json!({"op":"inspect_input","id":"near-view","at":t(500)}))?;
  let open = app.click_control("frame-inputs")?;
  let check = |v: &Value| {
    let r = rows(v);
    for (i, id, ms) in [
      (0, "near-view", 500),
      (1, "detail", 750),
      (2, "crossing", 4250),
    ] {
      assert_eq!(r[i]["id"], id);
      assert_eq!(r[i]["at"], json!(t(ms)));
      assert_eq!(r[i]["parent"], json!(i.checked_sub(1)));
    }
    assert_eq!(sample(v, "ride")["role"], "motion");
    assert_eq!(sample(v, "ride")["at"], json!(t(4250)));
  };
  check(&open);
  let canvas = key(&app, "2")?;
  check(&canvas);
  let observer = key(&app, "3")?;
  check(&observer);
  assert!(sample(&observer, "cabin")["at"].is_null());
  app.capture("nested")?;
  app.send(json!({"op":"preview_layer","owner":"crossing","layer":"cabin","mode":"hidden"}))?;
  let hidden = app.ready()?;
  assert!(!rows(&hidden).iter().any(|r| r["id"] == "cabin"));
  check(&hidden);
  app.send(json!({"op":"scroll_test","at":[83,235],"delta":-43.}))?;
  let scrolled = app.wait(|v| {
    v["frame_inputs"]["offset"]
      .as_f64()
      .is_some_and(|offset| offset > 5.)
  })?;
  let scene = app.click_control("frame-input-2")?;
  assert_eq!(scene["source"], "crossing");
  assert_eq!(scene["at"], json!(t(4250)));
  assert_eq!(sample(&scene, "ride")["at"], json!(t(4250)));
  let motion = rows(&scene).iter().position(|r| r["id"] == "ride").unwrap();
  app.send(json!({"op":"inspect_frame_input","row":motion,"id":"ride"}))?;
  let curve = app.ready()?;
  assert_eq!(curve["source"], "ride");
  assert_eq!(curve["at"], json!(t(4250)));
  assert_eq!(rows(&curve).len(), 1);
  app.click_control("frame-back")?;
  let back = app.click_control("frame-back")?;
  assert_eq!(back["mode"], "scene");
  assert_eq!(
    back["frame_inputs"]["offset"],
    scrolled["frame_inputs"]["offset"]
  );
  assert_eq!(rows(&back), rows(&hidden));
  assert_eq!(docs, documents(&project)?);
  app.quit()
}
