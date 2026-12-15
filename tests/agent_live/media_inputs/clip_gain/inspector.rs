use super::*;

fn read(v: &Viewer) -> Value {
  v.call(json!({"op":"effects","action":"inspect"}))["data"]["inspector"]["audio"].take()
}

#[test]
#[ignore = "uses a hidden native project viewer"]
fn audio_inspector_follows_the_selected_input_and_retains_stereo_balance() {
  let (_folder, root, mut v) = setup();
  let caps = &v.call(json!({"op":"capabilities"}))["data"]["clip_audio"];
  assert_eq!(caps["balance"], json!([-100, 100]));
  v.change(json!({"op":"view","inspector":true,"inspector_section":"audio"}));
  assert_eq!(v.state["view"]["inspector_section"], "audio");
  v.change(json!({"op":"music","action":"set","solo":false}));
  v.change(
    json!({"op":"transition","action":"set","from":"first-shot-id","to":"cutaway",
    "kind":"dissolve","duration_ms":100}),
  );
  v.change(json!({"op":"seek","tape_ms":270}));
  v.change(json!({"op":"effects","action":"view","view":"framing_incoming"}));
  assert_eq!(read(&v)["shot_id"], "cutaway");
  assert_eq!(v.state["effects"]["clip_audio"]["shot_id"], "cutaway");
  let before = v.timeline();
  let mut patch_right = patch("cutaway", json!({"balance":75}));
  patch_right["dry_run"] = json!(true);
  let planned = v.call(patch_right)["data"].take();
  assert_eq!(v.timeline(), before);
  let applied = v.change(patch("cutaway", json!({"balance":75})));
  assert_eq!(planned["effects_id"], applied["effects_id"]);
  assert_eq!(read(&v)["stereo_gain"], json!([0.25, 1.]));
  let mix = sample(&v, 270);
  assert_eq!(mix["first"]["audio"]["stereo_mix_gain"], json!([0.5, 0.5]));
  assert_eq!(
    mix["second"]["audio"]["stereo_mix_gain"],
    json!([0.125, 0.5])
  );
  v.change(patch("cutaway", json!({"gain_db":-5.25})));
  let edited = v.timeline();
  assert_eq!(edited["shots"][1]["audio"]["balance"], 75);
  v.change(json!({"op":"effects","action":"view","view":"framing"}));
  assert_eq!(read(&v)["shot_id"], "first-shot-id");
  assert_eq!(read(&v)["balance"], 0);
  v.change(json!({"op":"edit","action":"save"}));
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let v = open(&root);
  assert_eq!(v.timeline(), edited);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "drives clip audio controls in a hidden project"]
fn audio_inspector_native_volume_balance_and_resets_preview_then_commit_once() {
  let (_dir, _root, mut v) = setup();
  let click = |control: &str| json!({"op":"test_monitor","control":control});
  v.change(json!({"op":"music","action":"set","enabled":false,"solo":false}));
  v.change(json!({"op":"view","clip_gain":true,"mixer":true,"inspector":false}));
  v.change(click("A1"));
  assert_eq!(v.state["view"]["inspector_section"], "audio");
  let original = v.timeline();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  let left = v.state["mixer"]["peak_dbfs"]["a1"][0].as_f64().unwrap();
  v.change(click("audio-gain-value"));
  v.change(click("audio:-6.25"));
  assert_eq!(v.state["view"]["audio_input"]["text"], "-6.25");
  let preview = read(&v);
  assert_eq!(preview["preview"], true);
  assert_eq!(preview["gain_db"], -6.25);
  assert_eq!(v.state["effects"]["clip_audio"]["gain_db"], 0.);
  assert!((v.state["mixer"]["peak_dbfs"]["a1"][0].as_f64().unwrap() - left + 6.25).abs() < 0.11);
  assert_eq!(v.timeline(), original);
  v.reject(patch("first-shot-id", json!({"balance":20})));
  v.change(click("key-up"));
  assert_eq!(read(&v)["gain_db"], -6.15);
  v.change(click("key-down"));
  v.change(click("key-enter"));
  let gain = v.timeline();
  assert_eq!(gain["shots"][0]["audio"]["gain_db"], -6.25);
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  v.change(click("audio-balance-value"));
  v.change(click("audio:101"));
  v.change(click("key-enter"));
  assert_eq!(v.state["view"]["audio_input"]["valid"], false);
  v.change(click("key-escape"));
  assert_eq!(v.timeline(), gain);
  let pull = json!({"op":"test_monitor","control":"audio-balance","drag_px":35,"down":true});
  v.change(pull.clone());
  let balance = read(&v)["balance"].as_i64().unwrap();
  assert!((1..100).contains(&balance));
  assert_eq!(v.state["effects"]["gain_drag"]["field"], "balance");
  let peaks = v.state["mixer"]["peak_dbfs"]["a1"].clone();
  assert!(peaks[0].as_f64().unwrap() < peaks[1].as_f64().unwrap());
  v.change(click("key-escape"));
  assert_eq!(v.timeline(), gain);
  v.change(pull);
  v.change(json!({"op":"test_monitor","control":"audio-balance","down":false}));
  assert_eq!(v.state["edit"]["history"]["head"], head + 2);
  assert_eq!(v.state["mixer"]["peak_dbfs"]["a1"], peaks);
  assert_eq!(v.timeline()["shots"][0]["audio"]["balance"], balance);
  v.change(click("audio-mute"));
  assert_eq!(v.state["mixer"]["peak_dbfs"]["a1"], json!([null, null]));
  v.change(click("clip-mute"));
  assert_eq!(read(&v)["balance"], balance);
  v.change(click("reset-audio-balance"));
  assert_eq!(v.timeline(), gain);
  v.change(json!({"op":"test_monitor","control":"audio-gain","drag_px":-14}));
  assert!(read(&v)["gain_db"].as_f64().unwrap() < -6.25);
  v.change(click("reset-audio-gain"));
  assert_eq!(v.timeline(), original);
  v.change(click("audio-balance-value"));
  v.change(click("audio:-100"));
  v.change(click("key-enter"));
  assert_eq!(read(&v)["stereo_gain"], json!([1., 0.]));
  assert_eq!(v.state["mixer"]["peak_dbfs"]["a1"][1], Value::Null);
  v.change(click("audio-reset"));
  assert_eq!(v.timeline(), original);
  v.change(json!({"op":"undo"}));
  assert_eq!(read(&v)["balance"], -100);
  v.change(click("inspect-audio"));
  assert_eq!(v.state["view"]["inspector_section"], "overview");
  v.change(click("inspect-audio"));
  assert_eq!(v.state["view"]["inspector_section"], "audio");
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.state["window_visible"], false);
  assert_eq!(v.state["window_active"], false);
}
