use super::*;

fn setup(narrow: bool) -> (tempfile::TempDir, Viewer) {
  many_tabs(narrow, false)
}

fn many_tabs(narrow: bool, portable: bool) -> (tempfile::TempDir, Viewer) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  let manifest = root.join("project.json");
  let mut doc: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
  let sequences: Vec<_> = (1..=18)
    .map(|i| {
      json!({
        "sequence_id":format!("cut-{i:02}"),
        "name":format!("Hillside / Take {i:02}"),
        "file":"first.json",
      })
    })
    .collect();
  doc["sequences"] = json!(sequences);
  doc["default_sequence_id"] = json!("cut-18");
  fs::write(manifest, doc.to_string()).unwrap();
  if narrow {
    narrow_session(&root);
  }
  let file = if portable {
    documents::migrate(&root);
    "workspace/project.cutproj"
  } else {
    "project.json"
  };
  let v = Viewer::launch_with(&root, &["--project", file, "--resume"]);
  (dir, v)
}

fn visible(v: &Viewer, id: &str) -> bool {
  let visible = &v.state["view"]["sequence_tabs"]["visible"];
  visible.as_array().unwrap().contains(&json!(id))
}

fn check_active(v: &Viewer, id: &str) {
  assert_eq!(v.state["sequence_id"], id);
  assert!(
    visible(v, id),
    "Missing {id} from {:?}",
    v.state["view"]["sequence_tabs"]
  );
  assert!(v.state["view"]["sequence_tabs"]["menu"].is_null());
}

#[test]
#[ignore = "loads a project with more timeline tabs than the viewer can display"]
fn history_labels_keep_the_active_sequence_visible_in_a_narrow_window() {
  let (_dir, mut v) = many_tabs(true, true);
  let id = "cut-18";
  v.change(json!({"op":"project","action":"open","sequence_id":id}));
  check_active(&v, id);
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":320}]}));
  v.change(json!({"op":"history","action":"preview","sequence_id":id,"revision":1}));
  check_active(&v, id);
  v.change(json!({"op":"edit","action":"save","target_sequence":id}));
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  check_active(&v, id);
  v.change(json!({"op":"history","action":"resume","sequence_id":id}));
  check_active(&v, id);
}

#[test]
#[ignore = "loads a project with more timeline tabs than the viewer can display"]
fn menu_navigation_reveals_the_active_tab_and_keeps_edit_targets_separate() {
  let (_dir, mut v) = setup(false);
  check_active(&v, "cut-18");
  assert!(!visible(&v, "cut-01"));
  v.change(json!({"op":"seek","tape_ms":510}));
  let before = v.timeline();
  v.reject(json!({"op":"project","action":"menu","open":true,"sequence_id":"bad"}));
  v.change(json!({"op":"project","action":"menu","open":true,"sequence_id":"cut-02"}));
  assert_eq!(v.state["view"]["sequence_tabs"]["menu"], "cut-02");
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"project","action":"menu","open":false}));
  assert_eq!(v.state["tape_ms"], 510);
  v.change(json!({"op":"project","action":"next"}));
  check_active(&v, "cut-01");
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":320}]}));
  v.change(json!({"op":"project","action":"previous"}));
  check_active(&v, "cut-18");
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["tape_ms"], 510);
  assert_eq!(v.state["edit"]["draft_sequences"], json!(["cut-01"]));
  v.change(json!({"op":"project","action":"menu","open":true,"sequence_id":"cut-03"}));
  v.change(json!({"op":"project","action":"open","sequence_id":"cut-09","background":true}));
  assert_eq!(v.state["view"]["sequence_tabs"]["menu"], "cut-03");
  v.change(json!({"op":"project","action":"menu","open":false}));
  check_active(&v, "cut-18");
  v.change(json!({"op":"project","action":"open","sequence_id":"cut-09"}));
  check_active(&v, "cut-09");
  v.change(json!({"op":"project","action":"library"}));
  v.change(json!({"op":"project","action":"previous"}));
  check_active(&v, "cut-18");
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "clicks the timeline picker and navigates its scrolling list offscreen"]
fn keyboard_and_pointer_can_choose_the_first_and_last_timeline_in_a_narrow_window() {
  let (dir, mut v) = setup(true);
  let key = |control: &str| json!({"op":"test_monitor","control":control});
  check_active(&v, "cut-18");
  v.change(json!({"op":"seek","tape_ms":650}));
  v.change(key("sequence-menu"));
  assert_eq!(v.state["view"]["sequence_tabs"]["menu"], "cut-18");
  let check_menu = |v: &Viewer, at_end: bool| {
    let shot = v.call(json!({"op":"window_frame"}));
    let path = dir
      .path()
      .join("clips/.clip-review/ui-checks")
      .join(shot["data"]["file"].as_str().unwrap());
    let image = image::open(path).unwrap().into_rgb8();
    // GPUI downsamples the two-pixel underline over the tab background.
    // Check its teal hue and at least 75% coverage, even if the line
    // straddles rows. White text and a neutral border must both fail.
    let underline = |x, y| {
      let [r, g, b] = image.get_pixel(x, y).0.map(f32::from);
      let coverage = (g - 41.) / (214. - 41.);
      (0.75..=1.05).contains(&coverage)
        && (r - (37. + coverage * (115. - 37.))).abs() < 10.
        && (b - (46. + coverage * (206. - 46.))).abs() < 10.
    };
    // Moving the menu selection must leave the last timeline underlined.
    let width = image.width();

    assert!(
      (33..38).any(|y| { (width / 2..width - 80).any(|x| (x..x + 80).all(|i| underline(i, y))) })
    );
    // Locate the menu by the highlighted row. The preceding library tools
    // can change width without changing where the thumb sits in the menu.
    let row_y = if at_end { 388 } else { 77 };
    let edge = (48..width - 8)
      .rev()
      .find(|&x| (x - 48..x).all(|i| image.get_pixel(i, row_y).0 == [0x23, 0x3f, 0x41]))
      .expect("Selected timeline row is visible");
    // The thumb moves between ends even when the keyboard wraps across pages.
    let thumb = |y| {
      (edge - 8..edge + 8).any(|x| {
        (y..y + 32).all(|i| {
          image
            .get_pixel(x, i)
            .0
            .into_iter()
            .zip([0x71, 0x81, 0x8c])
            .all(|(a, b)| a.abs_diff(b) < 24)
        })
      })
    };
    assert_eq!((thumb(84), thumb(336)), (!at_end, at_end));
  };
  check_menu(&v, true);
  v.change(key("key-down"));
  assert_eq!(v.state["view"]["sequence_tabs"]["menu"], "cut-01");
  check_menu(&v, false);
  assert_eq!(v.state["tape_ms"], 650);
  v.change(key("key-escape"));
  check_active(&v, "cut-18");
  v.change(json!({"op":"project","action":"next"}));
  check_active(&v, "cut-01");
  v.change(key("key-previous-sequence"));
  check_active(&v, "cut-18");
  v.reject(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":360}]}));
  v.change(key("sequence-menu"));
  v.change(key("key-home"));
  v.change(key("sequence-choice"));
  check_active(&v, "cut-01");
  v.change(key("key-previous-sequence"));
  check_active(&v, "cut-18");
  assert_eq!(v.state["tape_ms"], 650);
  v.change(key("key-next-sequence"));
  check_active(&v, "cut-01");
  v.change(key("sequence-menu"));
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":1479}));
  assert!(v.state["view"]["sequence_tabs"]["menu"].is_null());
  v.change(key("sequence-menu"));
  v.change(key("key-end"));
  assert_eq!(v.state["view"]["sequence_tabs"]["menu"], "cut-18");
  v.change(key("key-enter"));
  check_active(&v, "cut-18");
  assert_eq!(v.state["tape_ms"], 650);
  v.change(json!({"op":"files","action":"open"}));
  assert_eq!(v.state["source_ms"], 1479);
}
