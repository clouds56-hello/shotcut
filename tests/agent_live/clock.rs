use super::*;

fn setup() -> (tempfile::TempDir, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  let v = Viewer::launch_with(&root, &["--project", "project.json"]);
  (dir, v)
}

#[test]
#[ignore = "checks two millisecond clocks and a 30 fps timeline in the hidden player"]
fn source_time_and_signed_timecode_seeks_stay_in_their_own_clock() {
  let (_dir, mut v) = setup();
  let source = |s: &str| json!({"op":"seek","source_time":s});
  let program = |s: &str| json!({"op":"seek","timecode":s});
  v.change(json!({"op":"project","action":"library"}));
  v.change(json!({"op":"seek","clip_id":"middle","source_ms":1200}));
  v.change(json!({"op":"marks","action":"set","start_ms":1120,"end_ms":1360}));
  let marks = v.state["range"].clone();
  v.change(source("00:01.523"));
  assert_eq!(v.state["source_ms"], 1523);
  assert_eq!(v.state["source_time"], "00:01.523");
  v.change(source("-123"));
  assert_eq!(v.state["source_ms"], 1400);
  v.reject(source("00:00.999"));
  v.reject(source("00:02.000"));
  v.reject(source("00:02.001"));
  v.reject(source("00:00:01:02"));
  v.reject(json!({"op":"seek","source_time":"1.2","source_ms":1200}));
  v.reject(json!({"op":"seek","source_time":"1.2","clip_id":"intro"}));
  v.reject(program("00:00:00:01"));
  v.change(source("+0.14"));
  assert_eq!(v.state["source_ms"], 1540);
  assert_eq!(v.state["range"], marks);
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":500}));
  v.change(source("+00:00.500"));
  assert_eq!(v.state["source_ms"], 1000);
  v.change(source("2.012"));
  assert_eq!(v.state["source_ms"], 2012);
  v.reject(source("3.001"));
  v.reject(program("+00:00:00:02"));
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.reject(source("1.2"));
  v.change(
    json!({"op":"speed","action":"set_curve","shot_id":"first-shot-id",
    "speed":{"rate":2,"keyframes":[{"source_ms":1160,"hold_ms":300}]}}),
  );
  let before = v.timeline();
  v.change(program("00:00:00:03"));
  assert_eq!(v.state["tape_ms"], 100);
  assert_eq!(v.state["source_ms"], 1160);
  v.change(program("+00:00:00:01"));
  assert_eq!(v.state["tape_ms"], 133);
  assert_eq!(v.state["source_ms"], 1160);
  v.change(program("-00:00:00:02"));
  assert_eq!(v.state["tape_ms"], 66);
  v.change(program("+00:00:00:01"));
  assert_eq!(v.state["tape_ms"], 100);
  v.change(program("-1"));
  assert_eq!(v.state["tape_ms"], 66);
  v.change(program("3"));
  assert_eq!(v.state["tape_ms"], 100);
  v.reject(program("-00:00:00:04"));
  assert_eq!(v.timeline(), before);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "dispatches clock clicks and digits within an offscreen GPUI scene"]
fn clock_keys_preview_the_destination_and_guard_the_playhead() {
  let (_dir, mut v) = setup();
  let key = |control: &str| json!({"op":"test_monitor","control":control});
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":600}));
  v.reject(key("clock:500"));
  v.change(key("source-clock"));
  assert_eq!(v.state["view"]["timecode_entry"], true);
  v.change(key("clock:+500"));
  assert_eq!(
    v.state["view"]["clock_input"],
    json!({"clock":"source","text":"+00:00.500","target_ms":1100,"valid":true})
  );
  assert_eq!(v.state["source_ms"], 600);
  v.reject(json!({"op":"seek","source_ms":0}));
  v.change(key("key-enter"));
  assert_eq!(v.state["source_ms"], 1100);
  assert!(v.state["view"]["clock_input"].is_null());
  v.change(key("source-clock"));
  v.change(key("clock:3.001"));
  let invalid = json!({"clock":"source","text":"3.001","valid":false,"target_ms":null});
  assert_eq!(v.state["view"]["clock_input"], invalid);
  v.change(key("key-enter"));
  assert_eq!(v.state["view"]["clock_input"], invalid);
  v.change(key("key-escape"));
  assert_eq!(v.state["source_ms"], 1100);
  v.change(key("key-enter"));
  assert_eq!(v.state["view"]["clock_input"]["target_ms"], 1100);
  v.change(key("key-escape"));
  v.change(json!({"op":"files","action":"clips","clip_id":"middle"}));
  v.change(key("source-clock"));
  assert_eq!(v.state["view"]["clock_input"]["clock"], "source");
  v.change(key("clock:1549"));
  v.change(key("key-backspace"));
  v.change(key("clock:0"));
  v.change(key("key-enter"));
  assert_eq!(v.state["source_ms"], 1540);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(key("program-clock"));
  v.change(key("clock:02"));
  v.change(key("key-enter"));
  assert_eq!(v.state["tape_ms"], 66);
  v.change(key("program-clock"));
  v.change(key("clock:+1"));
  assert_eq!(v.state["view"]["clock_input"]["target_ms"], 100);
  v.change(key("key-enter"));
  assert_eq!(v.state["tape_ms"], 100);
}
