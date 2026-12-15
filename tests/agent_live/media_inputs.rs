use super::*;

fn project() -> (tempfile::TempDir, PathBuf) {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  documents::migrate(&root);
  (folder, root)
}

fn photo(path: &Path, color: [u8; 3]) {
  image::RgbImage::from_pixel(90, 160, image::Rgb(color))
    .save(path)
    .unwrap();
}

fn prepare(v: &mut Viewer, id: &Value) {
  v.change(json!({"op":"assets","action":"prepare","asset_id":id}));
  assert_eq!(v.state["assets"]["ready"], true, "{}", v.state["assets"]);
  assert_eq!(v.state["assets"]["selected"]["asset_id"], *id);
}

fn render(v: &mut Viewer, root: &Path) {
  let job = v.change(
    json!({"op":"render","action":"export","width":320,"output":"finished.mp4","hardware":false}),
  );
  let deadline = Instant::now() + Duration::from_secs(25);
  loop {
    let reply = v.call(json!({"op":"render","action":"status","id":job["id"]}));
    match reply["data"]["status"].as_str() {
      Some("completed") => break,
      Some("running") if Instant::now() < deadline => thread::sleep(Duration::from_millis(40)),
      _ => panic!("Render did not finish. {}", reply["data"]),
    }
  }
  let output = root.join("clips/.clip-review/renders/finished.mp4");
  let decode = |args: &[&str]| {
    let data = Command::new(env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into()))
      .args(["-nostdin", "-v", "error", "-i"])
      .arg(&output)
      .args(args)
      .arg("pipe:1")
      .output()
      .unwrap();
    assert!(
      data.status.success(),
      "{}",
      String::from_utf8_lossy(&data.stderr)
    );
    data.stdout
  };
  let image = decode(&[
    "-ss",
    "0.35",
    "-an",
    "-frames:v",
    "1",
    "-pix_fmt",
    "rgb24",
    "-f",
    "rawvideo",
  ]);
  let pixel = |x: usize| &image[(320 * 90 + x) * 3..(320 * 90 + x + 1) * 3];
  assert!(
    pixel(160)[0] > 210 && pixel(160)[1] < 35,
    "{:?}",
    pixel(160)
  );
  assert!(
    pixel(20).iter().all(|c| *c < 20),
    "Portrait must fit the frame"
  );
  let audio = decode(&["-vn", "-ac", "1", "-ar", "48000", "-f", "s16le"]);
  let peak = |range: std::ops::Range<usize>| {
    audio[range]
      .as_chunks::<2>()
      .0
      .iter()
      .map(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs())
      .max()
      .unwrap()
  };
  assert!(peak(0..8000) < 50);
  assert!(peak(24000..50000) > 500);
  assert!((audio.len() as i64 - 1440 * 96).abs() < 5000);
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn media_inputs_project_import_timeline_export_and_portable_reopen() {
  let (_folder, root) = project();
  let photo_path = root.join("media/portrait.png");
  photo(&photo_path, [250, 0, 0]);
  fs::copy(root.join("score.wav"), root.join("media/beat.WAV")).unwrap();
  let external = root.join("outside.wav");
  fs::copy(root.join("score.wav"), &external).unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  assert_eq!(v.state["assets"]["total"], 2);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  let before = v.timeline();
  let head = v.state["edit"]["history"]["head"].clone();
  let cursor = v.watch_cursor();
  v.change(json!({"op":"assets","action":"import","paths":[external]}));
  assert_eq!(v.state["assets"]["total"], 3, "{}", v.state["assets"]);
  assert_ne!(v.watch_cursor()["view"], cursor["view"]);
  let song = v.state["assets"]["imported_ids"][0].clone();
  let list = v.call(json!({"op":"assets","action":"list"}))["data"].take();
  assert!(!list.to_string().contains(root.to_str().unwrap()));
  assert_eq!(list["assets"][0]["kind"], "audio");
  let still = list["assets"][2]["asset_id"].clone();
  v.change(json!({"op":"assets","action":"import","paths":[external]}));
  assert_eq!(v.state["assets"]["total"], 3);
  fs::remove_file(external).unwrap();
  prepare(&mut v, &still);
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["edit"]["history"]["head"], head);
  for bad in [
    json!({"op":"assets","action":"insert_image","asset_id":still,"duration_ms":0}),
    json!({"op":"assets","action":"insert_image","asset_id":still,"duration_ms":60001}),
    json!({"op":"assets","action":"insert_image","asset_id":still,"duration_ms":500,"shot_id":"first-shot-id"}),
    json!({"op":"assets","action":"insert_image","asset_id":still,"duration_ms":500,"if_timeline":"stale"}),
    json!({"op":"assets","action":"set_music","asset_id":still}),
  ] {
    v.reject(bad);
  }
  let add = json!({"op":"assets","action":"insert_image","asset_id":still,"before_shot_id":"first-shot-id","shot_id":"title","duration_ms":600,"if_timeline":before["timeline_id"]});
  v.change(add);
  let inserted = v.timeline();
  assert_eq!(inserted["duration_ms"], 1440);
  assert_eq!(inserted["shots"][0]["kind"], "image");
  assert_eq!(v.state["shot_id"], "title");
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"redo"}));
  assert_eq!(v.timeline(), inserted);
  v.change(json!({"op":"assets","action":"insert_image","asset_id":still,"duration_ms":250}));
  assert_eq!(
    v.timeline()["shots"][2]["clip_id"],
    inserted["shots"][0]["clip_id"]
  );
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), inserted);
  v.change(json!({"op":"assets","action":"open"}));
  prepare(&mut v, &song);
  v.change(json!({"op":"assets","action":"seek","position_ms":350}));
  v.change(json!({"op":"assets","action":"play"}));
  thread::sleep(Duration::from_millis(80));
  v.change(json!({"op":"assets","action":"pause"}));
  assert!(v.state["assets"]["position_ms"].as_u64().unwrap() > 350);
  v.change(json!({"op":"assets","action":"close"}));
  assert_eq!(v.state["music"]["attached"], false);
  v.reject(json!({"op":"assets","action":"set_music","asset_id":song,"start_ms":1440}));
  v.change(json!({"op":"assets","action":"set_music","asset_id":song,"start_ms":150,"level":60}));
  assert_eq!(v.state["music"]["attached"], true);
  assert_eq!(v.state["music"]["start_ms"], 150);
  assert_eq!(v.state["music"]["level"], 60);
  v.change(json!({"op":"edit","action":"save"}));
  assert_eq!(
    v.call(json!({"op":"files","action":"list"}))["data"]["total"],
    1
  );
  render(&mut v, &root);
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  fs::remove_file(photo_path).unwrap();
  fs::rename(root.join("clips"), root.join("unavailable")).unwrap();
  fs::copy(root.join("workspace/second.cut"), root.join("isolated.cut")).unwrap();
  let mut restored = Viewer::launch_with(
    &root,
    &["--sequence", "isolated.cut", "--source-dir", "media"],
  );
  assert_eq!(restored.timeline(), inserted);
  assert_eq!(restored.state["music"]["file_name"], "outside.wav");
  assert_eq!(restored.state["music"]["level"], 60);
  restored.change(json!({"op":"seek","tape_ms":370}));
  assert_eq!(restored.state["shot_id"], "title");
  restored.change(json!({"op":"history","action":"verify","mode":"full","sequence_id":"second"}));
  let deadline = Instant::now() + Duration::from_secs(5);
  loop {
    let data =
      restored.call(json!({"op":"history","action":"list","sequence_id":"second"}))["data"].take();
    let check = &data["current"]["verification"];
    if check["status"] == "verified" && check["mode"] == "full" {
      assert_eq!(check["matched"], 2);
      break;
    }
    assert!(Instant::now() < deadline, "{check}");
    thread::sleep(Duration::from_millis(40));
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn media_inputs_buttons_preview_and_insert_on_the_selected_sequence() {
  let (_folder, root) = project();
  photo(&root.join("media/cover.png"), [0, 230, 60]);
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
  };
  click(&mut v, "assets-open");
  assert_eq!(v.state["assets"]["open"], true);
  click(&mut v, "asset-first");
  assert_eq!(v.state["assets"]["ready"], true, "{}", v.state["assets"]);
  let frame = v.capture();
  let center = frame.get_pixel(frame.width() * 2 / 3, frame.height() / 2);
  assert!(center[1] > 190 && center[0] < 30, "{center:?}");
  click(&mut v, "asset-shorter");
  assert_eq!(v.state["assets"]["image_duration_ms"], 2500);
  click(&mut v, "asset-after");
  assert_eq!(v.state["assets"]["open"], false);
  assert_eq!(v.timeline()["shots"][1]["end_ms"], 2500);
  assert_eq!(v.timeline()["shots"][1]["kind"], "image");
  assert_eq!(v.timeline()["shots"][2]["shot_id"], "cutaway");
  fs::copy(root.join("score.wav"), root.join("media/beat.wav")).unwrap();
  click(&mut v, "assets-open");
  click(&mut v, "assets-refresh");
  click(&mut v, "asset-first");
  assert_eq!(v.state["assets"]["selected"]["kind"], "audio");
  click(&mut v, "asset-play");
  assert_eq!(v.state["assets"]["playing"], true);
  click(&mut v, "asset-music");
  assert_eq!(v.state["assets"]["open"], false);
  assert_eq!(v.state["assets"]["playing"], false);
  assert_eq!(v.state["music"]["file_name"], "beat.wav");
  assert_eq!(v.state["music"]["solo"], false);
  assert_eq!(v.state["music"]["level"], 25);
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn media_inputs_background_target_and_same_name_imports_stay_distinct() {
  let (_folder, root) = project();
  let external = root.join("cover.png");
  photo(&external, [0, 210, 80]);
  photo(&root.join("media/cover.png"), [245, 0, 0]);
  fs::copy(root.join("score.wav"), root.join("media/sound.wav")).unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"seek","tape_ms":530}));
  let before = v.timeline();
  let original_music = v.state["music"].clone();
  v.change(json!({"op":"project","action":"open","sequence_id":"second","background":true}));
  let background =
    |v: &Viewer| v.call(json!({"op":"timeline","target_sequence":"second"}))["data"].take();
  let target = background(&v);
  v.change(json!({"op":"assets","action":"import","paths":[external]}));
  let imported = v.state["assets"]["imported_ids"][0].clone();
  let items = v.call(json!({"op":"assets","action":"list"}))["data"]["assets"].take();
  assert_eq!(items.as_array().unwrap().len(), 3);
  let local = &items
    .as_array()
    .unwrap()
    .iter()
    .find(|a| a["kind"] == "image" && a["imported"] == false)
    .unwrap()["asset_id"];
  assert_ne!(local, &imported);
  fs::remove_file(external).unwrap();
  for (index, id) in [local, &imported].into_iter().enumerate() {
    prepare(&mut v, id);
    assert_eq!(v.state["assets"]["selected"]["imported"], index == 1);
    let edit = json!({"op":"assets","action":"insert_image","target_sequence":"second","asset_id":id,"duration_ms":650,
      "if_timeline":background(&v)["timeline_id"]});
    v.change(edit.clone());
    v.reject(edit);
  }
  let after = background(&v);
  assert_ne!(target["timeline_id"], after["timeline_id"]);
  assert_eq!(after["duration_ms"], 2140);
  assert_ne!(after["shots"][1]["clip_id"], after["shots"][2]["clip_id"]);
  prepare(&mut v, &items[2]["asset_id"]);
  v.change(json!({"op":"assets","action":"set_music","target_sequence":"second","asset_id":items[2]["asset_id"],"start_ms":-100}));
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["tape_ms"], 530);
  assert_eq!(v.state["music"], original_music);
  assert_eq!(v.timeline(), before);
  assert_eq!(
    v.call(json!({"op":"music","target_sequence":"second"}))["data"]["start_ms"],
    -100
  );
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  assert_eq!(v.timeline(), after);
  assert_eq!(v.state["music"]["file_name"], "sound.wav");
  v.change(json!({"op":"seek","tape_ms":0}));
  v.call(json!({"op":"transport","action":"play"}));
  let end = until(&v, |s| {
    s["playing"] == false && s["tape_ms"].as_u64().unwrap_or(0) > 2080
  });
  assert_eq!(end["shot_id"], after["shots"][2]["shot_id"]);
}
