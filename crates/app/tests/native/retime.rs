use super::*;
use review_core::Time;

fn follow(app: &Hidden, key: &str) -> Result<Value> {
  let view = app.wait(|v| v["inspector_rows"]["links"][key].is_array())?;
  app.send(json!({"op":"pointer_test","from":view["inspector_rows"]["links"][key]}))?;
  app.ready()
}

#[test]
fn follow_a_held_window_to_its_original_while_the_other_three_keep_playing() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_composition(&project)?;
  let out = capture_directory("retime")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let time = Time::millis;
  let docs = || -> Result<_> {
    Ok((
      fs::read(project.join("take.changes"))?,
      fs::read(project.join("first-light.review"))?,
    ))
  };
  app.send(seek(3, 1))?;
  let before = app.ready()?;
  assert_eq!(before["speed_rows"], 0);
  assert!(before["speed_scale_max"].is_null());
  assert_eq!(before["timeline_speed"], 1.);
  assert_eq!(before["timeline_holding"], false);
  let starting = app.capture("original")?;
  let edit = app.send(json!({"op":"apply","token":before["token"],"edits":[
    {"op":"set_time_map","id":"split","time_map":[
      {"at":time(0),"input":time(0)},{"at":time(2500),"input":time(2000)}
    ]},
    {"op":"set_time_map","id":"windows","layer":"ne","time_map":[
      {"at":time(0),"input":time(0)},{"at":time(625),"input":time(500),"speed":0.},
      {"at":time(1250),"input":time(500),"speed":0.},{"at":time(2500),"input":time(2500)}
    ]},
    {"op":"set_time_map","id":"wide","time_map":[
      {"at":time(0),"input":time(0),"speed":0.5},{"at":time(1250),"input":time(2000),"speed":0.},
      {"at":time(1750),"input":time(2000),"speed":0.},{"at":time(3500),"input":time(3500)}
    ]}
  ]}))?;
  app.wait(|v| v["token"] == edit["token"])?;
  let view = app.ready()?;
  assert_eq!(view["placement"], "panes");
  assert_eq!(view["at"], before["at"]);
  assert_eq!(view["duration"], before["duration"]);
  assert_eq!(view["input_timing"]["speed"], 0.8);
  assert_eq!(view["timeline_speed"], 0.8);
  let scale = view["speed_scale_max"].clone();
  assert!(scale.as_f64().unwrap() > 1.);
  assert_eq!(view["input_timing"]["input"], json!(time(800)));
  assert_eq!(view["speed_rows"], 2);
  let now = app.capture("retimed")?;
  ensure!(monitor_distance(&starting, &now) > 0.4);
  let files = docs()?;
  let held = app.send(json!({"op":"input_timing","id":"windows","layer":"ne","at":time(800)}))?;
  assert_eq!(held["holding"], true);
  assert_eq!(
    held["interval"],
    json!({"start":time(625),"duration":time(625)})
  );
  assert_eq!(held["input"], json!(time(500)));
  let hits = app.send(json!({"op":"locate_source","id":"near-view","at":time(500)}))?;
  assert_eq!(hits[0]["at"], json!(Time::new(89, 32)?));
  assert_eq!(hits[0]["layers"], json!(["ne"]));
  let picture = app.send(json!({"op":"frame","sequence":"film","at":time(3000)}))?;
  assert_eq!(picture["audio"][0]["input"]["at"], view["at"]);
  assert_eq!(
    picture["picture"]["content"]["layers"][1]["content"]["picture"]["at"],
    json!(time(750))
  );
  let scene = follow(&app, "input")?;
  assert_eq!(scene["source"], "windows");
  assert_eq!(scene["timeline_speed"], 0.8);
  assert!(scene["input_timing"].is_null());
  assert_eq!(scene["at"], json!(time(800)));
  app.send(json!({"op":"layer_details","scene":"windows","layer":"ne"}))?;
  app.capture("hold")?;
  // The portrait opens the whole scene. The camera opens the trimmed
  // picture. Both must resolve the same held sample on their own clock.
  let drawing = follow(&app, "selected-input")?;
  assert_eq!(drawing["source"], "crossing");
  assert_eq!(drawing["at"], json!(time(4250)));
  app.send(json!({"op":"source_back"}))?;
  assert_eq!(app.ready()?["at"], scene["at"]);
  let clip = follow(&app, "film-windows-ne")?;
  assert_eq!(clip["source"], "near-view");
  assert_eq!(clip["at"], json!(time(500)));
  app.capture("held-use")?;
  let lens = follow(&app, "clip-original")?;
  assert_eq!(lens["source"], "detail");
  assert_eq!(lens["timeline_speed"], 0.8);
  assert_eq!(lens["input_timing"]["speed"], 1.);
  assert_eq!(lens["at"], json!(time(750)));
  app.send(json!({"op":"source_back"}))?;
  let back = follow(&app, "first-use")?;
  assert_eq!(back["at"], view["at"]);
  assert_eq!(back["source"], Value::Null);
  assert_eq!(back["expanded_layer"], json!(["windows", "ne"]));
  app.capture("return")?;
  let entered = follow(&app, "prev-layer-key")?;
  assert_eq!(entered["at"], hits[0]["at"]);
  // The same placement owns both samples, but the incoming wipe
  // adds controls above the layer. The old layout must not consume
  // the request to keep the next key visible.
  let hold = |blocked| app.send(json!({"op":"delay_video_test","blocked":blocked,"paused":true}));
  hold(true)?;
  app.press_control("next-layer-key")?;
  app.readback("before-wipe")?;
  let pending = app.view()?;
  assert_eq!(pending["shown_at"], entered["at"]);
  assert_eq!(pending["inspected_picture"]["held"], true);
  hold(false)?;
  let released = app.ready()?;
  assert_eq!(released["at"], json!(Time::new(57, 16)?));
  assert_eq!(released["transition"]["inspecting"], "panes");
  app.wait(|v| v["inspector_rows"]["links"]["prev-layer-key"].is_array())?;
  app.capture("into-wipe")?;
  app.send(seek(3, 1))?;
  app.send(json!({"op":"compare","revision":before["base"]}))?;
  app.capture("pair")?;
  app.send(json!({"op":"play"}))?;
  let playing = app.wait(|v| v["playing"] == true && v["transition"]["to"] == "valley")?;
  assert_eq!(playing["sides"], 2);
  app.send(json!({"op":"pause"}))?;
  app.send(json!({"op":"key_test","key":"b"}))?;
  app.send(seek(5, 1))?;
  let paused = app.ready()?;
  assert_eq!(paused["input_timing"]["holding"], true);
  assert_eq!(paused["timeline_holding"], true);
  assert_eq!(paused["timeline_speed"], 0.);
  app.capture("ramp")?;
  let out_key = follow(&app, "next-key")?;
  assert_eq!(out_key["at"], json!(time(5250)));
  let in_key = follow(&app, "prev-key")?;
  assert_eq!(in_key["at"], json!(time(4750)));
  let start = app.click_control("timeline-speed-start")?;
  assert_eq!(start["at"], json!(time(3500)));
  assert_eq!(start["transition"]["inspecting"], "valley");
  let direct = app.click_control("timeline-speed-key")?;
  assert_eq!(direct["at"], in_key["at"]);
  assert_eq!(direct["timeline_holding"], true);
  let end = app.click_control("timeline-speed-end")?;
  assert_eq!(end["at"], json!(Time::new(167, 24)?));
  assert_eq!(end["transition"]["inspecting"], "valley");
  assert_eq!(end["playing"], false);
  app.capture("outgoing-key")?;
  assert!(docs()? == files);
  app.send(seek(3, 1))?;
  let undo = app.send(json!({"op":"undo","token":edit["token"]}))?;
  app.wait(|v| v["token"] == undo["token"])?;
  let reset = app.ready()?;
  assert_eq!(reset["speed_rows"], 0);
  assert!(reset["speed_scale_max"].is_null());
  assert_eq!(reset["timeline_speed"], 1.);
  let redo = app.send(json!({"op":"redo","token":undo["token"]}))?;
  app.wait(|v| v["token"] == redo["token"])?;
  let restored = app.ready()?;
  assert_eq!(restored["speed_rows"], 2);
  assert_eq!(restored["speed_scale_max"], scale);
  assert_eq!(restored["timeline_speed"], 0.8);
  let saved=app.send(json!({"op":"publish","token":redo["token"],"branch":"main","message":"Hold one car over the valley"}))?;
  app.wait(|v| v["token"] == saved["token"])?;
  app.quit()?;
  let small = Hidden::open(&dir, &project, 860, 580, &out)?;
  small.send(seek(5, 1))?;
  assert_eq!(small.ready()?["base"], saved["base"]);
  small.capture("compact")?;
  small.quit()
}

/// The first square remains stationary as the requested rate changes.
/// The source clock must not absorb a click on the parked sequence.
#[test]
fn inspect_dense_speed_keys_and_return_from_an_open_source() -> Result<()> {
  let (_tmp, project, app) = fixture("speed-keys", 1020, 690)?;
  let initial = app.ready()?;
  let t = Time::millis;
  let size = json!({"width":640,"height":360});
  let keys = [
    (0, 0),
    (1000, 1000),
    (1010, 1000),
    (1025, 1030),
    (2100, 2105),
    (8990, 8990),
    (9000, 9000),
  ]
  .map(|(local, input)| json!({"at":t(local),"input":t(input)}));
  let change = app.send(json!({"op":"apply","token":initial["token"],"edits":[
    {"op":"create","id":"selection","name":"Selection","object":{
      "kind":"clip","source":"sky","span":{"start":t(0),"duration":t(9000)}
    }},
    {"op":"create","id":"move","name":"Move","object":{
      "kind":"shot","source":"selection","size":size,"duration":t(9000),"time_map":keys
    }},
    {"op":"create","id":"timing","name":"Inspect beats","object":{
      "kind":"sequence","size":size,"frame_duration":t(20),
      "shots":[{"id":"pass","shot":"move"}]
    }}
  ]}))?;
  app.wait(|v| v["token"] == change["token"])?;
  let saved = documents(&project)?;
  app.send(json!({"op":"select_sequence","id":"timing"}))?;
  app.capture("overview")?;
  let point = |v: &Value| v["inspector_rows"]["links"]["timeline-speed-key"].clone();
  let target = point(&app.view()?);
  assert!(target.is_array());
  for (ms, rate, held) in [
    (1000, 0., true),
    (1010, 2., false),
    (1025, 1., false),
    (1000, 0., true),
  ] {
    app.send(json!({"op":"pointer_test","from":target}))?;
    let v = app.ready()?;
    assert_eq!(v["at"], json!(t(ms)));
    assert_eq!(v["timeline_speed"], rate);
    assert_eq!(v["timeline_holding"], held);
    assert_eq!(point(&v), target);
    assert_eq!(v["playing"], false);
  }
  let stepped = app.click_control("next-key")?;
  assert_eq!(stepped["at"], json!(t(1010)));
  app.send(json!({"op":"select_source","id":"selection","at":t(3800)}))?;
  assert_eq!(app.ready()?["source"], "selection");
  let returned = app.click_control("timeline-speed-key")?;
  assert!(returned["source"].is_null());
  assert_eq!(returned["at"], json!(t(1025)));
  app.send(json!({"op":"timeline","zoom":90.,"start":0.1085}))?;
  app.capture("spaced")?;
  let individual = app.click_control("timeline-speed-key")?;
  assert_eq!(individual["at"], json!(t(1000)));
  assert_eq!(individual["timeline_holding"], true);
  assert_eq!(individual["token"], change["token"]);
  app.send(json!({"op":"timeline","zoom":1.,"start":0.}))?;
  app.send(seek(21, 10))?;
  app.ready()?;
  for (key, ms) in [
    ("next-key", 8980),
    ("next-key", 8990),
    ("prev-key", 8980),
    ("prev-key", 2100),
  ] {
    assert_eq!(app.click_control(key)?["at"], json!(t(ms)));
  }
  assert_eq!(documents(&project)?, saved);
  app.quit()
}
