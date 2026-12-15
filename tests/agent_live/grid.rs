use super::*;

fn contains(view: &Value, key: &str, row: u64) {
  let span = &view[key];
  let first = span["first"].as_u64().unwrap();
  let last = span["last"].as_u64().unwrap();
  assert!((first..=last).contains(&row), "{row} is outside {span}");
}

#[test]
#[ignore = "resizes both thumbnail grids in an offscreen project"]
fn grid_columns_are_independent_of_lists_source_marks_and_edit_position() {
  let (_dir, root) = folder();
  let originals = project_fixtures(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  let caps = v.call(json!({"op":"capabilities"}));
  assert_eq!(caps["data"]["grid_column_range"], json!([0, 6]));
  v.reject(json!({"op":"view","file_grid_columns":2}));
  v.reject(json!({"op":"view","library_grid_columns":2}));
  let sequence = json!({"op":"project","action":"open","sequence_id":"first"});
  v.change(sequence.clone());
  v.change(json!({"op":"seek","shot_id":"second-shot-id","source_ms":1640}));
  let timeline = v.timeline();
  let at = v.state["tape_ms"].clone();
  v.change(json!({"op":"view","media_pool":true,"inspector":false,"media_pool_width":350,"library_mode":"grid","library_grid_columns":1}));
  assert_eq!(v.state["view"]["library_columns"], 1);
  contains(&v.state["view"], "library_rows", 3);
  let before = v.watch_cursor();
  v.reject(json!({"op":"view","library_grid_columns":7,"library_mode":"list"}));
  v.change(json!({"op":"view","library_grid_columns":6}));
  assert_eq!(v.state["view"]["library_grid_columns"], 6);
  assert_eq!(v.state["view"]["library_columns"], 3);
  assert_eq!(v.state["view"]["grid_max_columns"], 3);
  let after = v.watch_cursor();
  assert_ne!(before["view"], after["view"]);
  for topic in ["playback", "timeline", "edit"] {
    assert_eq!(before[topic], after[topic]);
  }
  v.change(json!({"op":"view","library_mode":"index"}));
  assert!(v.state["view"]["library_rows"].is_null());
  v.change(json!({"op":"view","library_mode":"grid","media_pool_width":560}));
  assert_eq!(v.state["view"]["library_columns"], 6);
  v.change(json!({"op":"files","action":"match"}));
  v.change(json!({"op":"marks","action":"set","start_ms":700,"end_ms":1820}));
  v.change(json!({"op":"view","media_pool":true,"file_mode":"grid","media_pool_width":292,"file_tape":true}));
  let source = v.state.clone();
  assert_eq!(source["view"]["file_grid_columns"], 0);
  assert_eq!(source["view"]["file_columns"], 2);
  v.reject(json!({"op":"view","file_grid_columns":-1}));
  v.reject(json!({"op":"view","library_grid_columns":1}));
  v.change(json!({"op":"view","file_grid_columns":5}));
  assert_eq!(v.state["view"]["file_columns"], 3);
  v.change(json!({"op":"view","inspector":false,"media_pool_width":558}));
  assert_eq!(v.state["view"]["file_columns"], 5);
  v.change(json!({"op":"view","file_mode":"list"}));
  assert_eq!(v.state["view"]["file_columns"], 1);
  assert_eq!(v.state["view"]["file_grid_columns"], 5);
  v.change(json!({"op":"view","file_mode":"grid","file_grid_columns":1}));
  assert_eq!(v.state["view"]["file_list_columns"], json!([]));
  contains(&v.state["view"], "file_rows", 1);
  assert_eq!(source["files"]["tape"], v.state["files"]["tape"]);
  assert_eq!(source["files"]["origin"], v.state["files"]["origin"]);
  assert_eq!(source["source_ms"], v.state["source_ms"]);
  assert_eq!(source["range"], v.state["range"]);
  v.change(sequence);
  assert_eq!(v.state["view"]["library_grid_columns"], 6);
  assert_eq!(v.state["tape_ms"], at);
  assert_eq!(v.timeline(), timeline);
  for (path, data) in originals {
    assert_eq!(fs::read(path).unwrap(), data);
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "drags native thumbnail sliders on a hidden test scene"]
fn grid_slider_keeps_the_visible_selection_or_the_manually_scrolled_location() {
  let (_dir, root) = folder();
  project_fixtures(&root);
  for i in 0..50 {
    fs::copy(
      root.join("media/sample.mp4"),
      root.join(format!("media/take-{i:02}.mp4")),
    )
    .unwrap();
  }
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  let large = json!({"op":"test_grid_slider","start":0.55,"end":1.0});
  let small = json!({"op":"test_grid_slider","start":0.9,"end":0.0});
  let reset = json!({"op":"test_grid_slider","start":0.4,"reset":true});
  v.change(json!({"op":"files","action":"open","source_file":"take-26.mp4","source_ms":880}));
  v.change(json!({"op":"view","media_pool":true,"file_mode":"list","media_pool_width":292,"inspector":false}));
  v.reject(large.clone());
  v.change(json!({"op":"view","file_mode":"grid"}));
  v.reject(json!({"op":"test_grid_slider","start":1.2}));
  v.change(json!({"op":"files","action":"reveal"}));
  let row = v.state["files"]["row"].as_u64().unwrap();
  v.change(large.clone());
  contains(&v.state["view"], "file_rows", row);
  assert_eq!(v.state["view"]["file_columns"], 1);
  v.change(small.clone());
  assert_eq!(v.state["view"]["file_grid_columns"], 3);
  v.change(json!({"op":"files","action":"reveal","source_file":"take-01.mp4"}));
  let first = v.state["view"]["file_rows"]["first"].as_u64().unwrap();
  assert_eq!(first, 1);
  v.change(large.clone());
  contains(&v.state["view"], "file_rows", first);
  v.change(reset.clone());
  assert_eq!(v.state["view"]["file_grid_columns"], 0);
  assert_eq!(v.state["view"]["file_columns"], 2);
  assert_eq!(v.state["source_ms"], 880);
  assert_eq!(v.state["files"]["row"], row);

  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"view","library_mode":"grid","media_pool":true,"media_pool_width":440,"inspector":false}));
  let at = v.state["tape_ms"].clone();
  v.change(large);
  assert_eq!(v.state["view"]["library_columns"], 1);
  v.change(small);
  assert_eq!(v.state["view"]["library_grid_columns"], 4);
  v.change(reset);
  assert_eq!(v.state["view"]["library_grid_columns"], 0);
  assert_eq!(v.state["tape_ms"], at);
  assert_eq!(v.state["window_active"], false);
  assert_eq!(v.state["window_visible"], false);
}
