use super::*;

#[path = "clip_gain/fades.rs"]
mod fades;
#[path = "clip_gain/inspector.rs"]
mod inspector;
#[path = "clip_gain/mixer.rs"]
mod mixer;

fn open(root: &Path) -> Viewer {
  let mut v = Viewer::launch_with(root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"seek","tape_ms":120}));
  v
}

fn setup() -> (tempfile::TempDir, PathBuf, Viewer) {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  let source = root.join("media/sample.mp4");
  let dub = root.join("with-audio.mp4");
  assert!(
    Command::new(env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into()))
      .args(["-nostdin", "-v", "error", "-i"])
      .arg(&source)
      .arg("-i")
      .arg(root.join("score.wav"))
      .args(["-c:v", "copy", "-c:a", "aac"])
      .arg(&dub)
      .status()
      .unwrap()
      .success()
  );
  fs::rename(dub, source).unwrap();
  documents::migrate(&root);
  let viewer = open(&root);
  (folder, root, viewer)
}

fn patch(id: &str, audio: Value) -> Value {
  json!({"op":"shot","action":"patch","shot_id":id,"patch":{"audio":audio}})
}

fn sample(v: &Viewer, ms: u64) -> Value {
  v.call(json!({"op":"effects","action":"sample","time_ms":ms}))["data"].take()
}

#[test]
#[ignore = "uses a hidden native project viewer"]
fn clip_gain_is_independent_per_placement_and_survives_reopen() {
  let (_folder, root, mut v) = setup();
  let before = v.timeline();
  let original = v.state["music"].clone();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  assert_eq!(before["shots"][0]["clip_id"], before["shots"][2]["clip_id"]);
  assert_eq!(
    before["shots"][0]["audio"],
    json!({"gain_db":0.,"muted":false})
  );
  for bad in [
    json!({"gain_db":-60.1}),
    json!({"gain_db":12.01}),
    json!({"balance":-101}),
    json!({"balance":101}),
    json!({"balance":1.2}),
    json!({"muted":1}),
    json!({"gain":0.1}),
  ] {
    v.reject(patch("first-shot-id", bad));
  }
  let mut request = patch("first-shot-id", json!({"gain_db":-8.5}));
  request["if_effects"] = before["effects_id"].clone();
  request["if_revision"] = json!(head);
  request["dry_run"] = json!(true);
  let plan = v.call(request.clone())["data"].take();
  assert_eq!(plan["applied"], false);
  assert_eq!(v.timeline(), before);
  request["dry_run"] = json!(false);
  let applied = v.change(request.clone());
  assert_eq!(applied["effects_id"], plan["effects_id"]);
  v.reject(request);
  let timeline = v.timeline();
  assert_eq!(timeline["duration_ms"], before["duration_ms"]);
  assert_eq!(timeline["shots"][0]["audio"]["gain_db"], -8.5);
  assert_eq!(timeline["shots"][2]["audio"], before["shots"][2]["audio"]);
  assert_eq!(v.state["music"], original);
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  assert_eq!(v.state["effects"]["clip_audio"]["gain_db"], -8.5);
  assert_eq!(
    v.change(patch("first-shot-id", json!({"gain_db":-8.5})))["changed"],
    false
  );
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  v.change(patch("first-shot-id", json!({"muted":true})));
  assert_eq!(
    sample(&v, 120)["first"]["audio"],
    json!({"gain_db":-8.5,"muted":true,"balance":0,"fade_in_ms":0,"fade_out_ms":0,"fade_in_midpoint_pct":50,"fade_out_midpoint_pct":50,"fade_gain":1.,"mix_gain":0.,"stereo_mix_gain":[0.,0.]})
  );
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), timeline);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"redo"}));
  v.change(json!({"op":"edit","action":"save"}));
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let mut v = open(&root);
  assert_eq!(v.timeline(), timeline);
  v.change(json!({"op":"music","action":"set","solo":true}));
  assert_eq!(sample(&v, 120)["first"]["audio"]["mix_gain"], 0.);
  v.change(json!({"op":"music","action":"set","solo":false}));
  let gain = 10_f64.powf(-8.5 / 20.);
  assert!(
    (sample(&v, 120)["first"]["audio"]["mix_gain"]
      .as_f64()
      .unwrap()
      - gain)
      .abs()
      < 1e-9
  );
  v.change(
    json!({"op":"transition","action":"set","from":"first-shot-id","to":"cutaway",
    "kind":"dissolve","duration_ms":100}),
  );
  let blend = sample(&v, 270);
  assert!((blend["first"]["audio"]["mix_gain"].as_f64().unwrap() - gain * 0.5).abs() < 1e-9);
  assert_eq!(blend["second"]["audio"]["mix_gain"], 0.5);
  v.change(patch("first-shot-id", Value::Null));
  assert_eq!(
    v.timeline()["shots"][0]["audio"],
    before["shots"][0]["audio"]
  );
}

#[test]
#[ignore = "uses a hidden native project viewer"]
fn clip_gain_background_patch_and_still_validation_are_atomic() {
  let (_folder, root, mut v) = setup();
  let before = v.timeline();
  v.change(json!({"op":"project","action":"open","sequence_id":"second","background":true}));
  let mut req = patch("first-shot-id", json!({"gain_db":4.25}));
  req["target_sequence"] = json!("second");
  v.change(req);
  let parked = v.call(json!({"op":"timeline","target_sequence":"second"}))["data"].take();
  assert_eq!(parked["shots"][0]["audio"]["gain_db"], 4.25);
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["tape_ms"], 120);
  photo(&root.join("media/poster.png"), [50, 90, 200]);
  v.change(json!({"op":"assets","action":"refresh"}));
  let list = v.call(json!({"op":"assets","action":"list"}));
  let poster = list["data"]["assets"]
    .as_array()
    .unwrap()
    .iter()
    .find(|a| a["file_name"] == "poster.png")
    .unwrap();
  let id = &poster["asset_id"];
  prepare(&mut v, id);
  v.change(json!({"op":"assets","action":"insert_image","asset_id":id,"shot_id":"still","duration_ms":450,"after_shot_id":"first-shot-id","target_sequence":"first"}));
  let with_image = v.timeline();
  assert!(with_image["shots"][1]["audio"].is_null());
  assert_eq!(with_image["shots"][1]["shot_id"], "still");
  let mut bad_fade = patch("still", json!({"fade_in_ms":180}));
  bad_fade["target_sequence"] = json!("first");
  v.reject(bad_fade);
  let mut request = patch("still", json!({"muted":true}));
  request["target_sequence"] = json!("first");
  v.reject(request);
  v.reject(
    json!({"op":"effects","action":"patch","target_sequence":"first","patch":{"shots":{
      "first-shot-id":{"audio":{"gain_db":2.}},
      "still":{"audio":{"gain_db":-5.}}
    }}}),
  );
  assert_eq!(v.timeline(), with_image);
  v.change(json!({"op":"seek","tape_ms":400}));
  v.change(json!({"op":"view","inspector":true,"inspector_section":"audio"}));
  let inspection = v.call(json!({"op":"effects","action":"inspect"}));
  assert_eq!(inspection["data"]["inspector"]["shot_id"], "still");
  assert!(inspection["data"]["inspector"]["audio"].is_null());
  assert!(v.state["effects"]["clip_audio"].is_null());
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "uses a hidden native project viewer"]
fn clip_gain_native_line_and_mute_controls_do_not_scrub_or_edit_neighbors() {
  let (_folder, _root, mut v) = setup();
  let before = v.timeline();
  let original = v.state["music"].clone();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  let video = v.state["view"]["track_heights"]["video"].clone();
  v.change(click("clip-gain"));
  assert_eq!(v.state["view"]["clip_gain"], true);
  assert_eq!(v.state["view"]["track_heights"]["video"], video);
  let pull = json!({"op":"test_volume","shot_id":"second-shot-id","dy":12,"hold":true});
  v.change(pull.clone());
  let drag = &v.state["effects"]["gain_drag"];
  assert_eq!(drag["shot_id"], "second-shot-id", "{drag}");
  let db = drag["gain_db"].as_f64().unwrap();
  assert!(db < 0.);
  assert_eq!(v.timeline(), before);
  v.reject(patch("first-shot-id", json!({"muted":true})));
  v.change(click("key-escape"));
  assert_eq!(v.timeline(), before);
  assert!(v.state["effects"]["gain_drag"].is_null());
  v.change(pull);
  v.change(json!({"op":"test_monitor","control":"clip-gain-line","down":false}));
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  assert_eq!(v.state["tape_ms"], 120);
  let edited = v.timeline();
  assert_eq!(edited["shots"][2]["audio"]["gain_db"], db);
  assert_eq!(edited["shots"][0]["audio"], before["shots"][0]["audio"]);
  let mute_other = json!({"op":"test_volume","shot_id":"second-shot-id","toggle_mute":true});
  v.change(mute_other.clone());
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.timeline()["shots"][2]["audio"]["muted"], true);
  assert_eq!(v.timeline()["shots"][2]["audio"]["gain_db"], db);
  v.change(mute_other);
  assert_eq!(v.timeline(), edited);
  v.change(json!({"op":"test_volume","shot_id":"second-shot-id","double":true}));
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"test_volume","shot_id":"first-shot-id","dy":-6}));
  let lifted = v.timeline();
  assert!(lifted["shots"][0]["audio"]["gain_db"].as_f64().unwrap() > 0.);
  v.change(click("clip-mute"));
  let muted = v.timeline();
  assert_eq!(muted["shots"][0]["audio"]["muted"], true);
  assert_eq!(
    muted["shots"][0]["audio"]["gain_db"],
    lifted["shots"][0]["audio"]["gain_db"]
  );
  v.change(click("clip-mute"));
  assert_eq!(v.timeline(), lifted);
  v.change(click("clip-gain-reset"));
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["music"], original);
  v.change(json!({"op":"view","clip_gain":false}));
  assert_eq!(v.state["view"]["clip_gain"], false);
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.state["window_visible"], false);
  assert_eq!(v.state["window_active"], false);
}
