use super::*;

fn recording(root: &Path, name: &str, seconds: &str, date: &str) {
  let media = root.join("media");
  let ffmpeg = env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
  let status = Command::new(ffmpeg)
    .args(["-nostdin", "-v", "error", "-i"])
    .arg(media.join("sample.mp4"))
    .args([
      "-c",
      "copy",
      "-t",
      seconds,
      "-metadata",
      &format!("creation_time={date}"),
    ])
    .arg(media.join(name))
    .status()
    .unwrap();
  assert!(status.success());
}

fn sort(by: &str, direction: &str) -> Value {
  json!({"op":"files","action":"sort","by":by,"direction":direction})
}

fn rows(v: &Viewer) -> Vec<Value> {
  v.call(json!({"op":"files","action":"list","visible":true}))["data"]["files"]
    .as_array()
    .unwrap()
    .clone()
}

fn order(v: &Viewer, names: &[&str]) {
  let files = rows(v);
  assert_eq!(
    files
      .iter()
      .map(|f| f["source_file"].as_str().unwrap())
      .collect::<Vec<_>>(),
    names
  );
  let current = names
    .iter()
    .position(|&name| name == v.state["files"]["source_file"])
    .map(|i| i + 1);
  assert_eq!(v.state["files"]["row"], json!(current));
  assert_eq!(v.state["files"]["headers_remaining"], 0);
  assert_eq!(v.state["view"]["file_sort_pending"], false);
  assert_eq!(v.state["view"]["file_sort"], v.state["files"]["sort"]);
}

#[test]
#[ignore = "reads recording headers in an offscreen viewer"]
fn file_order_uses_recording_metadata_and_keeps_native_selection_marks_and_tape_in_sync() {
  let (_dir, root) = folder();
  let originals = fixtures(&root);
  recording(&root, "a.mp4", "2", "2024-01-01T03:00:00Z");
  recording(&root, "z.mp4", "1", "2024-01-01T04:00:00Z");
  fs::write(root.join("media/broken.mp4"), b"invalid movie").unwrap();
  let mut v = Viewer::launch(&root);
  v.reject(sort("duration", "asc"));
  v.change(json!({"op":"files","action":"open","source_file":"a.mp4","source_ms":440}));
  v.change(json!({"op":"marks","action":"set","start_ms":200,"end_ms":1200}));
  v.change(json!({"op":"view","viewport_span_ms":1200}));
  let before = v.state.clone();
  let cursor = v.watch_cursor();
  v.reject(sort("name", "invalid"));
  v.reject(sort("unknown", "asc"));
  v.change(sort("duration", "asc"));
  let sorted = v.watch_cursor();
  assert_ne!(cursor["view"], sorted["view"]);
  assert_eq!(cursor["playback"], sorted["playback"]);
  order(&v, &["z.mp4", "a.mp4", "sample.mp4", "broken.mp4"]);
  assert_eq!(rows(&v)[0]["duration_ms"], 1000);
  assert!(rows(&v)[3]["duration_ms"].is_null());
  v.change(sort("duration", "desc"));
  order(&v, &["sample.mp4", "a.mp4", "z.mp4", "broken.mp4"]);
  v.change(sort("created", "desc"));
  order(&v, &["z.mp4", "a.mp4", "broken.mp4", "sample.mp4"]);
  let listing = rows(&v);
  assert_eq!(listing[0]["created_ms"], 1704081600000_u64);
  assert_eq!(v.state["files"]["created_ms"], 1704078000000_u64);
  assert!(listing[3]["created_ms"].is_null());
  v.change(sort("size", "asc"));
  assert!(
    rows(&v)
      .windows(2)
      .all(|pair| pair[0]["bytes"].as_u64() <= pair[1]["bytes"].as_u64())
  );
  v.change(json!({"op":"view","file_tape":true}));
  v.change(sort("name", "desc"));
  order(&v, &["z.mp4", "sample.mp4", "broken.mp4", "a.mp4"]);
  assert_eq!(v.state["files"]["tape"]["section"], 3);
  assert_eq!(v.state["files"]["tape"]["tape_ms"], 4440);
  assert_eq!(v.state["files"]["tape"]["skipped_count"], 1);
  let id = v.state["files"]["tape"]["id"].clone();
  v.change(sort("duration", "asc"));
  let listing = rows(&v);
  assert_eq!(listing[1]["tape_range"], json!(1000..3000));
  assert_eq!(v.state["files"]["tape"]["section"], 2);
  assert_eq!(v.state["files"]["tape"]["tape_ms"], 1440);
  v.reject(json!({"op":"seek","tape_ms":1000,"if_file_tape":id}));
  assert_eq!(v.state["source_ms"], before["source_ms"]);
  assert_eq!(v.state["range"], before["range"]);
  assert_eq!(v.state["view"]["viewport"], before["view"]["viewport"]);
  v.change(json!({"op":"transport","action":"previous"}));
  assert_eq!(v.state["files"]["source_file"], "z.mp4");
  assert!(v.state["range"].is_null());
  v.change(json!({"op":"transport","action":"next"}));
  assert_eq!(v.state["range"], before["range"]);
  v.change(json!({"op":"files","action":"filter","scope":"unclipped"}));
  order(&v, &["z.mp4", "a.mp4", "broken.mp4"]);
  v.change(json!({"op":"view","file_tape":false}));
  v.change(json!({"op":"files","action":"sort","by":"name"}));
  v.change(json!({"op":"files","action":"filter","scope":"all"}));
  order(&v, &["a.mp4", "broken.mp4", "sample.mp4", "z.mp4"]);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "saves a synthetic range in a disposable folder"]
fn file_order_tracks_new_clips_filters_and_folder_refresh() {
  let (_dir, root) = folder();
  fixtures(&root);
  recording(&root, "z.mp4", "1", "2024-02-01T01:00:00Z");
  recording(&root, "a.mp4", "2", "2024-02-01T02:00:00Z");
  let mut v = Viewer::launch(&root);
  v.change(json!({"op":"files","action":"open","source_file":"z.mp4","source_ms":440}));
  v.change(sort("clips", "desc"));
  order(&v, &["sample.mp4", "a.mp4", "z.mp4"]);
  v.change(json!({"op":"view","file_tape":true}));
  let mut input = create("one");
  input["source_file"] = json!("z.mp4");
  input["start_ms"] = json!(200);
  input["end_ms"] = json!(840);
  v.change(input);
  order(&v, &["sample.mp4", "z.mp4", "a.mp4"]);
  assert_eq!(v.state["files"]["tape"]["section"], 2);
  assert_eq!(v.state["files"]["visible_clip_count"], 4);
  v.change(sort("duration", "asc"));
  fs::copy(root.join("media/z.mp4"), root.join("media/b.mp4")).unwrap();
  v.change(json!({"op":"files","action":"refresh"}));
  order(&v, &["b.mp4", "z.mp4", "a.mp4", "sample.mp4"]);
  assert_eq!(v.state["source_ms"], 440);
  let full = v.call(json!({"op":"files","action":"list","offset":1,"limit":1}));
  assert_eq!(full["data"]["files"][0]["source_file"], "b.mp4");
  v.change(json!({"op":"files","action":"filter","scope":"clipped"}));
  order(&v, &["z.mp4", "sample.mp4"]);
  v.change(json!({"op":"files","action":"clips"}));
  v.change(json!({"op":"files","action":"open"}));
  order(&v, &["z.mp4", "sample.mp4"]);
  assert_eq!(v.state["source_ms"], 440);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "clicks the rendered controls in a private hidden scene"]
fn file_order_buttons_sort_both_layouts_without_loading_a_different_recording() {
  let (_dir, root) = folder();
  fixtures(&root);
  recording(&root, "z.mp4", "1", "2024-02-01T01:00:00Z");
  let mut v = Viewer::launch(&root);
  let click = |button: &str, row: usize| json!({"op":"files","action":"test_click","button":button,"row":row});
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":840}));
  v.change(json!({"op":"view","file_mode":"list","media_pool":true,"media_pool_width":292}));
  assert_eq!(
    v.state["view"]["file_list_columns"],
    json!(["name", "duration"])
  );
  v.change(click("sort_column", 2));
  order(&v, &["z.mp4", "sample.mp4"]);
  v.change(click("sort_column", 2));
  order(&v, &["sample.mp4", "z.mp4"]);
  v.change(json!({"op":"view","file_mode":"grid"}));
  assert_eq!(v.state["view"]["file_list_columns"], json!([]));
  v.reject(click("sort_column", 2));
  v.reject(json!({"op":"view","file_sort_menu":true,"media_pool":false}));
  v.change(json!({"op":"view","file_sort_menu":true}));
  assert_eq!(v.state["view"]["file_sort_menu"], true);
  v.change(json!({"op":"view","file_sort_menu":false}));
  assert_eq!(v.state["view"]["file_sort_menu"], false);
  v.change(click("sort_menu", 1));
  assert_eq!(v.state["view"]["file_sort_menu"], true);
  v.change(click("sort_menu", 1));
  assert_eq!(v.state["view"]["file_sort_menu"], false);
  v.change(click("sort_menu", 1));
  v.change(click("sort_option", 5));
  assert_eq!(v.state["view"]["file_sort_menu"], false);
  order(&v, &["z.mp4", "sample.mp4"]);
  assert_eq!(v.state["source_ms"], 840);
  v.change(json!({"op":"view","file_mode":"list","media_pool_width":558,"inspector":false}));
  assert_eq!(
    v.state["view"]["file_list_columns"],
    json!(["name", "duration", "created", "size", "clips"])
  );
  v.change(click("sort_column", 5));
  order(&v, &["sample.mp4", "z.mp4"]);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "compares actual scroll bounds in a hidden viewer"]
fn file_order_scrolls_to_first_reveals_by_name_and_preserves_the_loaded_frame() {
  let (_dir, root) = folder();
  fixtures(&root);
  for i in 0..36 {
    fs::copy(
      root.join("media/sample.mp4"),
      root.join(format!("media/take-{i:02}.mp4")),
    )
    .unwrap();
  }
  let mut v = Viewer::launch(&root);
  let reveal = json!({"op":"files","action":"reveal"});
  v.reject(reveal.clone());
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":840}));
  v.change(json!({"op":"view","media_pool":true,"file_mode":"list","media_pool_width":302}));
  v.change(json!({"op":"marks","action":"set","start_ms":200,"end_ms":1600}));
  let visible = |s: &Value, row: u64| {
    let bounds = &s["view"]["file_rows"];
    let first = bounds["first"].as_u64().unwrap();
    let last = bounds["last"].as_u64().unwrap();
    assert!((first..=last).contains(&row), "Row {row} outside {bounds}");
    first
  };
  let stable = |v: &Viewer| {
    assert_eq!(v.state["files"]["source_file"], "sample.mp4");
    assert_eq!(v.state["source_ms"], 840);
    assert_eq!(v.state["range"], json!(200..1600));
  };
  v.change(sort("name", "desc"));
  assert_eq!(v.state["files"]["row"], 37);
  visible(&v.state, 1);
  stable(&v);
  let cursor = v.watch_cursor();
  v.change(json!({"op":"files","action":"test_click","button":"reveal_file","row":1}));
  visible(&v.state, 37);
  stable(&v);
  let found = v.watch_cursor();
  assert_ne!(found["view"], cursor["view"]);
  assert_eq!(found["playback"], cursor["playback"]);
  v.reject(json!({"op":"files","action":"reveal","source_file":"absent.mp4"}));
  v.change(json!({"op":"files","action":"reveal","source_file":"take-17.mp4"}));
  let top = visible(&v.state, 19);
  stable(&v);
  v.change(json!({"op":"view","file_mode":"grid"}));
  let grid = visible(&v.state, top);
  v.change(json!({"op":"view","file_mode":"list"}));
  visible(&v.state, grid);
  stable(&v);
  v.change(json!({"op":"files","action":"filter","scope":"unclipped","query":"take"}));
  assert!(v.state["files"]["row"].is_null());
  v.change(json!({"op":"view","media_pool":false}));
  assert!(v.state["view"]["file_rows"].is_null());
  v.change(reveal);
  assert_eq!(v.state["files"]["scope"], "all");
  assert_eq!(v.state["files"]["query"], "");
  assert_eq!(v.state["files"]["row"], 37);
  visible(&v.state, 37);
  stable(&v);
}

#[test]
#[ignore = "compares camera filename times with embedded UTC dates in an offscreen viewer"]
fn file_order_filename_time_is_independent_of_the_embedded_date() {
  let (_dir, root) = folder();
  fixtures(&root);
  let first = "z_20240101_090000.mp4";
  let second = "a_20240102_130000.mp4";
  recording(&root, first, "1", "2024-01-02T00:00:00Z");
  recording(&root, second, "2", "2024-01-01T03:00:00Z");

  let mut v = Viewer::launch(&root);
  v.change(json!({"op":"files","action":"open","source_file":second,"source_ms":440}));
  v.change(json!({"op":"marks","action":"set","start_ms":200,"end_ms":1200}));
  v.change(json!({"op":"view","file_tape":true,"file_mode":"list","media_pool":true,"media_pool_width":558,"inspector":false}));
  v.change(sort("created", "asc"));
  order(&v, &[second, first, "sample.mp4"]);
  let old_tape = v.state["files"]["tape"]["id"].clone();
  let before = v.state.clone();

  v.change(sort("filename_time", "asc"));
  order(&v, &[first, second, "sample.mp4"]);
  let files = rows(&v);
  assert_eq!(files[0]["filename_time"], "2024-01-01 09:00:00");
  assert_eq!(files[1]["filename_time"], "2024-01-02 13:00:00");
  assert!(files[2]["filename_time"].is_null());
  assert_eq!(v.state["files"]["filename_time"], files[1]["filename_time"]);
  assert_eq!(v.state["files"]["created_ms"], 1704078000000_u64);
  assert_eq!(v.state["files"]["tape"]["tape_ms"], 1440);
  assert_eq!(
    v.state["view"]["file_list_columns"],
    json!(["name", "duration", "filename_time", "size", "clips"])
  );
  v.reject(json!({"op":"seek","tape_ms":1000,"if_file_tape":old_tape}));
  assert_eq!(v.state["source_ms"], before["source_ms"]);
  assert_eq!(v.state["range"], before["range"]);

  #[cfg(feature = "visual-tests")]
  {
    v.change(json!({"op":"files","action":"test_click","button":"sort_column","row":6}));
    order(&v, &[second, first, "sample.mp4"]);
    v.change(json!({"op":"files","action":"test_click","button":"sort_menu","row":1}));
    v.change(json!({"op":"files","action":"test_click","button":"sort_option","row":6}));
    order(&v, &[first, second, "sample.mp4"]);
    assert_eq!(v.state["source_ms"], before["source_ms"]);
    assert_eq!(v.state["range"], before["range"]);
  }
}
