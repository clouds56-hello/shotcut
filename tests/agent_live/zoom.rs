use super::*;

fn setup() -> (tempfile::TempDir, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  fs::copy(root.join("media/sample.mp4"), root.join("media/z.mp4")).unwrap();
  narrow_session(&root);
  let v = Viewer::launch_with(&root, &["--project", "project.json", "--resume"]);
  (dir, v)
}

fn zoom(action: &str) -> Value {
  json!({"op":"view","zoom":action})
}

fn file_tape_toggle() -> Value {
  json!({"op":"files","action":"tape_view","zoom":"toggle_fit"})
}

#[test]
#[ignore = "checks independent zoom return points across hidden project tabs"]
fn toggle_restores_the_scale_at_the_current_edit_point() {
  let (_dir, mut v) = setup();
  let open = |id: &str| json!({"op":"project","action":"open","sequence_id":id});
  let caps = v.call(json!({"op":"capabilities"}));
  for key in ["zoom", "file_tape_zoom"] {
    assert!(
      caps["data"][key]
        .as_array()
        .unwrap()
        .contains(&json!("toggle_fit"))
    );
  }
  v.change(open("first"));
  let original = v.timeline();
  v.reject(json!({"op":"view","zoom":"toggle_fit","fixed_playhead":true}));
  v.change(json!({"op":"seek","tape_ms":600}));
  v.change(json!({"op":"view","viewport_span_ms":1040}));
  assert_eq!(v.state["view"]["viewport"], json!(80..1120));
  v.change(zoom("toggle_fit"));
  let fitted = v.state["view"].clone();
  assert_eq!(fitted["viewport"], json!(0..1360));
  assert_eq!(
    fitted["zoom_return"],
    json!({"viewport_span_ms":1040,"fixed_playhead":false})
  );
  v.change(zoom("fit"));
  assert_eq!(v.state["view"]["zoom_return"], fitted["zoom_return"]);
  v.change(open("second"));
  assert!(v.state["view"]["zoom_return"].is_null());
  v.change(open("first"));
  assert_eq!(v.state["view"]["zoom_return"], fitted["zoom_return"]);
  v.change(zoom("toggle_fit"));
  assert_eq!(v.state["view"]["viewport"], json!(80..1120));
  assert!(v.state["view"]["zoom_return"].is_null());
  v.change(zoom("out"));
  v.change(json!({"op":"seek","tape_ms":1180}));
  v.change(zoom("toggle_fit"));
  assert_eq!(v.state["view"]["viewport"], json!(320..1360));
  assert_eq!(v.state["tape_ms"], 1180);
  assert_eq!(v.timeline(), original);

  // A shorter cut must not resurrect a window beyond the new end.
  v.change(zoom("toggle_fit"));
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":440}]}));
  v.change(zoom("toggle_fit"));
  assert_eq!(v.state["view"]["viewport"], json!(80..1120));
}

#[test]
#[ignore = "checks the two rulers in a hidden Files viewer without seeking"]
fn each_file_ruler_remembers_its_own_detached_interval() {
  let (_dir, mut v) = setup();
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":400}));
  v.change(json!({"op":"view","file_tape":true}));
  v.change(json!({"op":"marks","action":"set","start_ms":100,"end_ms":890}));
  let marks = v.state["range"].clone();
  let position = v.state["source_ms"].clone();
  v.change(json!({"op":"files","action":"tape_view","start_ms":4200,"span_ms":1500}));
  v.change(json!({"op":"view","viewport_start_ms":1580,"viewport_span_ms":1100}));
  v.change(file_tape_toggle());
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(0..6000));
  assert_eq!(v.state["view"]["viewport"], json!(1580..2680));
  v.change(zoom("toggle_fit"));
  assert_eq!(v.state["view"]["viewport"], json!(0..3000));
  assert_eq!(v.state["view"]["zoom_return"]["viewport_span_ms"], 1100);
  assert_eq!(
    v.state["files"]["tape"]["zoom_return"]["viewport_span_ms"],
    1500
  );
  v.change(zoom("toggle_fit"));
  v.change(file_tape_toggle());
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(4200..5700));
  assert_eq!(v.state["view"]["viewport"], json!(1580..2680));
  assert_eq!(v.state["range"], marks);
  assert_eq!(v.state["source_ms"], position);
  v.change(zoom("fit"));
  v.change(json!({"op":"files","action":"open","source_file":"z.mp4"}));
  assert!(v.state["view"]["zoom_return"].is_null());
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "clicks Fit and sends Shift-Z in each hidden time domain"]
fn shortcut_and_fit_button_share_zoom_and_fixed_playhead_state() {
  let (_dir, mut v) = setup();
  let press = |control: &str| json!({"op":"test_monitor","control":control});
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"view","fixed_playhead":true,"zoom":"frames"}));
  let pinned = v.state["view"].clone();
  assert_eq!(pinned["viewport"], json!(0..500));
  v.change(press("key-toggle-fit"));
  assert_eq!(v.state["view"]["viewport"], json!(0..1360));
  assert_eq!(v.state["view"]["fixed_playhead"], false);
  assert_eq!(v.state["view"]["zoom_return"]["fixed_playhead"], true);
  v.change(press("fit-tape"));
  assert_eq!(v.state["view"]["viewport"], pinned["viewport"]);
  assert_eq!(v.state["view"]["fixed_playhead"], true);
  v.change(json!({"op":"project","action":"library"}));
  v.change(json!({"op":"view","source_tape":true,"viewport_span_ms":1450}));
  v.change(press("fit-tape"));
  assert_eq!(v.state["view"]["viewport_span_ms"], 3000);
  v.change(press("key-toggle-fit"));
  assert_eq!(v.state["view"]["viewport_span_ms"], 1450);
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":800}));
  v.change(json!({"op":"view","file_tape":true,"viewport_span_ms":1250}));
  v.change(json!({"op":"files","action":"tape_view","start_ms":3350,"span_ms":1700}));
  v.change(press("key-toggle-fit"));
  v.change(press("file-tape-fit"));
  assert_eq!(v.state["view"]["viewport"], json!(0..3000));
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(0..6000));
  v.change(press("fit-file"));
  v.change(press("file-tape-fit"));
  assert_eq!(v.state["view"]["viewport"], json!(175..1425));
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(3350..5050));
  assert_eq!(v.state["source_ms"], 800);
}
