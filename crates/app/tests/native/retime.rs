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
  let clip = follow(&app, "selected-input")?;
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
  let released = follow(&app, "next-layer-key")?;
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
