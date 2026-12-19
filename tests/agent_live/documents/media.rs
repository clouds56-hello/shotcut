use super::*;

fn two_sources(root: &Path) {
  project_fixtures(root);
  let path = root.join("clips/intro.json");
  let mut clip: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
  clip["source_file"] = json!("sky.mp4");
  fs::write(&path, serde_json::to_vec(&clip).unwrap()).unwrap();
  let sky = root.join("media/sky.mp4");
  let status = Command::new(env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into()))
    .args([
      "-nostdin",
      "-v",
      "error",
      "-f",
      "lavfi",
      "-i",
      "color=c=blue:s=160x90:r=25:d=2",
      "-an",
      "-c:v",
      "libx264",
      "-g",
      "1",
    ])
    .arg(&sky)
    .status()
    .unwrap();
  assert!(status.success());
  migrate(root);
}

fn verify(v: &mut Viewer, mode: &str) -> Value {
  v.call(json!({"op":"history","action":"verify","sequence_id":"first","mode":mode}));
  let deadline = Instant::now() + Duration::from_secs(8);
  loop {
    let mut result = v.call(json!({"op":"history","action":"list","sequence_id":"first"}));
    let report = result["data"]["current"]["verification"].take();
    if report["status"] != "running" {
      v.state = v.call(json!({"op":"wait"}))["state"].take();
      return report;
    }
    assert!(Instant::now() < deadline);
    thread::sleep(Duration::from_millis(35));
  }
}

#[test]
#[ignore = "checks live camera relinking and a frame export using a hidden native viewer"]
fn media_verification_relinks_a_returning_source_without_reopening_the_edit() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  two_sources(&root);
  let sky = root.join("media/sky.mp4");
  let unavailable = root.join("missing.mp4");
  fs::rename(&sky, &unavailable).unwrap();
  let mut viewer = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  viewer.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let before = viewer.timeline();
  assert_eq!(
    viewer.state["edit"]["history"]["verification"]["status"],
    "offline"
  );
  assert_eq!(verify(&mut viewer, "quick")["status"], "failed");
  viewer.call(json!({"op":"seek","tape_ms":500}));
  viewer.state = viewer.call(json!({"op":"wait"}))["state"].take();
  assert_eq!(viewer.state["media"], "failed");
  assert_eq!(viewer.state["tape_ms"], 500);
  // A file at the original path with exactly the right size is insufficient.
  fs::write(
    &sky,
    vec![0; fs::metadata(&unavailable).unwrap().len() as usize],
  )
  .unwrap();
  assert_eq!(verify(&mut viewer, "quick")["status"], "failed");
  assert_eq!(viewer.state["media"], "failed");
  fs::rename(&unavailable, root.join("media/returned.mp4")).unwrap();
  let verified = verify(&mut viewer, "full");
  assert_eq!(verified["status"], "verified");
  assert_eq!(verified["matched"], 2);
  assert_eq!(verified["relinked"], 1);
  assert_eq!(viewer.state["media"], "ready");
  assert_eq!(viewer.state["shot_id"], "cutaway");
  assert_eq!(viewer.state["tape_ms"], 500);
  let frame = scene::render(&mut viewer, &root, "returned.png", 500);
  let [r, g, b] = frame.get_pixel(75, 45).0;
  assert!(r < 16 && g < 16 && b > 230);
  assert_eq!(viewer.timeline()["timeline_id"], before["timeline_id"]);
  assert_eq!(viewer.state["edit"]["history"]["head"], 1);
  assert_eq!(viewer.state["edit"]["draft_sequences"], json!([]));
}

#[test]
#[ignore = "checks a renamed source across a second monitor, parked edit and file browser"]
fn media_verification_relinks_shared_recordings_and_preserves_marks() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  two_sources(&root);
  let original = root.join("media/sample.mp4");
  let moved = root.join("media/recovered.mp4");
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"seek","tape_ms":120}));
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  v.change(json!({"op":"seek","tape_ms":360}));
  let before = v.timeline();
  v.change(json!({"op":"source_viewer","action":"load","clip_id":"middle","source_ms":1200}));
  v.change(json!({"op":"source_viewer","action":"in"}));
  fs::rename(&original, &moved).unwrap();
  let check = verify(&mut v, "quick");
  assert_eq!(check["relinked"], 1, "{check}");
  assert_eq!(v.state["sequence_id"], "second");
  assert_eq!(v.state["tape_ms"], 360);
  assert_eq!(v.timeline()["timeline_id"], before["timeline_id"]);
  assert_eq!(v.state["source_viewer"]["source_file"], "recovered.mp4");
  assert_eq!(v.state["source_viewer"]["in_ms"], 1200);
  assert_eq!(v.state["source_viewer"]["source_ms"], 1200);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(v.state["tape_ms"], 120);
  v.change(json!({"op":"files","action":"open","source_file":"recovered.mp4","source_ms":1360}));
  v.change(json!({"op":"marks","action":"set","start_ms":1360,"end_ms":1800}));
  fs::rename(&moved, &original).unwrap();
  let check = verify(&mut v, "full");
  assert_eq!(check["relinked"], 1, "{check}");
  assert_eq!(v.state["files"]["source_file"], "sample.mp4");
  assert_eq!(v.state["source_ms"], 1360);
  assert_eq!(v.state["range"], json!(1360..1800));
  assert_eq!(v.state["edit"]["draft_sequences"], json!([]));
}

#[test]
#[ignore = "checks candidate clips and same-name source recovery without touching the project"]
fn media_verification_relinks_offline_candidates_and_restores_the_requested_picture() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  two_sources(&root);
  let mut candidate: Value =
    serde_json::from_slice(&fs::read(root.join("clips/middle.json")).unwrap()).unwrap();
  candidate["segment_id"] = json!("unused");
  fs::write(
    root.join("clips/unused.json"),
    serde_json::to_vec(&candidate).unwrap(),
  )
  .unwrap();
  let original = root.join("media/sample.mp4");
  fs::rename(&original, root.join("media/moved.mp4")).unwrap();
  let sky = root.join("media/sky.mp4");
  let offline = root.join("offline.mp4");
  fs::rename(&sky, &offline).unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"source_viewer","action":"load","clip_id":"unused","source_ms":1200}));
  assert_eq!(v.state["source_viewer"]["source_file"], "moved.mp4");
  assert_eq!(v.state["source_viewer"]["ready"], true);
  v.call(json!({"op":"source_viewer","action":"load","clip_id":"intro","source_ms":520}));
  let before = v.call(json!({"op":"wait"}));
  assert_eq!(before["state"]["source_viewer"]["ready"], false);
  fs::rename(&offline, &sky).unwrap();
  let report = verify(&mut v, "quick");
  assert_eq!(report["relinked"], 1, "{report}");
  assert_eq!(v.state["source_viewer"]["ready"], true);
  assert_eq!(v.state["source_viewer"]["source_file"], "sky.mp4");
  assert_eq!(v.state["source_viewer"]["source_ms"], 520);
  assert_eq!(v.state["tape_ms"], 0);
  let unchanged = verify(&mut v, "quick");
  assert!(unchanged.get("relinked").is_none(), "{unchanged}");
  assert_eq!(v.state["source_viewer"]["source_ms"], 520);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks live layered preview and render after a camera file changes name"]
fn media_verification_relinks_a_layer_without_saving_a_preview_override() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  two_sources(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"overlay"},
    {"action":"insert","track":"overlay","placement":{"id":"sky","start_ms":0,"end_ms":800,
      "source":{"kind":"clip","clip_id":"intro"}}}
  ]}));
  v.change(json!({"op":"seek","tape_ms":240}));
  v.change(json!({"op":"view","preview_visibility":{"tracks":{"primary":false}}}));
  let visibility = v.state["view"]["preview_visibility"].clone();
  let before = v.timeline();
  let head = v.state["edit"]["history"]["head"].clone();
  fs::rename(root.join("media/sky.mp4"), root.join("media/above.mp4")).unwrap();
  assert_eq!(verify(&mut v, "full")["relinked"], 1);
  assert_eq!(
    v.state["edit"]["history"]["verification"]["status"],
    "changed"
  );
  assert_eq!(v.state["tape_ms"], 240);
  assert_eq!(v.state["media"], "ready");
  assert_eq!(v.state["view"]["preview_visibility"], visibility);
  let window = v.capture();
  let w = &v.state["view"]["panel_widths"];
  let x = w["media_pool"].as_u64().unwrap() + w["viewer"].as_u64().unwrap() / 2;
  let y = (play_button_y(&v, &window) + 80) / 2;
  let [r, g, b] = window.get_pixel(x as u32, y).0;
  assert!(r < 16 && g < 16 && b > 230, "program {r} {g} {b}");
  let [r, g, b] = scene::render(&mut v, &root, "overlay.png", 360)
    .get_pixel(160, 90)
    .0;
  assert!(r < 16 && g < 16 && b > 230, "render {r} {g} {b}");
  assert_eq!(v.timeline()["timeline_id"], before["timeline_id"]);
  assert_eq!(v.state["edit"]["history"]["head"], head);
  assert_eq!(v.state["edit"]["draft_sequences"], json!(["second"]));
}
