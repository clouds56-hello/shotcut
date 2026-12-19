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

#[test]
#[ignore = "positions the tape with the agent while keeping the paused picture"]
fn view_start_pans_only_the_active_tape_and_respects_the_fixed_playhead() {
  let (_dir, mut v) = setup();
  assert_eq!(
    v.call(json!({"op":"capabilities"}))["data"]["tape_viewport_start_ms"],
    true
  );
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let original = v.timeline();
  let before = v.watch_cursor();
  let window = json!({"op":"view","viewport_start_ms":340,"viewport_span_ms":1000});
  v.change(window.clone());
  assert_eq!(v.state["view"]["viewport"], json!(340..1340));
  assert_eq!(v.state["tape_ms"], 0);
  let after = v.watch_cursor();
  assert_eq!(after["playback"], before["playback"]);
  assert_ne!(after["view"], before["view"]);
  v.change(zoom("toggle_fit"));
  v.change(zoom("toggle_fit"));
  assert_eq!(v.state["view"]["viewport"], json!(340..1340));
  v.change(json!({"op":"view","viewport_start_ms":1250}));
  assert_eq!(v.state["view"]["viewport"], json!(360..1360));
  v.reject(json!({"op":"view","viewport_start_ms":1360}));
  v.reject(json!({"op":"view","viewport_start_ms":1,"zoom":"center"}));
  v.change(json!({"op":"view","fixed_playhead":true}));
  v.reject(window);
  v.change(json!({"op":"view","viewport_start_ms":250,"fixed_playhead":false}));
  assert_eq!(v.state["view"]["viewport"], json!(250..1250));
  assert_eq!(v.timeline(), original);
  v.change(json!({"op":"project","action":"library"}));
  v.change(json!({"op":"view","source_tape":false}));
  v.reject(json!({"op":"view","viewport_start_ms":0}));
  v.change(
    json!({"op":"view","source_tape":true,"viewport_start_ms":1500,"viewport_span_ms":1200}),
  );
  assert_eq!(v.state["view"]["viewport"], json!(1500..2700));
  v.change(zoom("center"));
  assert_eq!(v.state["view"]["viewport"], json!(0..1200));
}

#[test]
#[ignore = "inspects the same ranges as the overview without changing active media"]
fn center_requests_use_the_current_clock_and_preserve_the_last_detail_scale() {
  let (_dir, mut v) = setup();
  let caps = v.call(json!({"op":"capabilities"}));
  assert_eq!(caps["data"]["viewport_center_ms"], true);
  assert_eq!(caps["data"]["file_tape_center_ms"], true);
  let center = |time| json!({"op":"view","viewport_center_ms":time});
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(center(680));
  assert_eq!(v.state["view"]["viewport"], json!(97..1263));
  v.change(center(680));
  assert_eq!(v.state["view"]["viewport"], json!(97..1263));
  v.change(json!({"op":"view","viewport_center_ms":660,"viewport_span_ms":1040}));
  assert_eq!(v.state["view"]["viewport"], json!(140..1180));
  v.change(zoom("fit"));
  v.change(center(800));
  assert_eq!(v.state["view"]["viewport"], json!(280..1320));
  v.reject(center(1360));
  v.reject(json!({"op":"view","viewport_center_ms":600,"viewport_start_ms":70}));
  v.reject(json!({"op":"view","viewport_center_ms":600,"zoom":"in"}));
  v.reject(json!({"op":"view","viewport_center_ms":600,"fixed_playhead":true}));
  assert_eq!(v.state["tape_ms"], 0);
  assert_eq!(v.state["view"]["viewport"], json!(280..1320));
  v.change(json!({"op":"project","action":"library"}));
  v.change(json!({"op":"view","source_tape":true,"viewport_center_ms":1500}));
  assert_eq!(v.state["view"]["viewport"], json!(634..2366));
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":740}));
  v.change(json!({"op":"view","file_tape":true}));
  v.change(json!({"op":"marks","action":"set","start_ms":200,"end_ms":970}));
  let marks = v.state["range"].clone();
  v.change(json!({"op":"files","action":"tape_view","center_ms":3000}));
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(1775..4224));
  assert_eq!(v.state["view"]["viewport"], json!(0..3000));
  v.reject(json!({"op":"files","action":"tape_view","center_ms":3000,"start_ms":1}));
  v.reject(json!({"op":"files","action":"tape_view","center_ms":6000}));
  v.reject(json!({"op":"files","action":"tape_view","center_ms":50,"span_ms":0}));
  v.change(center(2100));
  assert_eq!(v.state["view"]["viewport"], json!(1234..2966));
  v.reject(center(3000));
  v.change(json!({"op":"files","action":"tape_view","center_ms":5000,"span_ms":1600}));
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(4200..5800));
  assert_eq!(v.state["view"]["viewport"], json!(1234..2966));
  assert_eq!(v.state["source_ms"], 740);
  assert_eq!(v.state["range"], marks);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "clicks the overview and compares rendered views across zoom changes"]
fn overview_magnifies_without_changing_the_picture_or_shifting_transport() {
  let (_dir, mut v) = setup();
  let press = |control: &str| json!({"op":"test_monitor","control":control});
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"view","inspector":true,"media_pool":false,"inspector_width":250}));
  let before = v.capture();
  let pos = v.state["source_ms"].clone();
  v.change(press("tape-navigator"));
  let detail = v.capture();
  let y = play_button_y(&v, &before);
  assert_eq!(play_button_y(&v, &detail), y);
  // The first shot and the rest of the tape should both be visible at fit.
  // The same cut marks must survive zooming the tracks beneath the overview.
  let rail = (y + 52..y + 82)
    .find(|&row| {
      let matches = |x, [r, g, b]: [u8; 3]| {
        let [red, green, blue] = before.get_pixel(x, row).0;
        red.abs_diff(r) < 8 && green.abs_diff(g) < 8 && blue.abs_diff(b) < 8
      };
      (100..218).all(|x| matches(x, [0x47, 0x7d, 0x7a]))
        && (250..500).all(|x| matches(x, [0x39, 0x48, 0x55]))
    })
    .expect("The full overview disappeared or highlighted the wrong shot");
  for x in [236, 526] {
    for frame in [&before, &detail] {
      let green = |i| frame.get_pixel(i, rail)[1];
      let background = green(x - 6).min(green(x + 6));
      assert!((x - 3..=x + 3).any(|i| background.saturating_sub(green(i)) > 24));
    }
  }
  // The editing controls to the left of the zoom group must not shift
  // horizontally when the locator changes to a directional arrow.
  for row in y + 31..y + 52 {
    for x in 260..540 {
      assert_eq!(
        before.get_pixel(x, row),
        detail.get_pixel(x, row),
        "at {x},{row}"
      );
    }
  }
  assert_eq!(v.state["view"]["viewport"], json!(97..1263));
  assert_eq!(v.state["tape_ms"], 0);
  assert_eq!(v.state["source_ms"], pos);
  let drag = |px| json!({"op":"test_monitor","control":"tape-navigator","drag_px":px});
  v.change(drag(32));
  let start = v.state["view"]["viewport"]["start"].as_u64().unwrap();
  assert!((155..170).contains(&start));
  assert_eq!(v.state["view"]["viewport_span_ms"], 1166);
  v.change(drag(350));
  assert_eq!(v.state["view"]["viewport"], json!(194..1360));
  assert_eq!(v.state["tape_ms"], 0);
  assert_eq!(v.state["source_ms"], pos);
  v.change(press("playhead"));
  assert_eq!(v.state["view"]["viewport"], json!(0..1166));
  v.change(press("key-toggle-fit"));
  v.change(json!({"op":"view","fixed_playhead":true,"zoom":"frames"}));
  let fixed = v.capture();
  assert_eq!(play_button_y(&v, &fixed), y);
  v.change(press("tape-navigator"));
  assert_eq!(v.state["tape_ms"], 680);
  assert_eq!(v.state["view"]["fixed_playhead"], true);
  v.change(json!({"op":"project","action":"library"}));
  v.change(json!({"op":"view","source_tape":true,"zoom":"fit"}));
  let original = v.state["source_ms"].clone();
  v.change(press("tape-navigator"));
  assert_eq!(v.state["view"]["viewport"], json!(634..2366));
  assert_eq!(v.state["source_ms"], original);
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":740}));
  v.change(json!({"op":"view","file_tape":true}));
  let files = v.capture();
  v.change(press("tape-navigator"));
  let focused = v.capture();
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(1775..4224));
  assert_eq!(v.state["source_ms"], 740);
  assert_eq!(v.state["view"]["viewport"], json!(0..3000));
  assert_eq!(play_button_y(&v, &files), play_button_y(&v, &focused));
  v.change(press("file-tape-center"));
  assert_eq!(v.state["files"]["tape"]["viewport"], json!(0..2449));
  v.change(json!({"op":"view","viewport_start_ms":1900,"viewport_span_ms":1000}));
  v.change(press("show-file-time"));
  assert_eq!(v.state["view"]["viewport"], json!(240..1240));
  assert_eq!(v.state["source_ms"], 740);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "clicks the compact timeline and checks the monitor on a narrow screen"]
fn compact_timeline_seeks_without_changing_the_edit_or_track_zoom() {
  let (_dir, mut v) = setup();
  let press = |control: &str| json!({"op":"test_monitor","control":control});
  v.reject(json!({"op":"view","timeline_collapsed":true}));
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"view","inspector":true,"media_pool":false,"inspector_width":250,"zoom":"frames","snapping":false}));
  let before = v.timeline();
  let music = v.state["music"].clone();
  let height = play_button_y(&v, &v.capture());
  let span = v.state["view"]["viewport_span_ms"].clone();
  assert_eq!(v.state["view"]["timeline_collapsed"], false);
  v.change(press("timeline-panel-toggle"));
  assert_eq!(v.state["view"]["timeline_collapsed"], true);
  assert_eq!(v.state["tape_ms"], 0);
  assert!(play_button_y(&v, &v.capture()) > height + 80);
  assert_eq!(v.state["view"]["inspector"], true);
  assert_eq!(v.state["music"], music);
  v.change(press("tape-navigator"));
  assert_eq!(v.state["tape_ms"], 680);
  assert_eq!(v.state["shot_id"], "cutaway");
  assert_eq!(v.state["view"]["viewport_span_ms"], span);
  let drag = |px| json!({"op":"test_monitor","control":"tape-navigator","drag_px":px});
  v.change(drag(173));
  let end = v.state["tape_ms"].as_u64().unwrap();
  assert!(end > 950 && end < 1300, "{end}");
  v.change(press("key-t"));
  assert_eq!(v.state["view"]["timeline_collapsed"], false);
  assert_eq!(v.state["view"]["viewport_span_ms"], span);
  assert_eq!(v.state["tape_ms"], end);
  assert_eq!(play_button_y(&v, &v.capture()), height);
  v.change(json!({"op":"view","fixed_playhead":true,"timeline_collapsed":true}));
  v.change(press("tape-navigator"));
  assert_eq!(v.state["tape_ms"], 680);
  v.change(press("timeline-panel-toggle"));
  assert_eq!(v.state["view"]["timeline_collapsed"], false);
  assert_eq!(v.state["view"]["fixed_playhead"], true);
  assert_eq!(v.state["view"]["viewport_span_ms"], span);
  assert_eq!(v.timeline()["timeline_id"], before["timeline_id"]);
  assert_eq!(v.state["edit"]["draft_sequences"], json!([]));
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "routes compact scrubs to the cut while keeping the source, notes and cinema independent"]
fn compact_timeline_routes_only_the_sequence_clock_in_a_dual_viewer() {
  let (_dir, mut v) = setup();
  let click = |name| json!({"op":"test_monitor","control":name});
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  let before = v.timeline();
  v.change(json!({"op":"source_viewer","action":"load","clip_id":"middle","source_ms":1240}));
  v.change(json!({"op":"source_viewer","action":"in"}));
  v.change(json!({"op":"view","timeline_collapsed":true}));
  v.change(json!({"op":"notes","action":"panel","open":true}));
  v.change(click("tape-navigator"));
  assert_eq!(v.state["tape_ms"], 420);
  assert_eq!(v.state["source_viewer"]["source_ms"], 1240);
  assert_eq!(v.state["source_viewer"]["in_ms"], 1240);
  v.change(json!({"op":"view","cinema":true}));
  v.change(json!({"op":"view","cinema":false}));
  assert_eq!(v.state["view"]["timeline_collapsed"], true);
  assert_eq!(v.state["tape_ms"], 420);
  v.change(json!({"op":"notes","action":"panel","open":false}));
  v.change(click("key-t"));
  assert_eq!(v.state["view"]["timeline_collapsed"], false);
  assert_eq!(v.state["source_viewer"]["source_ms"], 1240);
  assert_eq!(v.timeline()["timeline_id"], before["timeline_id"]);
}
