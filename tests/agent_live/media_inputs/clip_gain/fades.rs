use super::*;

fn fade_here(id: &str, edge: &str) -> Value {
  json!({"op":"shot","action":"fade_to_playhead","shot_id":id,"edge":edge})
}

#[test]
#[ignore = "uses a hidden native project with audio"]
fn clip_fades_follow_output_time_retimes_and_history_on_repeated_sources() {
  let (_folder, root, mut v) = setup();
  v.change(json!({"op":"music","action":"set","solo":false,"enabled":false}));
  let before = v.timeline();
  assert_eq!(before["shots"][0]["timeline_end_ms"], 320);
  for bad in [
    json!({"fade_in_ms":-1}),
    json!({"fade_out_ms":0.5}),
    json!({"fade_in_ms":321}),
    json!({"fade_in_ms":250,"fade_out_ms":80}),
    json!({"fade_in_ms":u64::MAX,"fade_out_ms":1}),
  ] {
    v.reject(patch("first-shot-id", bad));
  }
  v.reject(fade_here("cutaway", "in"));
  let mut req = fade_here("first-shot-id", "in");
  req["if_timeline"] = before["timeline_id"].clone();
  req["dry_run"] = json!(true);
  let mut result = v.call(req.clone());
  assert_eq!(result["state"]["revision"], v.state["revision"]);
  assert_eq!(result["data"]["applied"], false);
  let dry = result["data"].take();
  assert_eq!(v.timeline(), before);
  req["dry_run"] = json!(false);
  let applied = v.change(req.clone());
  assert_eq!(applied["effects_id"], dry["effects_id"]);
  assert_eq!(dry["prior_timeline_id"], before["timeline_id"]);
  assert_ne!(dry["timeline_id"], before["timeline_id"]);
  assert_eq!(applied["timeline_id"], dry["timeline_id"]);
  assert_eq!(applied["timeline_id"], v.timeline()["timeline_id"]);
  v.reject(req);
  v.change(patch("first-shot-id", json!({"fade_out_ms":180})));
  let faded = v.timeline();
  assert_eq!(faded["shots"][0]["audio"]["fade_in_ms"], 120);
  assert_eq!(faded["shots"][0]["audio_fades"]["fade_out_ms"], 180);
  assert_eq!(faded["shots"][2], before["shots"][2]);
  for (t, level) in [(0, 0.), (60, 0.5), (120, 1.), (230, 0.5)] {
    let audio = sample(&v, t)["first"]["audio"].take();
    assert_eq!(audio["fade_gain"], level);
    assert_eq!(audio["mix_gain"], level);
    assert_eq!(audio["stereo_mix_gain"], json!([level, level]));
  }
  v.change(json!({"op":"speed","action":"set_curve","shot_id":"first-shot-id","speed":{"rate":2}}));
  let short = v.timeline();
  let first = &short["shots"][0];
  assert_eq!(first["audio"], faded["shots"][0]["audio"]);
  assert_eq!(
    first["audio_fades"],
    json!({"start_ms":0,"end_ms":160,"fade_in_ms":64,"fade_out_ms":96})
  );
  assert_eq!(sample(&v, 32)["first"]["audio"]["mix_gain"], 0.5);
  v.change(patch("first-shot-id", json!({"balance":50})));
  assert_eq!(
    sample(&v, 32)["first"]["audio"]["stereo_mix_gain"],
    json!([0.25, 0.5])
  );
  v.change(json!({"op":"undo"}));
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), faded);
  v.change(json!({"op":"transition","action":"set","from":"first-shot-id","to":"cutaway","kind":"dissolve","duration_ms":100}));
  v.change(patch("cutaway", json!({"fade_in_ms":200})));
  let blend = sample(&v, 270);
  assert_eq!(blend["first"]["audio"]["mix_gain"], 0.5 * 50. / 180.);
  assert_eq!(blend["second"]["audio"]["mix_gain"], 0.125);
  let edited = v.timeline();
  v.change(json!({"op":"project","action":"open","sequence_id":"second","background":true}));
  let mut request = patch("first-shot-id", json!({"fade_in_ms":70}));
  request["target_sequence"] = json!("second");
  v.change(request);
  assert_eq!(v.timeline(), edited);
  assert_eq!(v.state["sequence_id"], "first");
  let background = v.call(json!({"op":"timeline","target_sequence":"second"}));
  assert_eq!(background["data"]["shots"][0]["audio"]["fade_in_ms"], 70);
  v.change(json!({"op":"edit","action":"save","target_sequence":"first"}));
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let v = open(&root);
  assert_eq!(v.timeline(), edited);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "drags both sides of a dissolve in a hidden viewer"]
fn clip_fades_parked_at_a_dissolve_move_relative_to_the_actual_fade() {
  let (_folder, _root, mut v) = setup();
  v.change(json!({"op":"view","waveforms":true,"clip_gain":true}));
  v.change(json!({"op":"transition","action":"set","from":"first-shot-id","to":"cutaway","kind":"dissolve","duration_ms":100}));
  v.change(patch("first-shot-id", json!({"fade_out_ms":30})));
  v.change(patch("cutaway", json!({"fade_in_ms":30})));
  let before = v.timeline();
  // Both grips sit on the split at 270 ms. The actual edges are 290 and 250 ms.
  for (shot, edge, dx) in [("first-shot-id", "out", 6), ("cutaway", "in", -6)] {
    v.change(json!({"op":"test_volume","shot_id":shot,"fade":edge,"dx":dx,"alt":true,"hold":true}));
    let drag = &v.state["effects"]["gain_drag"];
    assert_eq!(drag["shot_id"], shot);
    let duration = drag["fade"]["duration_ms"].as_u64().unwrap();
    assert!((1..30).contains(&duration), "{drag}");
    v.change(json!({"op":"test_monitor","control":"key-escape"}));
    assert_eq!(v.timeline(), before);
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks the timeline magnet on A1 in a hidden viewer"]
fn snapping_controls_a1_duration_without_changing_the_audio() {
  let (_folder, _root, mut v) = setup();
  v.change(json!({"op":"view","waveforms":true,"clip_gain":true,"mixer":false}));
  v.change(json!({"op":"seek","tape_ms":120}));
  let before = v.timeline();
  let dx = (v.capture().width() - 132) * 120 / 1360 - 2;
  for enabled in [false, true] {
    v.change(json!({"op":"view","snapping":enabled}));
    v.change(json!({"op":"test_volume","shot_id":"first-shot-id","fade":"in","dx":dx,"hold":true}));
    let fade = &v.state["effects"]["gain_drag"]["fade"];
    assert_eq!(fade["snapped_to_playhead"], enabled);
    assert_eq!(fade["duration_ms"] == 120, enabled);
    v.change(json!({"op":"test_monitor","control":"key-escape"}));
    assert_eq!(v.timeline(), before);
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "dispatches pointer and keyboard edits in a hidden viewer"]
fn clip_fades_native_handles_do_not_scrub_change_neighbors_or_leak_previews() {
  let (_folder, _root, mut v) = setup();
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  let grip = |edge: &str, dx: i16| json!({"op":"test_volume","shot_id":"first-shot-id","fade":edge,"dx":dx,"hold":true,"alt":true});
  let release = |id: &str| json!({"op":"test_monitor","control":id,"down":false});
  v.change(json!({"op":"music","action":"set","solo":false,"enabled":false}));
  v.change(
    json!({"op":"view","mixer":true,"clip_gain":true,"inspector":true,"inspector_section":"audio"}),
  );
  let before = v.timeline();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  let initial = v.state["mixer"]["peak_dbfs"]["a1"][0].as_f64().unwrap();
  v.change(grip("in", 160));
  let d = &v.state["effects"]["gain_drag"];
  assert_eq!(d["fade"]["edge"], "in", "{d}");
  let duration = d["fade"]["duration_ms"].as_u64().unwrap();
  assert!((150..=320).contains(&duration));
  assert_eq!(v.state["effects"]["clip_audio"]["fade_in_ms"], 0);
  let preview = v.state["mixer"]["peak_dbfs"]["a1"].clone();
  assert!(preview[0].as_f64().unwrap() < initial);
  v.reject(patch("first-shot-id", json!({"muted":true})));
  assert_eq!(v.timeline(), before);
  v.change(click("key-escape"));
  assert_eq!(v.state["mixer"]["peak_dbfs"]["a1"][0], initial);
  assert_eq!(v.timeline(), before);
  v.change(grip("in", 160));
  v.change(release("clip-fade-in"));
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  assert_eq!(v.state["mixer"]["peak_dbfs"]["a1"], preview);
  assert_eq!(v.timeline()["shots"][0]["audio"]["fade_in_ms"], duration);
  v.change(json!({"op":"test_volume","shot_id":"first-shot-id","fade":"in","double":true}));
  assert_eq!(v.timeline(), before);
  v.change(click("audio-fade-in-here"));
  assert_eq!(v.timeline()["shots"][0]["audio"]["fade_in_ms"], 120);
  v.change(click("audio-fade-out-value"));
  v.change(click("audio:201"));
  v.change(click("key-enter"));
  assert_eq!(v.state["view"]["audio_input"]["valid"], false);
  v.change(click("key-backspace"));
  v.change(click("audio:0"));
  v.change(click("key-enter"));
  let touching = v.timeline();
  assert_eq!(touching["shots"][0]["audio"]["fade_out_ms"], 200);
  assert_eq!(touching["shots"][0]["audio_fades"]["fade_in_ms"], 120);
  for (edge, dx) in [("in", -70), ("out", 70)] {
    v.change(grip(edge, dx));
    assert_eq!(v.state["effects"]["gain_drag"]["fade"]["edge"], edge);
    v.change(click("key-escape"));
    assert_eq!(v.timeline(), touching);
  }
  v.change(grip("out", 200));
  v.change(release("clip-fade-out"));
  assert_eq!(v.state["effects"]["clip_audio"]["fade_out_ms"], 0);
  v.change(click("audio-fade-out-here"));
  assert_eq!(v.timeline(), touching);
  v.change(click("clip-mute"));
  v.change(click("clip-gain-reset"));
  assert_eq!(v.timeline(), touching);
  v.change(click("reset-audio-fade-in"));
  v.change(click("reset-audio-fade-out"));
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"view","clip_gain":false}));
  v.change(json!({"op":"test_volume","shot_id":"second-shot-id","fade":"out","dx":-40}));
  let after = v.timeline();
  assert_eq!(after["shots"][0], before["shots"][0]);
  assert!(after["shots"][2]["audio"]["fade_out_ms"].as_u64().unwrap() > 0);
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.state["window_visible"], false);
  assert_eq!(v.state["window_active"], false);
}

#[test]
#[ignore = "uses a hidden native project viewer"]
fn fade_curves_follow_a1_retimes_and_revision_history_without_altering_neighbors() {
  let (_folder, root, mut v) = setup();
  let id = "first-shot-id";
  let before = v.timeline();
  for value in [json!(9), json!(91), json!(50.5), json!("60")] {
    v.reject(patch(
      id,
      json!({"fade_in_ms":100,"fade_in_midpoint_pct":value}),
    ));
  }
  v.reject(patch(id, json!({"fade_in_midpoint_pct":80})));
  let mut req = patch(
    id,
    json!({"fade_in_ms":160,"fade_out_ms":120,
    "fade_in_midpoint_pct":75,"fade_out_midpoint_pct":20}),
  );
  req["dry_run"] = json!(true);
  let plan = v.call(req.clone());
  assert_eq!(v.timeline(), before);
  assert_eq!(plan["state"]["revision"], v.state["revision"]);
  req["dry_run"] = json!(false);
  assert_eq!(v.change(req)["effects_id"], plan["data"]["effects_id"]);
  let shaped = v.timeline();
  assert_eq!(shaped["shots"][2], before["shots"][2]);
  assert_eq!(sample(&v, 80)["first"]["audio"]["fade_gain"], 0.75);
  assert_eq!(sample(&v, 260)["first"]["audio"]["fade_gain"], 0.2);
  v.change(json!({"op":"speed","action":"set_curve","shot_id":id,"speed":{"rate":2}}));
  let shorter = v.timeline();
  assert_eq!(
    shorter["shots"][0]["audio_fades"]["fade_in_midpoint_pct"],
    75
  );
  assert_eq!(shorter["shots"][0]["audio"], shaped["shots"][0]["audio"]);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), shaped);
  v.change(
    json!({"op":"effects","action":"patch","patch":{"shots":{(id):{"audio":{"fade_in_ms":0}}}}}),
  );
  let trimmed = v.timeline();
  assert!(trimmed["shots"][0]["audio"]["fade_in_midpoint_pct"].is_null());
  assert_eq!(trimmed["shots"][0]["audio"]["fade_out_midpoint_pct"], 20);
  v.change(patch(id, json!({"fade_out_ms":null})));
  assert_eq!(v.timeline(), before);
  for _ in 0..2 {
    v.change(json!({"op":"undo"}));
  }
  v.change(json!({"op":"edit","action":"save"}));
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  assert_eq!(open(&root).timeline(), shaped);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "drags and types in a hidden native project viewer"]
fn fade_curves_native_a1_grips_and_inspector_preserve_duration_and_gain() {
  let (_folder, _root, mut v) = setup();
  let id = "first-shot-id";
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  v.change(json!({"op":"music","action":"set","solo":false,"enabled":false}));
  v.change(
    json!({"op":"view","clip_gain":true,"waveforms":true,"mixer":true,
    "inspector":true,"inspector_section":"audio"}),
  );
  v.change(patch(
    id,
    json!({"fade_in_ms":200,"fade_out_ms":120,"gain_db":-3.5}),
  ));
  let linear = v.timeline();
  let original = v.state["mixer"]["peak_dbfs"].clone();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  let lift = json!({"op":"test_volume","shot_id":id,"curve":"in","dy":-13,"hold":true});
  v.change(lift.clone());
  let preview = v.state["mixer"]["peak_dbfs"].clone();
  assert!(preview["a1"][0].as_f64().unwrap() > original["a1"][0].as_f64().unwrap());
  let drag = &v.state["effects"]["gain_drag"];
  assert_eq!(drag["field"], "fade_in_midpoint_pct");
  assert_eq!(drag["fade"]["tape_ms"], 100);
  let pct = drag["fade"]["midpoint_pct"].as_u64().unwrap();
  assert!(pct > 50);
  assert_eq!(v.timeline(), linear);
  v.change(click("key-escape"));
  assert_eq!(v.state["mixer"]["peak_dbfs"], original);
  v.change(lift);
  v.change(json!({"op":"test_monitor","control":"clip-curve-in","down":false}));
  assert_eq!(v.state["mixer"]["peak_dbfs"], preview);
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  assert_eq!(
    v.state["effects"]["clip_audio"]["fade_in_midpoint_pct"],
    pct
  );
  v.change(click("audio-curve-out-value"));
  v.change(click("audio:9"));
  v.change(click("key-enter"));
  assert_eq!(v.state["view"]["audio_input"]["valid"], false);
  v.change(click("key-backspace"));
  v.change(click("audio:22"));
  v.change(click("key-up"));
  v.change(click("key-enter"));
  let a = &v.state["effects"]["clip_audio"];
  assert_eq!(a["fade_out_midpoint_pct"], 23);
  assert_eq!(a["fade_in_midpoint_pct"], pct);
  assert_eq!(a["gain_db"], -3.5);
  assert_eq!(a["fade_out_ms"], 120);
  v.change(json!({"op":"test_volume","shot_id":id,"curve":"in","double":true}));
  assert_eq!(
    v.state["effects"]["clip_audio"]["fade_out_midpoint_pct"],
    23
  );
  v.change(click("reset-audio-curve-out"));
  assert_eq!(v.timeline(), linear);
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.state["window_visible"], false);
  assert_eq!(v.state["window_active"], false);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "uses a small hidden project viewer"]
fn fade_curves_both_inspector_midpoints_and_balance_work_at_minimum_window_height() {
  let (_folder, root, v) = setup();
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  narrow_session(&root);
  let mut v = Viewer::launch_with(
    &root,
    &["--project", "workspace/project.cutproj", "--resume"],
  );
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"seek","tape_ms":120}));
  v.change(
    json!({"op":"view","waveforms":true,"clip_gain":true,"mixer":true,
    "media_pool":false,"inspector":true,"inspector_width":250,"inspector_section":"audio"}),
  );
  v.change(patch(
    "first-shot-id",
    json!({"fade_in_ms":180,"fade_out_ms":140}),
  ));
  let image = v.capture();
  assert_eq!((image.width(), image.height()), (820, 540));
  for (edge, value) in [("in", 73), ("out", 24)] {
    for control in [
      format!("audio-curve-{edge}-value"),
      format!("audio:{value}"),
      "key-enter".into(),
    ] {
      v.change(json!({"op":"test_monitor","control":control}));
    }
  }
  v.change(json!({"op":"test_monitor","control":"audio-balance","drag_px":12}));
  let a = &v.state["effects"]["clip_audio"];
  assert_eq!(a["fade_in_midpoint_pct"], 73);
  assert_eq!(a["fade_out_midpoint_pct"], 24);
  assert!(a["balance"].as_i64().is_some_and(|n| n > 0));
}
