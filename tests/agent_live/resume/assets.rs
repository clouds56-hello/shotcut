use super::*;

fn prepare(v: &mut Viewer, layout: &str, query: &str) {
  v.change(json!({"op":"assets","action":"open","layout":layout}));
  v.change(json!({"op":"assets","action":"search","query":query}));
  let list = v.call(json!({"op":"assets","action":"list","filtered":true}))["data"].take();
  assert_eq!(list["total"], 1);
  v.change(json!({"op":"assets","action":"prepare","asset_id":list["assets"][0]["asset_id"]}));
  assert_eq!(v.state["assets"]["ready"], true);
}

#[test]
#[ignore = "restores the actual image over the shot board without losing the video source"]
fn resume_image_dock_over_shot_board() {
  let (_dir, root) = fixture();
  let photo = root.join("media/title.png");
  image::RgbImage::from_pixel(160, 90, image::Rgb([0u8, 230, 60]))
    .save(&photo)
    .unwrap();
  let mut v = Viewer::launch_with(&root, ARGS);
  let before = documents(&root);
  v.change(json!({"op":"media_pool","action":"storyboard"}));
  v.change(json!({"op":"view","library_query":"cutaway"}));
  v.change(json!({"op":"seek","tape_ms":620}));
  v.change(json!({"op":"source_viewer","action":"match"}));
  v.change(json!({"op":"source_viewer","action":"mark_all"}));
  let board = v.state["view"]["storyboard"].clone();
  let source = v.state["source_viewer"].clone();
  assert_eq!(board["shot_id"], "cutaway");
  prepare(&mut v, "dock", "TitL image");
  v.change(json!({"op":"test_monitor","control":"asset-shorter"}));
  v.change(json!({"op":"assets","action":"focus","viewer":"timeline"}));
  assert_eq!(v.state["assets"]["image_duration_ms"], 2500);
  let assets = v.state["assets"].clone();
  let saved = snapshot(&v);
  assert_eq!(saved["workspace"]["assets"]["layout"], "dock");
  assert!(
    !saved["workspace"]["assets"]
      .to_string()
      .contains("title.png")
  );
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["assets"], assets);
  assert_eq!(v.state["tape_ms"], 620);
  assert!(v.state["view"]["storyboard"].is_null());
  assert_eq!(snapshot(&v)["workspace"], saved["workspace"]);
  v.change(json!({"op":"assets","action":"close"}));
  assert_eq!(v.state["view"]["storyboard"], board);
  assert_eq!(v.state["view"]["library_query"], "cutaway");
  assert_eq!(v.state["source_viewer"], source);
  let closed = snapshot(&v);
  assert!(closed["workspace"].get("assets").is_none());
  let v = reopen(v, &root, &closed, ARGS);
  assert_eq!(v.state["assets"]["open"], false);
  assert_eq!(v.state["view"]["storyboard"], board);
  // Same name and dimensions in a different file are not enough to select it.
  fs::remove_file(&photo).unwrap();
  image::RgbImage::from_pixel(160, 90, image::Rgb([250u8, 20, 60]))
    .save(&photo)
    .unwrap();
  let v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["assets"]["layout"], "dock");
  assert_eq!(v.state["assets"]["query"], "TitL image");
  assert!(v.state["assets"]["selected"].is_null());
  assert_eq!(v.state["assets"]["ready"], false);
  assert_eq!(v.state["tape_ms"], 620);
  assert!(before == documents(&root));
}

#[test]
#[ignore = "restores paused audio, filters and source focus in an open media browser"]
fn resume_audio_browser_with_paused_audition() {
  let (_dir, root) = fixture();
  fs::copy(root.join("score.wav"), root.join("media/song.wav")).unwrap();
  let mut v = Viewer::launch_with(&root, ARGS);
  let before = documents(&root);
  v.change(json!({"op":"project","action":"library"}));
  prepare(&mut v, "browser", "song audio");
  v.change(json!({"op":"assets","action":"seek","position_ms":470}));
  let saved = snapshot(&v);
  let mut v = reopen(v, &root, &saved, ARGS);
  assert_eq!(v.state["assets"]["layout"], "browser");
  assert_eq!(v.state["assets"]["focus"], "source");
  assert_eq!(v.state["assets"]["position_ms"], 470);
  assert_eq!(v.state["assets"]["playing"], false);
  assert_eq!(snapshot(&v)["workspace"], saved["workspace"]);
  v.change(json!({"op":"assets","action":"play"}));
  let running = snapshot(&v);
  let v = reopen(v, &root, &running, ARGS);
  assert_eq!(v.state["assets"]["playing"], false);
  assert_eq!(
    v.state["assets"]["position_ms"],
    running["workspace"]["assets"]["position_ms"]
  );
  assert_eq!(v.state["playing"], false);
  assert!(before == documents(&root));
}
