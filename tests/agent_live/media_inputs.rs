use super::*;

#[path = "media_inputs/clip_gain.rs"]
mod clip_gain;
#[path = "media_inputs/images.rs"]
mod images;
#[path = "media_inputs/music.rs"]
mod music;
#[path = "media_inputs/video.rs"]
mod video;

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

pub(super) fn completed_render(v: &Viewer, job: &Value) -> Value {
  let deadline = Instant::now() + Duration::from_secs(25);
  loop {
    let reply = v.call(json!({"op":"render","action":"status","id":job["id"]}));
    match reply["data"]["status"].as_str() {
      Some("completed") => {
        assert_eq!(reply["state"]["render"], reply["data"]);
        return reply["data"].clone();
      }
      Some("running") if Instant::now() < deadline => thread::sleep(Duration::from_millis(40)),
      _ => panic!("Render did not finish. {}", reply["data"]),
    }
  }
}

fn render(v: &mut Viewer, root: &Path) {
  let job = v.change(
    json!({"op":"render","action":"export","width":320,"output":"finished.mp4","hardware":false}),
  );
  let done = completed_render(v, &job);
  assert_eq!(done["kind"], "export");
  assert_eq!(done["is_current"], true);
  assert_eq!(done["range"]["end_ms"], v.timeline()["duration_ms"]);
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
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["music"]["attached"], false);
  assert_eq!(v.timeline(), inserted);
  v.change(json!({"op":"redo"}));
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
  let h = &restored.state["edit"]["history"]["head"];
  let changes = restored.call(
    json!({"op":"history","action":"diff","sequence_id":"second","from_revision":1,"revision":h}),
  );
  let changes = changes["data"]["changes"].to_string();
  assert!(
    changes.contains("A2") && changes.contains("title"),
    "{changes}"
  );
  assert!(!changes.contains("outside.wav"), "{changes}");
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
  assert_eq!(v.state["assets"]["layout"], "dock");
  assert_eq!(v.state["assets"]["focus"], "source");
  click(&mut v, "asset-first");
  assert_eq!(v.state["assets"]["ready"], true, "{}", v.state["assets"]);
  // The timeline must still display a picture while the source pane
  // contains the selected portrait.
  let frame = v.capture();
  let layout = &v.state["view"]["panel_widths"];
  let pool = layout["media_pool"].as_u64().unwrap() as u32;
  let viewer = layout["viewer"].as_u64().unwrap() as u32;
  let x = pool + viewer / 4;
  let image_rows = (0..frame.height())
    .filter(|&y| {
      let p = frame.get_pixel(x, y);
      p[1] > 190 && p[0] < 30 && p[2] < 100
    })
    .count();
  assert!(image_rows > 80, "{image_rows} at {x}");
  assert!(v.state["view"]["viewer_region"].is_array());
  click(&mut v, "assets-layout");
  assert_eq!(v.state["assets"]["layout"], "browser");
  let frame = v.capture();
  let center = frame.get_pixel(frame.width() * 2 / 3, frame.height() / 2);
  assert!(center[1] > 190 && center[0] < 30, "{center:?}");
  click(&mut v, "assets-layout");
  assert_eq!(v.state["assets"]["layout"], "dock");
  click(&mut v, "asset-shorter");
  assert_eq!(v.state["assets"]["image_duration_ms"], 2500);
  click(&mut v, "asset-after");
  assert_eq!(v.state["assets"]["focus"], "timeline");
  assert_eq!(v.timeline()["shots"][1]["end_ms"], 2500);
  assert_eq!(v.timeline()["shots"][1]["kind"], "image");
  assert_eq!(v.timeline()["shots"][1]["shot_id"], "cover-1");
  assert_eq!(v.timeline()["shots"][2]["shot_id"], "cutaway");
  fs::copy(root.join("score.wav"), root.join("media/beat.wav")).unwrap();
  click(&mut v, "assets-refresh");
  click(&mut v, "asset-first");
  assert_eq!(v.state["assets"]["selected"]["kind"], "audio");
  assert_eq!(v.state["assets"]["focus"], "source");
  click(&mut v, "asset-play");
  assert_eq!(v.state["assets"]["playing"], true);
  click(&mut v, "asset-music");
  assert_eq!(v.state["assets"]["layout"], "dock");
  assert_eq!(v.state["assets"]["playing"], false);
  assert_eq!(v.state["music"]["file_name"], "beat.wav");
  assert_eq!(v.state["music"]["solo"], false);
  assert_eq!(v.state["music"]["level"], 25);
  click(&mut v, "assets-close");
  assert_eq!(v.state["assets"]["open"], false);
  let photo_id = v.timeline()["shots"][1]["clip_id"].clone();
  let clips = v.call(json!({"op":"clips"}))["data"]["clips"].take();
  let photo = clips
    .as_array()
    .unwrap()
    .iter()
    .find(|c| c["clip_id"] == photo_id)
    .unwrap();
  assert_eq!(photo["kind"], "image");
  assert_eq!(photo["max_hold_ms"], 60000);
  assert_eq!(photo.get("image_quality"), Some(&Value::Null));
  v.change(json!({"op":"view","zoom":"fit"}));
  // The portrait stays about 24 px wide in the 62 px track. Filmstrip
  // repeats the cached portrait while Head and Tail keeps a single copy.
  for mode in ["filmstrip", "head_tail", "none"] {
    v.change(json!({"op":"view","timeline_thumbnails":mode,"video_height":62,"curves":false}));
    let frame = v.capture();
    let green_widths = (frame.height() - 175..frame.height())
      .map(|y| {
        let mut runs = Vec::new();
        let mut width = 0;
        for x in frame.width() / 6..frame.width() * 7 / 10 {
          let p = frame.get_pixel(x, y);
          if p[0] < 20 && p[1] > 190 && (40..85).contains(&p[2]) {
            width += 1;
          } else if width > 0 {
            runs.push(width);
            width = 0;
          }
        }
        if width > 0 {
          runs.push(width);
        }
        runs
      })
      .max_by_key(|runs| runs.iter().sum::<u32>())
      .unwrap();
    let portraits = green_widths
      .iter()
      .filter(|w| (18..=30).contains(*w))
      .count();
    match mode {
      "filmstrip" => assert!(portraits >= 2, "{green_widths:?}"),
      "head_tail" => assert_eq!(portraits, 1, "{green_widths:?}"),
      _ => assert!(green_widths.is_empty(), "{green_widths:?}"),
    }
  }
  v.change(json!({"op":"media_pool","action":"test_menu","shot_id":"cover-1"}));
  click(&mut v, "key-up");
  assert_eq!(v.state["view"]["source_menu"]["highlighted"], "clips");
  click(&mut v, "find-pool-clip");
  assert_eq!(v.state["view"]["library_reveal"]["clip_id"], photo_id);
  click(&mut v, "pool-back");
  v.change(json!({"op":"project","action":"library"}));
  v.change(json!({"op":"filter","score":4}));
  assert_eq!(v.state["visible_count"], 3);
  v.change(json!({"op":"filter","query":"cover"}));
  assert_eq!(v.state["visible_count"], 1);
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
  assert_eq!(after["shots"][1]["shot_id"], "cover-1");
  assert_eq!(after["shots"][2]["shot_id"], "cover-2");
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
  for index in [1, 2] {
    let shot = &after["shots"][index];
    v.reject(
      json!({"op":"media_pool","action":"reveal","shot_id":shot["shot_id"],"destination":"files"}),
    );
    v.change(json!({"op":"media_pool","action":"reveal","shot_id":shot["shot_id"]}));
    assert_eq!(
      v.state["view"]["library_reveal"]["clip_id"],
      shot["clip_id"]
    );
    assert!(v.state["view"]["library_reveal"]["row"].is_number());
    v.change(json!({"op":"media_pool","action":"back"}));
  }
  v.change(json!({"op":"seek","tape_ms":0}));
  v.call(json!({"op":"transport","action":"play"}));
  let end = until(&v, |s| {
    s["playing"] == false && s["tape_ms"].as_u64().unwrap_or(0) > 2080
  });
  assert_eq!(end["shot_id"], after["shots"][2]["shot_id"]);
}

#[test]
#[ignore = "checks input selection, layout and audio placement through the local socket"]
fn media_inputs_dock_is_transient_and_filters_do_not_change_the_video_pool() {
  let (_folder, root) = project();
  photo(&root.join("media/cover.png"), [0, 230, 60]);
  fs::copy(root.join("score.wav"), root.join("media/winter.wav")).unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  let open = json!({"op":"assets","action":"open"});
  let close = json!({"op":"assets","action":"close"});
  let focus = json!({"op":"assets","action":"focus","viewer":"timeline"});
  let caps = v.call(json!({"op":"capabilities"}))["data"].take();
  assert_eq!(caps["assets_layouts"], json!(["dock", "browser"]));
  assert_eq!(caps["assets_align_playheads"], true);
  v.reject(json!({"op":"assets","action":"open","layout":"dock"}));
  v.change(open.clone());
  assert_eq!(v.state["assets"]["layout"], "browser");
  v.reject(focus.clone());
  v.change(close.clone());
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"view","library_query":"intro","library_scope":"all","media_pool":false}));
  v.change(json!({"op":"seek","tape_ms":500}));
  v.change(json!({"op":"source_viewer","action":"match"}));
  v.change(json!({"op":"source_viewer","action":"mark_all"}));
  v.change(json!({"op":"source_viewer","action":"focus","viewer":"source"}));
  let original = v.state.clone();
  let before = v.timeline();
  v.change(open.clone());
  assert_eq!(v.state["assets"]["layout"], "dock");
  assert_eq!(v.state["view"]["visible_panels"]["media_pool"], true);
  assert!(v.state["view"]["library_rows"].is_null());
  assert_eq!(v.state["source_viewer"]["visible"], false);
  v.reject(json!({"op":"source_viewer","action":"play"}));
  v.change(focus);
  assert_eq!(v.state["assets"]["focus"], "timeline");
  v.reject(json!({"op":"assets","action":"search","query":"bad\nquery"}));
  v.change(json!({"op":"assets","action":"search","query":"wiNT audio"}));
  assert_eq!(v.state["assets"]["matches"], 1);
  assert_eq!(
    v.call(json!({"op":"assets","action":"list"}))["data"]["total"],
    2
  );
  let found = v.call(json!({"op":"assets","action":"list","filtered":true}))["data"].take();
  assert_eq!(found["total"], 1);
  assert_eq!(found["assets"][0]["file_name"], "winter.wav");
  let id = found["assets"][0]["asset_id"].clone();
  prepare(&mut v, &id);
  v.change(json!({"op":"assets","action":"seek","position_ms":750}));
  v.change(json!({"op":"assets","action":"play"}));
  let align = json!({"op":"assets","action":"set_music","asset_id":id,"align_playheads":true});
  v.reject(align.clone());
  v.change(close.clone());
  assert_eq!(v.state["assets"]["playing"], false);
  assert_eq!(
    v.state["view"]["visible_panels"],
    original["view"]["visible_panels"]
  );
  assert_eq!(v.state["view"]["library_query"], "intro");
  assert_eq!(v.state["source_viewer"], original["source_viewer"]);
  assert_eq!(v.state["tape_ms"], original["tape_ms"]);
  assert_eq!(v.state["music"], original["music"]);
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"assets","action":"seek","position_ms":750}));
  let mut invalid = align.clone();
  invalid["start_ms"] = json!(0);
  v.reject(invalid);
  v.change(json!({"op":"project","action":"open","sequence_id":"second","background":true}));
  let mut other = align.clone();
  other["target_sequence"] = json!("second");
  assert_eq!(v.change(other)["start_ms"], -750);
  assert_eq!(v.state["music"], original["music"]);
  v.reject(align.clone());
  let mut align = align;
  align["target_sequence"] = json!("first");
  assert_eq!(v.change(align)["start_ms"], -250);
  assert_eq!(v.state["music"]["start_ms"], -250);
  v.change(open.clone());
  v.change(json!({"op":"view","library_scope":"in_cut"}));
  assert_eq!(v.state["assets"]["open"], false);
  v.change(open);
  v.change(json!({"op":"project","action":"library"}));
  assert_eq!(v.state["assets"]["open"], false);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks the focus and waveform in an offscreen media dock"]
fn media_inputs_dock_routes_keys_and_aligns_scrubbed_audio() {
  let (_folder, root) = project();
  photo(&root.join("media/cover.png"), [0, 230, 60]);
  fs::copy(root.join("score.wav"), root.join("media/winter.wav")).unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  let click = |id: &str| json!({"op":"test_monitor","control":id});
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"seek","tape_ms":440}));
  let before = v.timeline();
  let music = v.state["music"].clone();
  v.change(click("assets-open"));
  v.change(click("key-down"));
  assert_eq!(v.state["assets"]["selected"]["kind"], "image");
  v.change(click("key-delete"));
  v.change(click("key-transition"));
  v.change(click("key-mark-in"));
  assert!(v.state["timeline_marks"].is_null());
  v.change(click("key-down"));
  assert_eq!(v.state["assets"]["selected"]["kind"], "audio");
  v.change(click("key-space"));
  assert_eq!(v.state["assets"]["playing"], true);
  v.change(json!({"op":"test_monitor","control":"asset-wave","drag_px":-42}));
  let at = v.state["assets"]["position_ms"].as_i64().unwrap();
  assert!((500..1450).contains(&at), "{at}");
  assert_eq!(v.state["assets"]["playing"], false);
  v.change(click("key-right"));
  assert_eq!(v.state["assets"]["position_ms"], at + 100);
  assert_eq!(v.state["tape_ms"], 440);
  v.change(click("key-switch-viewer"));
  assert_eq!(v.state["assets"]["focus"], "timeline");
  v.change(click("key-right"));
  let tape = v.state["tape_ms"].as_i64().unwrap();
  assert!(tape > 440);
  assert_eq!(v.state["assets"]["position_ms"], at + 100);
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["music"], music);
  assert_eq!(v.state["assets"]["aligned_start_ms"], tape - at - 100);
  v.change(click("asset-align"));
  assert_eq!(v.state["music"]["start_ms"], tape - at - 100);
  assert_eq!(v.state["music"]["file_name"], "winter.wav");
  assert_eq!(v.state["assets"]["focus"], "timeline");
  v.change(click("key-escape"));
  assert_eq!(v.state["assets"]["open"], false);
  assert_eq!(v.state["sequence_id"], "first");
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "locates an image input from an offscreen layer inspector"]
fn inspector_can_find_a_still_clip_without_a_recording_clock() {
  let (_folder, root) = project();
  photo(&root.join("media/cover.png"), [38, 159, 102]);
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let id = v.call(json!({"op":"assets","action":"list"}))["data"]["assets"][0]["asset_id"].clone();
  prepare(&mut v, &id);
  v.change(json!({"op":"assets","action":"insert_image","asset_id":id,"shot_id":"cover","duration_ms":700}));
  let clip = v.timeline()["shots"].as_array().unwrap().last().unwrap()["clip_id"].clone();
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"photo"},
    {"action":"insert","track":"photo","placement":{"id":"cover-art","start_ms":0,"end_ms":650,
      "source":{"kind":"clip","clip_id":clip}}}
  ]}));
  v.change(json!({"op":"seek","tape_ms":300}));
  let history = v.state["edit"]["history"].clone();
  v.change(json!({"op":"view","media_pool":false,"inspector":true}));
  v.change(json!({"op":"test_monitor","control":"scene-track-first"}));
  let sample = v.call(json!({"op":"scene","action":"sample"}));
  assert_eq!(sample["data"]["layers"][0]["source"]["still"], true);
  v.change(json!({"op":"test_monitor","control":"scene-find"}));
  assert_eq!(v.state["view"]["library_reveal"]["clip_id"], clip);
  assert!(v.state["view"]["library_reveal"]["row"].is_number());
  assert_eq!(v.state["edit"]["history"], history);
  assert_eq!(v.state["tape_ms"], 300);
}
