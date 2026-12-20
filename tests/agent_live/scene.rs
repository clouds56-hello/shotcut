use super::*;

#[cfg(feature = "visual-tests")]
#[path = "scene/alpha.rs"]
mod alpha;
#[cfg(feature = "visual-tests")]
#[path = "scene/camera.rs"]
mod camera;
#[cfg(feature = "visual-tests")]
#[path = "scene/checks.rs"]
mod checks;
#[cfg(feature = "visual-tests")]
#[path = "scene/continuity.rs"]
mod continuity;
#[cfg(feature = "visual-tests")]
#[path = "scene/gap.rs"]
mod gap;
#[path = "scene/inputs.rs"]
mod inputs;
#[cfg(feature = "visual-tests")]
#[path = "scene/observer.rs"]
mod observer;
#[cfg(feature = "visual-tests")]
#[path = "scene/program.rs"]
mod program;
#[cfg(feature = "visual-tests")]
#[path = "scene/solo.rs"]
mod solo;
#[cfg(feature = "visual-tests")]
#[path = "scene/stack.rs"]
mod stack;
#[cfg(feature = "visual-tests")]
#[path = "scene/storyboard.rs"]
mod storyboard;
#[path = "scene/values.rs"]
mod values;

fn fixture() -> (tempfile::TempDir, PathBuf, Viewer) {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  documents::migrate(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  (folder, root, v)
}

pub(super) fn render(v: &mut Viewer, root: &Path, file: &str, at: u64) -> image::RgbImage {
  let target = v.state["sequence_id"].clone();
  let job =
    v.change(json!({"op":"render","action":"frame","target_sequence":target,"time_ms":at,"width":320,"output":file}));
  let done = media_inputs::completed_render(v, &job);
  assert_eq!(done["is_current"], true);
  image::open(root.join("clips/.clip-review/renders").join(file))
    .unwrap()
    .to_rgb8()
}

#[test]
#[ignore = "prepares artwork without mutating the open project"]
fn scene_frame_import_recovers_after_invalid_input_without_recording_a_cut() {
  let (_folder, root, mut v) = fixture();
  let file = root.join("tile.png");
  let bad = root.join("invalid.png");
  image::RgbaImage::new(40, 32).save(&file).unwrap();
  fs::write(&bad, b"incomplete").unwrap();
  let timeline = v.timeline();
  let history = v.state["edit"]["history"].clone();
  let import = json!({"op":"scene","action":"import_frames","fps":25,"paths":[file,file]});
  let mut guarded = import.clone();
  guarded["if_timeline"] = json!("obsolete");
  v.reject(guarded);
  let mut invalid = import.clone();
  invalid["paths"][1] = json!(bad);
  let error = Viewer::request(&v.socket, &invalid);
  assert_eq!(error["ok"], false);
  assert!(error["error"].as_str().unwrap().contains("frame 2 of 2"));
  assert!(error["state"]["frame_import"].is_null());
  let frame = v.change(import);
  assert_eq!(frame["source"]["files"][0], frame["source"]["files"][1]);
  assert_eq!(frame["duration_ms"], 80);
  assert_eq!(v.state["edit"]["history"], history);
  assert_eq!(v.timeline(), timeline);
  assert_eq!(v.state["frame_import"], Value::Null);
}

#[test]
#[ignore = "rejects conflicting layer edits in an offscreen project"]
fn scene_collision_reports_are_atomic_in_preflight_and_live_edits() {
  let (_folder, _root, mut v) = fixture();
  let list = json!({"op":"scene","action":"list"});
  let layer = |id: &str, track: &str, start_ms, end_ms| {
    json!({"action":"insert","track":track,"placement":{
      "id":id,"start_ms":start_ms,"end_ms":end_ms,"source":{"kind":"solid","color":[1,1,1,1]}
    }})
  };
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"front"},{"action":"track","id":"rear"},
    layer("leaf","front",0,320)
  ]}));
  let before = v.call(list.clone())["data"].clone();
  for (edit, words) in [
    (
      layer("leaf", "rear", 400, 500),
      ["Duplicate placement", "'front'", "'rear'", "400..500"],
    ),
    (
      layer("branch", "front", 300, 480),
      ["Overlap", "'leaf'", "'branch'", "300..480"],
    ),
  ] {
    for dry_run in [true, false] {
      let command = json!({"op":"scene","action":"apply","dry_run":dry_run,
        "if_effects":before["effects_id"],"edits":[{"action":"track","id":"rear","hidden":true},edit]});
      let response = Viewer::request(&v.socket, &command);
      assert_eq!(response["ok"], false);
      let error = response["error"].as_str().unwrap();
      assert!(words.iter().all(|w| error.contains(w)), "{error}");
      assert_eq!(response["state"]["revision"], v.state["revision"]);
      assert_eq!(response["state"]["edit"], v.state["edit"]);
      assert_eq!(v.call(list.clone())["data"], before);
    }
  }
  v.change(
    json!({"op":"scene","action":"apply","if_effects":before["effects_id"],
    "edits":[layer("branch","front",320,480)]}),
  );
  v.change(json!({"op":"undo"}));
  assert_eq!(v.call(list)["data"], before);
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn scene_batch_and_pinned_sources_follow_the_edit_without_switching_tabs() {
  let (_folder, root, mut v) = fixture();
  let list = json!({"op":"scene","action":"list"});
  let original = v.call(list.clone())["data"].clone();
  let child =
    v.call(json!({"op":"scene","action":"pin","sequence_id":"second","revision":1}))["data"]
      .clone();
  assert_eq!(child["duration_ms"], 840);
  let pin = &child["source"];
  let mut tracks = vec![];
  for (i, (x, y)) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)]
    .into_iter()
    .enumerate()
  {
    let source = if i == 3 {
      pin.clone()
    } else {
      json!({"kind":"clip","clip_id":(["intro","middle","outro"][i])})
    };
    tracks.push(
      json!({"id":format!("track-{i}"),"placements":[{"id":format!("layer-{i}"),
      "start_ms":0,"end_ms":1200,"source":source,"time":{"rate":1.+0.1*i as f64},
      "surface":{"pose":{"x":x,"y":y,"width":0.5,"height":0.5}}}]}),
    )
  }
  let edits = json!([{"action":"replace","scene":{"primary":{"hidden":true},"tracks":tracks}}]);
  let mut apply = json!({"op":"scene","action":"apply","edits":edits,"if_effects":original["effects_id"],"dry_run":true});
  let dry = v.call(apply.clone());
  assert_eq!(dry["data"]["applied"], false);
  assert_eq!(dry["data"]["changed"], true);
  assert_eq!(v.call(list.clone())["data"], original);
  apply["dry_run"] = json!(false);
  let applied = v.change(apply.clone());
  assert_eq!(dry["data"]["prior_timeline_id"], original["timeline_id"]);
  assert_ne!(dry["data"]["timeline_id"], original["timeline_id"]);
  assert_eq!(dry["data"]["timeline_id"], applied["timeline_id"]);
  assert_eq!(applied["timeline_id"], v.timeline()["timeline_id"]);
  v.reject(apply);
  assert_eq!(v.timeline()["scene"]["placements"], 4);
  for (i, point) in [[0.25, 0.25], [0.75, 0.25], [0.25, 0.75], [0.75, 0.75]]
    .into_iter()
    .enumerate()
  {
    let sample = v.call(json!({"op":"scene","action":"sample","time_ms":200,"point":point}));
    assert_eq!(sample["data"]["hits"][0]["id"], format!("layer-{i}"));
    assert_eq!(sample["data"]["hits"][0]["number"], i + 2);
    assert_eq!(sample["data"]["hits"].as_array().unwrap().len(), 1);
  }
  v.reject(json!({"op":"scene","action":"sample","point":[-0.01,0.3]}));
  let sample = v.call(json!({"op":"scene","action":"sample","time_ms":200}));
  assert_eq!(sample["data"]["layers"][3]["source_ms"], 260.);
  assert_eq!(sample["data"]["layers"][3]["source"]["revision"], 1);
  assert_eq!(
    sample["data"]["layers"][3]["source"]["sequence_id"],
    "second"
  );
  assert!(
    sample["data"]["layers"][3]["source"]
      .get("snapshot")
      .is_none()
  );
  assert_eq!(sample["data"]["layers"][3]["number"], 5);
  assert!(sample["data"]["primary"]["inputs"][0]["shot_id"].is_string());
  let saved = v.call(list.clone())["data"].clone();
  assert_eq!(
    sample["data"]["composite_order"],
    json!(["layer-0", "layer-1", "layer-2", "layer-3"])
  );
  v.reject(json!({"op":"scene","action":"apply","edits":[{"action":"patch","id":"layer-3","patch":{"source":{"snapshot":{"revision":42}}}}]}));
  let pic = render(&mut v, &root, "four.png", 200);
  for (x, y) in [(0, 0), (160, 0), (0, 90), (160, 90)] {
    assert!(
      (0..90).any(|j| (0..160).any(|k| pic.get_pixel(x + k, y + j).0.iter().any(|c| *c > 30)))
    );
  }
  for invalid in [
    json!({"action":"move","id":"layer-0","track":"track-1","start_ms":1}),
    json!({"action":"patch","id":"layer-0","patch":{"time":{"in_ms":9999}}}),
    json!({"action":"patch","id":"layer-0","patch":{"surface":{"mask":{"rect":[1,0,0,1]}}}}),
    json!({"action":"patch","id":"layer-3","patch":{"source":{"snapshot":{"sequence_id":"first"}}}}),
  ] {
    v.reject(
      json!({"op":"scene","action":"apply","edits":[{"action":"track","id":"new"},invalid]}),
    );
  }
  assert_eq!(v.call(list.clone())["data"], saved);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.call(list.clone())["data"], original);
  v.change(json!({"op":"redo"}));
  assert_eq!(v.call(list.clone())["data"], saved);
  v.change(json!({"op":"project","action":"library"}));
  let items = v.call(json!({"op":"clips"}));
  let outro = items["data"]["clips"]
    .as_array()
    .unwrap()
    .iter()
    .find(|c| c["clip_id"] == "outro")
    .unwrap();
  assert_eq!(outro["layer_uses"].as_array().unwrap().len(), 2);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  v.change(
    json!({"op":"scene","action":"apply","edits":[{"action":"primary","patch":{"hidden":true}}]}),
  );
  v.change(json!({"op":"scene","action":"apply","target_sequence":"first","edits":[{"action":"reorder","track":"track-1","index":0}]}));
  assert_eq!(v.state["sequence_id"], "second");
  v.change(json!({"op":"undo","target_sequence":"first"}));
  assert_eq!(
    v.call(json!({"op":"scene","action":"list","target_sequence":"first"}))["data"],
    saved
  );
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let still = render(&mut v, &root, "pinned.png", 200);
  assert_eq!(pic.as_raw(), still.as_raw());
  #[cfg(feature = "visual-tests")]
  {
    v.change(json!({"op":"test_monitor","control":"scene-open"}));
    assert_eq!(v.state["view"]["scene_inspector"], "primary");
    let hidden = v.capture();
    let before = v.call(list.clone())["data"].clone();
    let head = v.state["edit"]["history"]["head"].clone();
    v.change(json!({"op":"test_monitor","control":"scene-eye"}));
    assert_eq!(v.call(list)["data"], before);
    assert_eq!(v.state["edit"]["history"]["head"], head);
    assert_eq!(
      v.state["view"]["preview_visibility"]["tracks"]["primary"],
      true
    );
    assert_ne!(hidden.as_raw(), v.capture().as_raw());
    v.change(json!({"op":"project","action":"focus"}));
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "reads real pixels on both sides of an offscreen layer comparison"]
fn scene_input_background_preserves_translucent_color_program_and_history() {
  let (_folder, root, mut v) = fixture();
  let file = root.join("stripes.png");
  image::RgbaImage::from_fn(192, 108, |x, _| {
    image::Rgba(match x {
      ..64 => [0, 0, 0, 255],
      64..128 => [255, 0, 0, 128],
      _ => [0, 0, 0, 0],
    })
  })
  .save(&file)
  .unwrap();
  let next = root.join("faint.png");
  image::RgbaImage::from_pixel(192, 108, image::Rgba([0u8, 0, 0, 33]))
    .save(&next)
    .unwrap();
  let frames = v.change(json!({"op":"scene","action":"import_frames","paths":[file,next],"fps":2}));
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"art"},
    {"action":"insert","track":"art","placement":{
      "id":"stripes","start_ms":0,"end_ms":700,"source":frames["source"]
    }}
  ]}));
  v.change(json!({"op":"seek","tape_ms":200}));
  let head = v.state["edit"]["history"]["head"].clone();
  let output = render(&mut v, &root, "program.png", 200);
  let click = |v: &mut Viewer, id: &str| {
    v.change(json!({"op":"test_monitor","control":id}));
  };
  let pictures = |v: &Viewer| {
    let window = v.capture();
    let widths = &v.state["view"]["panel_widths"];
    let left = widths["media_pool"].as_u64().unwrap() as u32;
    let half = widths["viewer"].as_u64().unwrap() as u32 / 2;
    let center = (play_button_y(v, &window) + 80) / 2;
    let strip = |x| image::imageops::crop_imm(&window, x + 4, center - 10, half - 8, 20).to_image();
    (strip(left), strip(left + half))
  };
  click(&mut v, "scene-track-first");
  click(&mut v, "scene-compare");
  assert_eq!(v.state["view"]["layer_background"], "grid");
  let (grid, program) = pictures(&v);
  click(&mut v, "input-black");
  let (black, other) = pictures(&v);
  assert_eq!(other.as_raw(), program.as_raw());
  click(&mut v, "input-white");
  assert_eq!(v.state["view"]["layer_background"], "white");
  let (white, other) = pictures(&v);
  assert_eq!(other.as_raw(), program.as_raw());
  let points = |im: &image::RgbImage| [1, 3, 5].map(|i| im.get_pixel(im.width() * i / 6, 10).0);
  assert_eq!(points(&black), [[0, 0, 0], [128, 0, 0], [0, 0, 0]]);
  assert_eq!(
    points(&white),
    [[0, 0, 0], [255, 127, 127], [255, 255, 255]]
  );
  assert_eq!(points(&grid)[0], [0, 0, 0]);
  assert!((60..100).contains(&points(&grid)[2][0]));
  click(&mut v, "input-alpha");
  assert_eq!(v.state["view"]["layer_background"], "alpha");
  let (mask, other) = pictures(&v);
  assert_eq!(other.as_raw(), program.as_raw());
  assert_eq!(points(&mask), [[255; 3], [128; 3], [0; 3]]);
  v.change(json!({"op":"seek","tape_ms":550}));
  assert_eq!(points(&pictures(&v).0), [[33; 3]; 3]);
  v.change(json!({"op":"seek","tape_ms":200}));
  assert_eq!(pictures(&v).0.as_raw(), mask.as_raw());
  assert_eq!(v.state["tape_ms"], 200);
  assert_eq!(v.state["edit"]["history"]["head"], head);
  assert_eq!(
    render(&mut v, &root, "unchanged.png", 200).as_raw(),
    output.as_raw()
  );
  v.change(json!({"op":"seek","tape_ms":900}));
  v.reject(json!({"op":"test_monitor","control":"input-grid"}));
  v.change(json!({"op":"seek","tape_ms":200}));
  assert_eq!(pictures(&v).0.as_raw(), mask.as_raw());
  click(&mut v, "input-white");
  assert_eq!(pictures(&v).0.as_raw(), white.as_raw());
  click(&mut v, "studio-program");
  assert!(v.state["view"]["layer_background"].is_null());
  click(&mut v, "scene-compare");
  assert_eq!(v.state["view"]["layer_background"], "white");
  click(&mut v, "scene-v1");
  assert!(v.state["view"]["layer_background"].is_null());
  v.reject(json!({"op":"test_monitor","control":"input-grid"}));
  v.change(json!({"op":"project","action":"focus"}));
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "compares effective visibility on both sides of an offscreen monitor"]
fn scene_contribution_follows_the_selected_track_without_editing() {
  let (_folder, root, mut v) = fixture();
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
  };
  let sample = |v: &Viewer| {
    let window = v.capture();
    let w = &v.state["view"]["panel_widths"];
    let origin = w["media_pool"].as_u64().unwrap() as u32;
    let width = w["viewer"].as_u64().unwrap() as u32;
    let y = (play_button_y(v, &window) + 80) / 2;
    [1, 3].map(|i| window.get_pixel(origin + i * width / 4, y).0)
  };
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"primary","patch":{"hidden":true}},
    {"action":"track","id":"base"},
    {"action":"insert","track":"base","placement":{"id":"green","start_ms":0,"end_ms":1200,
      "source":{"kind":"solid","color":[0,1,0,1]}}},
    {"action":"track","id":"art"},
    {"action":"insert","track":"art","placement":{"id":"red","start_ms":0,"end_ms":400,
      "source":{"kind":"solid","color":[1,0,0,1]},"surface":{"hidden":true}}},
    {"action":"insert","track":"art","placement":{"id":"blue","start_ms":400,"end_ms":800,
      "source":{"kind":"solid","color":[0,0,1,1]},"surface":{"pose":{"width":0.5,"height":0.5}}}}
  ]}));
  v.change(json!({"op":"seek","tape_ms":200}));
  let head = v.state["edit"]["history"]["head"].clone();
  click(&mut v, "scene-track-second");
  click(&mut v, "option-scene-placement-eye");
  assert_eq!(v.state["view"]["layer_comparison"], "art");
  assert_eq!(v.state["view"]["layer_contribution"], "with");
  assert!(v.state["view"]["layer_background"].is_null());
  assert_eq!(sample(&v), [[255, 0, 0], [0, 255, 0]]);
  v.change(json!({"op":"seek","tape_ms":400}));
  assert_eq!(v.state["view"]["layer_contribution"], "without");
  assert_eq!(sample(&v), [[0, 255, 0], [0, 0, 255]]);
  v.change(json!({"op":"seek","tape_ms":200}));
  assert_eq!(v.state["preload"]["used_picture"], true);
  assert_eq!(sample(&v), [[255, 0, 0], [0, 255, 0]]);
  v.change(json!({"op":"seek","tape_ms":400}));
  assert_eq!(v.state["preload"]["used_picture"], true);
  click(&mut v, "layer-contribution");
  assert_eq!(v.state["preload"]["used_picture"], false);
  assert_eq!(v.state["view"]["layer_background"], "grid");
  click(&mut v, "layer-contribution");
  assert_eq!(v.state["preload"]["used_picture"], true);
  assert_eq!(sample(&v), [[0, 255, 0], [0, 0, 255]]);
  assert_eq!(
    render(&mut v, &root, "blue.png", 400).get_pixel(160, 90).0,
    [0, 0, 255]
  );
  let bounds = &v.state["view"]["frame_difference"]["bounds"];
  for (i, val) in [0.25, 0.25, 0.75, 0.75].into_iter().enumerate() {
    assert!((bounds[i].as_f64().unwrap() - val).abs() < 0.02);
  }
  v.change(json!({"op":"seek","tape_ms":800}));
  assert_eq!(v.state["view"]["layer_contribution"], "gap");
  assert!(v.state["view"]["frame_difference"].is_null());
  click(&mut v, "scene-compare-prev");
  assert_eq!(v.state["view"]["layer_contribution"], "without");
  click(&mut v, "layer-contribution");
  assert!(v.state["view"]["layer_contribution"].is_null());
  assert_eq!(v.state["view"]["layer_background"], "grid");
  click(&mut v, "option-scene-primary-eye");
  assert_eq!(v.state["view"]["layer_comparison"], "primary");
  assert_eq!(v.state["view"]["layer_contribution"], "with");
  assert_eq!(v.state["view"]["frame_difference"]["changed_pixels"], 0);
  click(&mut v, "option-scene-primary-eye");
  assert!(v.state["view"]["layer_comparison"].is_null());
  assert_eq!(v.state["edit"]["history"]["head"], head);

  v.change(
    json!({"op":"scene","action":"apply","edits":[{"action":"track","id":"art","hidden":true}]}),
  );
  v.change(json!({"op":"seek","tape_ms":200}));
  let muted = v.state["edit"]["history"]["head"].clone();
  click(&mut v, "option-scene-placement-eye");
  assert_eq!(v.state["view"]["layer_contribution"], "with");
  assert_eq!(sample(&v), [[255, 0, 0], [0, 255, 0]]);
  click(&mut v, "studio-program");
  click(&mut v, "scene-compare");
  assert!(v.state["view"]["layer_contribution"].is_null());
  assert_eq!(v.state["edit"]["history"]["head"], muted);
  v.change(json!({"op":"project","action":"focus"}));
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks four compact input rows and a narrow reorder grip offscreen"]
fn scene_compact_tracks_keep_the_lowest_input_and_dense_v1_grips_reachable() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  // Distinct from the blue layers and editor chrome, even at six pixels per shot.
  let ffmpeg = env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
  assert!(
    Command::new(ffmpeg)
      .args([
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=0x29ed5e:s=160x90:r=25:d=3",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast"
      ])
      .arg(root.join("media/green.mp4"))
      .status()
      .unwrap()
      .success()
  );
  let path = root.join("clips/middle.json");
  let mut clip: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
  clip["source_file"] = json!("green.mp4");
  fs::write(path, clip.to_string()).unwrap();
  let shots: Vec<_> = (0..90)
    .map(|i| json!({"shot_id":format!("s-{i}"),"clip_id":"middle","start_ms":1000,"end_ms":1320}))
    .collect();
  fs::write(
    root.join("first.json"),
    json!({"schema_version":1,"shots":shots}).to_string(),
  )
  .unwrap();
  documents::migrate(&root);
  narrow_session(&root);
  let mut v = Viewer::launch_with(
    &root,
    &["--project", "workspace/project.cutproj", "--resume"],
  );
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let tracks: Vec<_> = (0..4)
    .map(|i| {
      json!({
        "id":format!("track-{i}"),
        "placements":[{
          "id":format!("input-{i}"), "start_ms":0, "end_ms":28800,
          "source":{"kind":"solid","color":[0,0,1,1]}
        }]
      })
    })
    .collect();
  v.change(
    json!({"op":"scene","action":"apply","edits":[{"action":"replace","scene":{"tracks":tracks}}]}),
  );
  v.change(json!({"op":"view","zoom":"fit","timeline_thumbnails":"filmstrip","media_pool":false,"inspector":false}));
  let before = v.timeline()["shots"].clone();
  let green = |image: &image::RgbImage| {
    image
      .rows()
      .map(|line| {
        line
          .filter(|p| matches!(p.0, [..=90, 181..=255, ..=140]))
          .count()
      })
      .collect::<Vec<_>>()
  };
  let filled = green(&v.capture());
  // Allow a one-pixel gap per shot and the active border. Sampling only
  // every second shot would leave under 400 pixels of artwork.
  assert!(filled.iter().copied().max().unwrap() > 490);
  let position = v.state["tape_ms"].clone();
  v.change(json!({"op":"test_monitor","control":"hover-v1-shot"}));
  std::thread::sleep(std::time::Duration::from_millis(760));
  let enlarged = green(&v.capture());
  assert!(
    enlarged.iter().filter(|&&n| n > 200).count()
      > filled.iter().filter(|&&n| n > 200).count() + 60
  );
  assert_eq!(v.state["tape_ms"], position);
  assert_eq!(v.timeline()["shots"], before);
  v.change(json!({"op":"test_monitor","control":"scene-track-first"}));
  assert_eq!(v.state["view"]["scene_inspector"], "input-0");
  v.change(json!({"op":"test_monitor","control":"v1-first-handle","drag_px":58}));
  let moved = v.timeline();
  assert_eq!(moved["shots"][0]["shot_id"], "s-1");
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline()["shots"], before);
  v.change(json!({"op":"project","action":"focus"}));
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks hidden ranges on a copy of two local timelines"]
fn scene_visibility_scan_matches_navigation_and_updates_after_undo() {
  let (_folder, _root, mut v) = fixture();
  let scan = |v: &Viewer| {
    v.call(json!({"op":"scene","action":"visibility","target_sequence":"first"}))["data"].clone()
  };
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
  };
  assert_eq!(scan(&v)["ranges"], json!([]));
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"primary","patch":{"hidden":true}},
    {"action":"track","id":"panels"},
    {"action":"insert","track":"panels","placement":{"id":"one","start_ms":0,"end_ms":201,
      "source":{"kind":"solid","color":[1,0,0,1]}}},
    {"action":"insert","track":"panels","placement":{"id":"two","start_ms":300,"end_ms":600,
      "source":{"kind":"solid","color":[0,1,0,1]}}}
  ]}));
  v.change(json!({"op":"seek","tape_ms":100}));
  let head = v.state["edit"]["history"]["head"].clone();
  let before = scan(&v);
  assert_eq!(before["ranges"].as_array().unwrap().len(), 2);
  assert_eq!(
    before["ranges"][0],
    json!({"start_ms":201,"end_ms":300,"first_frame_ms":233,"frames":2})
  );
  for (button, ms) in [
    ("hidden-ranges", 233),
    ("hidden-ranges", 600),
    ("hidden-ranges", 233),
    ("shift-hidden-ranges", 600),
  ] {
    click(&mut v, button);
    assert_eq!(v.state["tape_ms"], ms);
    assert_eq!(v.state["edit"]["history"]["head"], head);
  }
  click(&mut v, "scene-primary-eye");
  assert_eq!(scan(&v), before);
  click(&mut v, "visibility-edit");
  assert_eq!(v.state["edit"]["history"]["head"], head);
  click(&mut v, "visibility-apply");
  assert_eq!(scan(&v)["hidden_frames"], 0);
  v.change(json!({"op":"undo"}));
  assert_eq!(scan(&v), before);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  let at = v.state["tape_ms"].clone();
  assert_eq!(scan(&v), before);
  v.change(
    json!({"op":"scene","action":"apply","target_sequence":"first",
    "if_effects":before["effects_id"],"edits":[{"action":"track","id":"panels","hidden":true}]}),
  );
  let after = scan(&v);
  assert_eq!(after["ranges"].as_array().unwrap().len(), 1);
  assert_eq!(after["ranges"][0]["start_ms"], 0);
  assert_eq!(after["ranges"][0]["end_ms"], after["duration_ms"]);
  assert_eq!(v.state["tape_ms"], at);
  assert_eq!(v.state["sequence_id"], "second");
  v.change(json!({"op":"project","action":"focus"}));
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks the timeline and layer eyes in an offscreen viewer"]
fn scene_visibility_distinguishes_tracks_placements_and_transparency() {
  let (_folder, root, mut v) = fixture();
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
  };
  let sample = |v: &Viewer, at: u64| {
    v.call(json!({"op":"scene","action":"sample","time_ms":at}))["data"].clone()
  };
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"primary","patch":{"hidden":true}},
    {"action":"track","id":"art"},
    {"action":"insert","track":"art","placement":{"id":"left","start_ms":0,"end_ms":400,
      "source":{"kind":"solid","color":[1,0,0,1]},"surface":{"hidden":true}}},
    {"action":"insert","track":"art","placement":{"id":"right","start_ms":400,"end_ms":900,
      "source":{"kind":"solid","color":[0,1,0,1]},"surface":{"pose":{"opacity":0}}}}
  ]}));
  v.change(json!({"op":"seek","tape_ms":200}));
  assert_eq!(sample(&v, 399)["all_hidden"], true);
  let transparent = sample(&v, 400);
  assert_eq!(transparent["all_hidden"], false);
  assert_eq!(transparent["composite_order"], json!([]));
  assert_eq!(sample(&v, 900)["all_hidden"], true);
  let head = v.state["edit"]["history"]["head"].clone();
  click(&mut v, "inspect-hidden-layers");
  assert_eq!(v.state["view"]["scene_inspector"], "primary");
  click(&mut v, "scene-compare");
  assert_eq!(v.state["view"]["layer_comparison"], "primary");
  click(&mut v, "studio-program");
  assert_eq!(v.state["edit"]["history"]["head"], head);
  let black = render(&mut v, &root, "hidden.png", 200);
  assert_eq!(black.get_pixel(160, 90).0, [0, 0, 0]);

  click(&mut v, "scene-primary-eye");
  assert_eq!(sample(&v, 200)["all_hidden"], true);
  let check = render(&mut v, &root, "still-hidden.png", 200);
  assert_eq!(check.as_raw(), black.as_raw());
  assert_eq!(v.state["edit"]["history"]["head"], head);
  click(&mut v, "visibility-edit");
  click(&mut v, "visibility-apply");
  for at in [399, 400, 900] {
    assert_eq!(sample(&v, at)["primary"]["hidden"], false);
  }
  assert_eq!(sample(&v, 200)["layers"][0]["placement_hidden"], true);
  let visible = render(&mut v, &root, "shown.png", 200);
  assert_ne!(black.as_raw(), visible.as_raw());
  v.change(json!({"op":"undo"}));
  assert_eq!(sample(&v, 200)["all_hidden"], true);
  click(&mut v, "scene-placement-eye");
  assert_eq!(sample(&v, 200)["composite_order"], json!([]));
  assert_eq!(
    v.state["view"]["preview_visibility"]["placements"],
    json!({"left":true})
  );
  click(&mut v, "visibility-edit");
  click(&mut v, "visibility-apply");
  assert_eq!(sample(&v, 200)["composite_order"], json!(["left"]));
  assert_eq!(sample(&v, 400)["layers"][0]["hidden"], false);
  click(&mut v, "scene-track-eye");
  assert_eq!(sample(&v, 200)["all_hidden"], false);
  click(&mut v, "visibility-edit");
  click(&mut v, "visibility-apply");
  let index = v.call(json!({"op":"scene","action":"placements"}));
  for item in index["data"]["placements"].as_array().unwrap() {
    assert_eq!(item["hidden"], true);
    assert_eq!(item["track_hidden"], true);
    assert_eq!(item["placement_hidden"], false);
  }
  let muted = sample(&v, 400);
  assert_eq!(muted["all_hidden"], true);
  assert_eq!(muted["layers"][0]["track_hidden"], true);
  assert_eq!(muted["layers"][0]["placement_hidden"], false);
  v.change(json!({"op":"undo"}));
  assert_eq!(sample(&v, 200)["all_hidden"], false);
  v.change(json!({"op":"redo"}));
  assert_eq!(sample(&v, 200)["all_hidden"], true);
  v.change(json!({"op":"project","action":"focus"}));
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn scene_portable_rgba_frames_survive_reopen_and_video_export() {
  let (_folder, root, mut v) = fixture();
  let files = ["one.png", "two.png"].map(|name| root.join(name));
  for (path, color) in files.iter().zip([[255u8, 0, 0, 255], [0, 255, 0, 128]]) {
    image::RgbaImage::from_pixel(160, 90, image::Rgba(color))
      .save(path)
      .unwrap();
  }
  let frames = v.change(json!({"op":"scene","action":"import_frames","paths":files,"fps":30}));
  assert_eq!(frames["duration_ms"], 66);
  let original = fs::read(&files[0]).unwrap();
  let still = v.change(json!({"op":"scene","action":"import_frames","paths":[files[0]],"fps":30}));
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"primary","patch":{"hidden":true}},
    {"action":"track","id":"back"},
    {"action":"insert","track":"back","placement":{"id":"blue","start_ms":0,"end_ms":1360,"source":{"kind":"solid","color":[0,0,1,1]}}},
    {"action":"track","id":"front"},
    {"action":"insert","track":"front","placement":{"id":"frames","start_ms":0,"end_ms":1200,"source":frames["source"]}},
    {"action":"insert","track":"front","placement":{"id":"held","start_ms":1200,"end_ms":1360,"source":still["source"]}}
  ]}));
  v.change(json!({"op":"edit","action":"save"}));
  let sample = v.call(json!({"op":"scene","action":"sample","time_ms":33}));
  assert_eq!(sample["data"]["layers"][1]["source"]["frame_index"], 1);
  assert_eq!(sample["data"]["layers"][1]["source"]["still"], false);
  let first = render(&mut v, &root, "first.png", 0);
  assert_eq!(first.get_pixel(160, 90).0, [255, 0, 0]);
  let socket = v.socket.clone();
  drop(v);
  fs::remove_file(socket).unwrap();
  for file in files {
    fs::remove_file(file).unwrap()
  }
  fs::rename(
    root.join("clips/.clip-review/scene"),
    root.join("old-frame-cache"),
  )
  .unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let held = v.call(json!({"op":"scene","action":"sample","time_ms":1300}));
  let src = &held["data"]["layers"][1]["source"];
  assert_eq!(src["still"], true);
  assert_eq!(src["frame_index"], 0);
  assert_eq!(src["fps"], 30);
  let copy =
    v.change(json!({"op":"scene","action":"export_png","placement_id":"held","time_ms":1300}));
  assert_eq!(copy["sha256"], src["sha256"]);
  assert_eq!(
    fs::read(
      root
        .join("clips/Artwork")
        .join(copy["file_name"].as_str().unwrap())
    )
    .unwrap(),
    original
  );
  let second = render(&mut v, &root, "reopened.png", 33);
  let [r, g, b] = second.get_pixel(160, 90).0;
  assert!(
    r <= 1 && g.abs_diff(128) <= 2 && b.abs_diff(127) <= 2,
    "{r} {g} {b}"
  );
  let job = v.change(
    json!({"op":"render","action":"export","width":320,"output":"layers.mp4","hardware":false}),
  );
  let done = media_inputs::completed_render(&v, &job);
  assert_eq!(done["range"]["end_ms"], 1360);
  assert!(
    Command::new(APP)
      .current_dir(&root)
      .args(["verify", "--project", "workspace/project.cutproj", "--full"])
      .status()
      .unwrap()
      .success()
  );
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks recording and layer links with two working sequences in a hidden viewer"]
fn layer_uses_follow_the_working_cut_without_fabricating_shot_matches() {
  let (_folder, _root, mut v) = fixture();
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
  };
  let file = json!({"op":"files","action":"list"});
  let scene = json!({"op":"scene","action":"list"});
  let first = json!({"op":"project","action":"open","sequence_id":"first"});
  let open_source = json!({"op":"project","action":"source","segment_id":"intro"});
  let direct = json!({"op":"files","action":"match_layer","placement_id":"detail"});
  v.change(json!({"op":"remove","shot_id":"cutaway"}));
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"overlay"},
    {"action":"insert","track":"overlay","placement":{"id":"detail","start_ms":100,"end_ms":730,
      "source":{"kind":"clip","clip_id":"intro"},"surface":{"hidden":true},
      "time":{"in_ms":200,"out_ms":480,"repeat":true,"rate":1.5}}}
  ]}));
  let before = v.call(scene.clone())["data"].clone();
  let rev = v.state["edit"]["history"]["head"].clone();
  v.change(open_source.clone());
  let get_intro = |v: &Viewer| {
    let data = v.call(json!({"op":"clips"}))["data"].clone();
    data["clips"]
      .as_array()
      .unwrap()
      .iter()
      .find(|c| c["clip_id"] == "intro")
      .unwrap()
      .clone()
  };
  let intro = get_intro(&v);
  assert_eq!(intro["used"], true);
  assert_eq!(intro["project_uses"], json!([]));
  let reference = &intro["layer_uses"][0];
  assert_eq!(reference["hidden"], true);
  assert_eq!(reference["start_ms"], 100);
  let mut link = json!({"op":"project","action":"open_layer","sequence_id":"first","clip_id":"intro",
    "placement_id":"detail","if_usage":reference["usage_id"],"tape_ms":730});
  v.reject(link.clone());
  assert_eq!(v.state["clip_id"], "intro");
  click(&mut v, "key-to-timeline");
  assert_eq!(v.state["view"]["scene_inspector"], "detail");
  assert_eq!(v.state["tape_ms"], 100);
  v.change(json!({"op":"seek","tape_ms":420}));
  let sample = v.call(json!({"op":"scene","action":"sample"}));
  assert_eq!(sample["data"]["layers"][0]["source"]["recording_ms"], 400);
  click(&mut v, "scene-match-file");
  let origin = &v.state["files"]["origin"];
  assert_eq!(origin["kind"], "layer");
  assert_eq!(origin["usage_id"], reference["usage_id"]);
  assert_eq!(origin["tape_ms"], 420);
  assert_eq!(v.state["source_ms"], 400);
  assert_eq!(v.state["files"]["matches"], json!([]));
  assert_eq!(v.state["files"]["use_kind"], "layers");
  assert_eq!(v.state["files"]["layer_count"], 1);
  v.change(json!({"op":"marks","action":"set","start_ms":300,"end_ms":440}));
  let range = v.state["range"].clone();
  click(&mut v, "key-to-timeline");
  assert_eq!(v.state["tape_ms"], 420);
  assert_eq!(v.state["view"]["scene_inspector"], "detail");
  assert_eq!(v.call(scene.clone())["data"], before);
  assert_eq!(v.state["edit"]["history"]["head"], rev);
  v.change(direct);
  assert_eq!(v.state["range"], range);
  let usage = v.state["files"]["usage_id"].clone();
  v.change(
    json!({"op":"scene","action":"apply","target_sequence":"first","edits":[
      {"action":"patch","id":"detail","patch":{"surface":{"hidden":false}}}
    ]}),
  );
  assert_ne!(v.state["files"]["usage_id"], usage);
  assert!(v.state["files"]["origin"].is_null());
  link["tape_ms"] = json!(420);
  v.reject(link.clone());
  assert_eq!(v.state["source_ms"], 400);
  assert_eq!(v.state["range"], range);
  click(&mut v, "file-shots-list");
  assert_eq!(v.state["files"]["use_kind"], "shots");
  click(&mut v, "file-layers-list");
  click(&mut v, "library-layer-use");
  assert_eq!(v.state["tape_ms"], 100);
  assert_eq!(v.state["view"]["scene_inspector"], "detail");
  // The old revision references both intro and middle from the same recording.
  let pin = v.call(json!({"op":"scene","action":"pin","sequence_id":"first","revision":1}))["data"]
    ["source"]
    .clone();
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"child"},
    {"action":"insert","track":"child","placement":{"id":"nested","start_ms":0,"end_ms":800,"source":pin}}
  ]}));
  v.reject(json!({"op":"files","action":"match_layer","placement_id":"nested"}));
  v.change(open_source);
  let uses = get_intro(&v);
  let pin = &uses["layer_uses"][1];
  assert_eq!(pin["pin"], json!({"sequence_id":"first","revision":1}));
  let listing = v.call(file);
  let recording = &listing["data"]["files"][0];
  assert_eq!(recording["shot_count"], 3);
  assert_eq!(recording["layer_count"], 2);
  assert_eq!(
    recording["clips"]
      .as_array()
      .unwrap()
      .iter()
      .filter(|clip| clip["layer_uses"]
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["usage_id"] == pin["usage_id"]))
      .count(),
    2
  );
  v.change(
    json!({"op":"project","action":"open_layer","sequence_id":"second","placement_id":"nested",
    "clip_id":"intro","if_usage":pin["usage_id"],"tape_ms":390}),
  );
  assert_eq!(v.state["sequence_id"], "second");
  assert_eq!(v.state["tape_ms"], 390);
  assert_eq!(v.state["view"]["scene_inspector"], "nested");
  v.change(first);
  assert_eq!(v.state["tape_ms"], 100);
}

#[test]
#[ignore = "checks a live layered edit, comparison, history and session restore in hidden windows"]
fn scene_review_follows_the_selected_input_and_keeps_the_working_cut() {
  let (_folder, root, mut v) = fixture();
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
  };
  let parent = json!({"op":"project","action":"open","sequence_id":"first"});
  let child = json!({"op":"project","action":"open","sequence_id":"second"});
  let list = json!({"op":"scene","action":"list"});
  let sample = json!({"op":"scene","action":"sample"});
  let pin=v.call(json!({"op":"scene","action":"pin","sequence_id":"second","revision":1}))["data"]["source"].clone();
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"nested"},
    {"action":"insert","track":"nested","placement":{"id":"panel","start_ms":0,"end_ms":1100,"source":pin,"surface":{"pose":{"width":0.5}}}},
    {"action":"track","id":"stills"},
    {"action":"insert","track":"stills","placement":{"id":"left","start_ms":0,"end_ms":600,"source":{"kind":"clip","clip_id":"intro"}}},
    {"action":"insert","track":"stills","placement":{"id":"right","start_ms":600,"end_ms":1200,"source":{"kind":"clip","clip_id":"outro"},
      "surface":{"keys":[{"time_ms":0,"pose":{"x":0.3}},{"time_ms":370,"pose":{"x":0.6}}]}}}
  ]}));
  let before = v.call(list.clone())["data"].clone();
  let head = v.state["edit"]["history"]["head"].clone();
  v.change(json!({"op":"seek","tape_ms":200}));
  let pic = render(&mut v, &root, "solo.png", 200);
  click(&mut v, "pool-layers");
  let pool = json!({"op":"scene","action":"placements","pool":true});
  let all = v.call(pool.clone());
  assert_eq!(all["state"]["revision"], v.state["revision"]);
  assert_eq!(all["data"]["total"], 3);
  assert_eq!(all["data"]["placements"][2]["id"], "right");
  v.change(json!({"op":"view","library_query":"v2 pin"}));
  assert_eq!(v.call(pool.clone())["data"]["total"], 1);
  v.reject(json!({"op":"clips","pool":true}));
  click(&mut v, "pool-first-layer");
  assert_eq!(v.state["view"]["scene_inspector"], "panel");
  assert_eq!(v.state["tape_ms"], 200);
  v.change(json!({"op":"view","library_query":"","library_scope":"in_cut"}));
  if v.state["view"]["scene_inspector"].is_null() {
    click(&mut v, "scene-open");
  }
  click(&mut v, "scene-pick");
  let picked = v.call(json!({"op":"scene","action":"sample","point":[0.5,0.5]}));
  assert_eq!(picked["state"]["revision"], v.state["revision"]);
  assert_eq!(picked["data"]["coverage"], "texture");
  assert_eq!(picked["data"]["hits"][0]["id"], "left");
  for id in ["left", "panel", "primary", "left"] {
    click(&mut v, "primary-picture");
    assert_eq!(v.state["view"]["scene_inspector"], id);
    assert_eq!(v.state["tape_ms"], 200);
  }
  click(&mut v, "key-escape");
  assert_eq!(v.state["view"]["layer_picker"], false);

  // The moving picture does not carry a pick mask. One click should
  // resolve against the paused frame even at reduced playback quality.
  click(&mut v, "scene-camera");
  v.change(json!({"op":"view","playback_resolution":"quarter"}));
  v.call(json!({"op":"transport","action":"play"}));
  let moving = v.call(json!({"op":"wait","rendered":true}));
  assert_eq!(moving["state"]["playing"], true);
  let pick = v.call(json!({"op":"test_monitor","control":"option-program-sw"}));
  v.wait_for(pick["state"]["revision"].as_u64().unwrap());
  let hit = v.call(json!({"op":"scene","action":"sample","point":[0.25,0.75]}));
  assert_eq!(hit["data"]["coverage"], "texture");
  let target = &hit["data"]["hits"][0]["id"];
  assert!(target.is_string());
  assert_eq!(&v.state["view"]["scene_inspector"], target);
  let status = &v.state["view"]["layer_pick"];
  assert_eq!(&status["id"], target);
  assert_eq!(status["pending"], false);
  assert_eq!(status["index"], 1);
  assert_eq!(status["time_ms"], v.state["tape_ms"]);
  v.change(json!({"op":"seek","tape_ms":200}));
  v.change(json!({"op":"view","playback_resolution":"auto"}));
  assert!(v.state["view"]["layer_pick"].is_null());
  assert_eq!(v.call(list.clone())["data"], before);
  v.change(json!({"op":"source_viewer","action":"load","clip_id":"outro","source_ms":2200}));
  let source = v.state["source_viewer"].clone();
  click(&mut v, "scene-track-first");
  click(&mut v, "scene-compare");
  assert_eq!(v.state["source_viewer"]["visible"], false);
  assert_eq!(v.state["view"]["layer_comparison"], "nested");
  assert_eq!(v.state["tape_ms"], 200);
  assert_eq!(
    render(&mut v, &root, "pair.png", 200).as_raw(),
    pic.as_raw()
  );
  click(&mut v, "pinch-reference-picture");
  assert_eq!(v.state["view"]["viewer_zoom"], 2.);
  let center = v.state["view"]["viewer_center"][0].as_f64().unwrap();
  assert!(center > 0.5);
  v.change(json!({"op":"test_monitor","control":"reference-picture","drag_px":40}));
  assert!(v.state["view"]["viewer_center"][0].as_f64().unwrap() < center);
  click(&mut v, "key-viewer-fit");

  // The other track still has an editable picture at 1120 ms. Its
  // controls must never be offered for this empty comparison input.
  v.change(json!({"op":"seek","tape_ms":1120}));
  let nav = &v.state["view"]["layer_navigation"];
  assert_eq!(nav["track"], "nested");
  assert!(nav["current"].is_null());
  assert_eq!(nav["previous"]["id"], "panel");
  assert!(v.state["view"]["frame_difference"].is_null());
  assert!(v.state["view"]["scene_inspector"].is_null());
  v.reject(json!({"op":"transport","action":"next_key"}));
  v.reject(json!({"op":"transport","action":"next_placement"}));
  v.change(json!({"op":"view","inspector":false}));
  click(&mut v, "scene-compare-prev");
  assert_eq!(v.state["tape_ms"], 0);
  assert_eq!(v.state["view"]["inspector"], false);
  assert_eq!(v.state["view"]["layer_comparison"], "nested");
  assert_eq!(v.state["view"]["scene_inspector"], "panel");
  v.change(json!({"op":"view","inspector":true}));
  v.change(json!({"op":"seek","tape_ms":200}));
  click(&mut v, "scene-track-second");
  assert_eq!(v.state["view"]["layer_comparison"], "stills");
  assert_eq!(v.state["view"]["scene_inspector"], "left");
  assert_eq!(v.state["view"]["layer_navigation"]["next"]["id"], "right");
  click(&mut v, "scene-next-placement");
  assert_eq!(v.state["tape_ms"], 600);
  click(&mut v, "key-prev-placement");
  assert_eq!(v.state["tape_ms"], 0);
  v.change(json!({"op":"transport","action":"next_placement","track":"stills"}));
  assert_eq!(v.state["tape_ms"], 600);
  assert_eq!(v.state["edit"]["history"]["head"], head);
  assert_eq!(v.call(list.clone())["data"], before);
  assert_eq!(v.state["view"]["scene_inspector"], "right");
  assert_eq!(
    v.call(sample.clone())["data"]["layers"][1]["source"]["clip_id"],
    "outro"
  );
  click(&mut v, "scene-next-key");
  assert_eq!(v.state["tape_ms"], 970);
  click(&mut v, "scene-prev-key");
  assert_eq!(v.state["tape_ms"], 600);
  click(&mut v, "scene-in");
  click(&mut v, "scene-out");
  assert_eq!(v.state["tape_ms"], 1199);
  click(&mut v, "studio-program");
  assert!(v.state["view"]["layer_comparison"].is_null());
  assert_eq!(v.state["source_viewer"]["visible"], true);
  assert_eq!(v.state["source_viewer"]["source_ms"], source["source_ms"]);
  v.change(json!({"op":"source_viewer","action":"hide"}));
  v.change(json!({"op":"seek","tape_ms":200}));
  click(&mut v, "scene-track-first");
  click(&mut v, "scene-compare");
  click(&mut v, "scene-origin");
  assert_eq!(v.state["sequence_id"], "second");
  v.change(parent.clone());
  assert_eq!(v.state["view"]["scene_inspector"], "panel");
  assert_eq!(v.state["view"]["layer_comparison"], "nested");
  assert_eq!(v.state["edit"]["history"]["head"], head);
  v.change(
    json!({"op":"scene","action":"apply","target_sequence":"second","edits":[
    {"action":"primary","patch":{"pose":{"x":0.2}}}]}),
  );
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["tape_ms"], 200);
  assert_eq!(v.state["view"]["layer_comparison"], "nested");
  let details = v.call(sample.clone());
  let src = &details["data"]["layers"][0]["source"];
  assert_eq!(src["revision"], 1);
  assert_eq!(src["head"], 2);
  assert_eq!(src["dirty"], true);
  assert_eq!(src["changed"], true);
  assert_eq!(v.call(list.clone())["data"], before);
  click(&mut v, "scene-preview-pin");
  assert_eq!(v.state["view"]["pin_preview"]["preview"], 2);
  assert_eq!(v.state["view"]["pin_preview"]["pinned"], 1);
  assert_eq!(v.state["view"]["pin_preview"]["stale"], false);
  assert_eq!(v.state["tape_ms"], 200);
  assert!(v.state["view"]["frame_difference"].is_object());
  v.change(json!({"op":"seek","tape_ms":1100}));
  assert!(v.state["view"]["frame_difference"].is_null());
  assert_eq!(v.state["view"]["layer_navigation"]["outside_pin"], true);
  click(&mut v, "scene-prev-placement");
  assert_eq!(v.state["view"]["pin_preview"]["preview"], 2);
  assert_eq!(v.state["tape_ms"], 0);
  v.change(json!({"op":"seek","tape_ms":200}));
  assert_eq!(v.state["edit"]["history"]["head"], head);
  assert_eq!(v.call(list.clone())["data"], before);
  assert_eq!(
    render(&mut v, &root, "preview.png", 200).as_raw(),
    pic.as_raw()
  );
  click(&mut v, "scene-repin");
  assert!(v.state["view"]["pin_preview"].is_null());
  assert_eq!(
    v.call(sample.clone())["data"]["layers"][0]["source"]["revision"],
    2
  );
  click(&mut v, "inspect-changes");
  assert!(v.state["view"]["scene_inspector"].is_null());
  assert!(v.state["view"]["layer_comparison"].is_null());
  let inspect = json!({"op":"effects","action":"inspect"});
  let changes = v.call(inspect.clone())["data"]["history"][0]["changes"].to_string();
  assert!(changes.contains("second r1 → second r2"), "{changes}");
  let revision = v.state["edit"]["history"]["head"].clone();
  let diff =
    v.call(json!({"op":"history","action":"diff","revision":revision,"sequence_id":"first"}));
  let group = &diff["data"]["groups"][0];
  assert_eq!(group["kind"], "placement");
  assert_eq!(group["id"], "panel");
  assert_eq!(group["before_ms"], 550);
  assert_eq!(group["after_ms"], 550);
  assert!(
    diff["data"]["summary"]
      .as_str()
      .unwrap()
      .contains("second r1 → second r2")
  );
  v.change(json!({"op":"history","action":"preview","sequence_id":"first","revision":head}));
  assert!(v.state["view"]["scene_inspector"].is_null());
  let diff = v.call(inspect)["data"]["preview_layer_changes"].to_string();
  assert!(diff.contains("second r2 → second r1"), "{diff}");
  v.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  v.change(json!({"op":"undo","target_sequence":"first"}));
  assert_eq!(v.call(list.clone())["data"], before);
  click(&mut v, "scene-track-first");
  click(&mut v, "scene-compare");
  click(&mut v, "input-alpha");
  click(&mut v, "layer-contribution");
  v.change(child);
  click(&mut v, "scene-open");
  click(&mut v, "scene-camera");
  v.change(parent);
  let saved = v.call(json!({"op":"session"}))["data"].clone();
  let socket = v.socket.clone();
  drop(v);
  fs::remove_file(socket).unwrap();
  fs::write(
    root.join("clips/.clip-review/session.json"),
    serde_json::to_vec(&saved).unwrap(),
  )
  .unwrap();
  let mut v = Viewer::launch_with(
    &root,
    &["--project", "workspace/project.cutproj", "--resume"],
  );
  assert_eq!(v.state["tape_ms"], 200);
  assert_eq!(v.state["view"]["layer_comparison"], "nested");
  assert_eq!(v.state["view"]["scene_inspector"], "panel");
  assert_eq!(v.state["view"]["layer_contribution"], "without");
  click(&mut v, "layer-contribution");
  assert_eq!(v.state["view"]["layer_background"], "alpha");
  assert_eq!(v.call(list)["data"], before);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "reads layer filmstrips from an offscreen native viewer"]
fn scene_input_strips_follow_time_edits_and_display_preferences() {
  let (_folder, root, mut v) = fixture();
  let paths = ["head.png", "tail.png"].map(|name| root.join(name));
  for (path, rgba) in paths.iter().zip([[242u8, 12, 16, 255], [16, 245, 12, 255]]) {
    image::RgbaImage::from_pixel(160, 90, image::Rgba(rgba))
      .save(path)
      .unwrap();
  }
  let frames = v.change(json!({"op":"scene","action":"import_frames","paths":paths,"fps":2}));
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"input"},
    {"action":"insert","track":"input","placement":{"id":"held","start_ms":0,"end_ms":1360,
      "source":frames["source"]}},
    {"action":"track","id":"overlay"},
    {"action":"insert","track":"overlay","placement":{"id":"blue","start_ms":0,"end_ms":1360,
      "source":{"kind":"solid","color":[0,0,1,1]}}}
  ]}));
  let history = v.state["edit"]["history"].clone();
  // Read only the tape. The opaque blue layer completely covers the
  // underlying input on Program and must never enter its strip.
  let pixels = |v: &Viewer| {
    let mut counts = [0; 3];
    for _ in 0..5 {
      let im = v.capture();
      let top = play_button_y(v, &im) + 76;
      // Sample inside the two video rows, above the V1 test pattern.
      let bottom = top
        + if v.state["view"]["timeline_thumbnails"] == "none" {
          30
        } else {
          80
        };
      counts = [0; 3];
      for (x, y, px) in im.enumerate_pixels() {
        if x < 115 || y < top || y >= bottom {
          continue;
        }
        match px.0 {
          [190..=255, ..=35, ..=35] => counts[0] += 1,
          [..=35, 190..=255, ..=35] => counts[1] += 1,
          [..=35, ..=35, 190..=255] => counts[2] += 1,
          _ => {}
        }
      }
      if counts[2] > 200 || v.state["view"]["timeline_thumbnails"] == "none" {
        break;
      }
    }
    counts
  };
  v.change(json!({"op":"view","timeline_thumbnails":"filmstrip","zoom":"fit","video_height":62}));
  let strip = pixels(&v);
  assert!(
    strip[0] > 1200 && strip[1] > 1200 && strip[2] > 200,
    "{strip:?}"
  );
  v.change(json!({"op":"view","timeline_thumbnails":"head_tail"}));
  let ends = pixels(&v);
  assert!(
    ends[0] > 200 && ends[1] > 200 && ends[0] < strip[0] && ends[1] < strip[1],
    "{ends:?}"
  );
  v.change(json!({"op":"view","timeline_thumbnails":"none"}));
  assert_eq!(pixels(&v), [0; 3]);
  v.change(json!({"op":"view","timeline_thumbnails":"filmstrip"}));
  assert_eq!(v.state["edit"]["history"], history);
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"patch","id":"held","patch":{"time":{"in_ms":500}}}
  ]}));
  let trimmed = pixels(&v);
  assert!(trimmed[0] == 0 && trimmed[1] > strip[1], "{trimmed:?}");
  v.change(json!({"op":"undo"}));
  assert_eq!(pixels(&v), strip);
  v.change(json!({"op":"test_monitor","control":"scene-track-first"}));
  assert_eq!(v.state["view"]["scene_inspector"], "held");
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks a single-frame effect in the offscreen layer strip"]
fn scene_flash_has_one_visible_cell_and_no_borrowed_endpoints() {
  let (_folder, root, mut v) = fixture();
  let clear = root.join("clear.png");
  let flash = root.join("flash.png");
  for (path, color) in [(&clear, [0u8; 4]), (&flash, [0, 255, 0, 255])] {
    image::RgbaImage::from_pixel(160, 90, image::Rgba(color))
      .save(path)
      .unwrap();
  }
  let mut paths = vec![&clear; 120];
  paths[48] = &flash;
  let frames = v.change(json!({"op":"scene","action":"import_frames","paths":paths,"fps":120}));
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"back"},
    {"action":"track","id":"lights"},
    {"action":"insert","track":"lights","placement":{"id":"flash","start_ms":0,"end_ms":1000,
      "source":frames["source"]}}
  ]}));
  v.change(json!({"op":"seek","tape_ms":500}));
  let history = v.state["edit"]["history"].clone();
  let green = |v: &Viewer| {
    let mut columns = vec![];
    for _ in 0..8 {
      let picture = v.capture();
      let top = play_button_y(v, &picture) + 70;
      columns = (115..picture.width() - 12)
        .filter(|&x| {
          (top..top + 39)
            .filter(|&y| matches!(picture.get_pixel(x, y).0, [..=35, 190..=255, ..=35]))
            .count()
            > 6
        })
        .collect::<Vec<_>>();
      if v.call(json!({"op":"window_frame"}))["data"]["previews_pending"] == false
        && (!columns.is_empty() || v.state["view"]["timeline_thumbnails"] == "head_tail")
      {
        break;
      }
    }
    columns
  };
  v.change(json!({"op":"view","timeline_thumbnails":"filmstrip","zoom":"fit","video_height":62,"media_pool":false}));
  let strip = green(&v);
  assert!((16..=120).contains(&strip.len()), "{strip:?}");
  assert!(strip.last().unwrap() - strip[0] < 120);
  assert_eq!(v.state["tape_ms"], 500);
  v.change(json!({"op":"test_monitor","control":"option-scene-track-second"}));
  assert_eq!(v.state["tape_ms"], 400);
  v.change(json!({"op":"view","timeline_thumbnails":"head_tail"}));
  assert!(green(&v).is_empty());
  assert_eq!(v.state["edit"]["history"], history);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "measures a wide transparent source in both strip layouts offscreen"]
fn wide_input_strip_keeps_both_edges_at_a_readable_height() {
  let (_folder, root, mut v) = fixture();
  let paths = ["start.png", "end.png"].map(|name| root.join(name));
  for path in &paths {
    image::RgbaImage::from_fn(512, 64, |x, _| {
      image::Rgba(match x {
        ..96 => [248, 6, 8, 255],
        416.. => [9, 249, 7, 255],
        _ => [0, 0, 0, 0],
      })
    })
    .save(path)
    .unwrap();
  }
  let frames = v.change(json!({"op":"scene","action":"import_frames","paths":paths,"fps":2}));
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"type"},
    {"action":"insert","track":"type","placement":{"id":"banner","start_ms":0,"end_ms":1900,
      "source":frames["source"],"surface":{"pose":{"width":0.2,"height":0.15}}}}
  ]}));
  let history = v.state["edit"]["history"].clone();
  for mode in ["filmstrip", "head_tail"] {
    v.change(json!({"op":"view","timeline_thumbnails":mode,"zoom":"fit","video_height":62}));
    let mut rows = [0, 0];
    for _ in 0..7 {
      let im = v.capture();
      let top = play_button_y(&v, &im) + 68;
      rows = [0, 0];
      for y in top..top + 55 {
        let mut line = [0, 0];
        for x in 115..im.width() - 12 {
          match im.get_pixel(x, y).0 {
            [190..=255, ..=35, ..=35] => line[0] += 1,
            [..=35, 190..=255, ..=35] => line[1] += 1,
            _ => {}
          }
        }
        for i in 0..2 {
          rows[i] += usize::from(line[i] > 14)
        }
      }
      if rows.iter().all(|r| *r >= 22) {
        break;
      }
    }
    assert!(rows.iter().all(|r| *r >= 22), "{mode} {rows:?}");
    assert_eq!(v.state["edit"]["history"], history);
  }

  // At fit zoom this second placement cannot show both edges at a
  // useful size. Its hover picture must show both without selecting it.
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"accent"},
    {"action":"insert","track":"accent","placement":{"id":"flash","start_ms":800,
      "end_ms":860,"source":frames["source"]}}
  ]}));
  v.change(json!({"op":"seek","tape_ms":820}));
  v.change(json!({"op":"test_monitor","control":"scene-track-first"}));
  let before = v.state.clone();
  // The two color bands are centered 208 points apart in a 256-point preview.
  let edges = |im: &image::RgbImage| {
    (0..im.height())
      .filter(|&y| {
        (0..im.width().saturating_sub(208)).any(|x| {
          matches!(im.get_pixel(x, y).0, [215..=255, ..=35, ..=35])
            && matches!(im.get_pixel(x + 208, y).0, [..=35, 215..=255, ..=35])
        })
      })
      .count()
  };
  let baseline = edges(&v.capture());
  v.change(json!({"op":"test_monitor","control":"hover-scene-track-second"}));
  std::thread::sleep(std::time::Duration::from_millis(760));
  let mut enlarged = 0;
  for _ in 0..4 {
    enlarged = edges(&v.capture());
    if enlarged >= baseline + 24 {
      break;
    }
  }
  assert!(enlarged >= baseline + 24, "rows {baseline} -> {enlarged}");
  let after = &v.call(json!({"op":"session"}))["state"];
  assert_eq!(after["tape_ms"], before["tape_ms"]);
  assert_eq!(after["view"]["scene_inspector"], "banner");
  assert_eq!(after["edit"]["history"], before["edit"]["history"]);
  v.change(json!({"op":"test_monitor","control":"option-scene-track-second"}));
  assert_eq!(v.state["view"]["scene_inspector"], "flash");
  assert_eq!(v.state["tape_ms"], 830);
  assert_eq!(v.state["edit"]["history"], before["edit"]["history"]);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "reviews an alpha movie in a private native window"]
fn scene_alpha_movie_can_skim_match_and_return_on_its_own_clock() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  let source = root.join("media/subtitle.mov");
  let ffmpeg = env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
  assert!(
    Command::new(ffmpeg)
      .args([
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=c=green@0.5:s=192x48:r=25:d=2,format=rgba"
      ])
      .args(["-c:v", "qtrle", "-pix_fmt", "argb"])
      .arg(&source)
      .status()
      .unwrap()
      .success()
  );
  let bytes = fs::read(&source).unwrap();
  let input = json!({"schema_version":1,"source_collection":"Layers","source_file":"subtitle.mov",
    "segment_id":"caption","start_ms":200,"end_ms":1600,"description":"Alpha movie","image_quality":{"score":4,"reason":"Clear edges"}});
  fs::write(root.join("clips/caption.json"), input.to_string()).unwrap();
  documents::migrate(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"text"},
    {"action":"insert","track":"text","placement":{"id":"ink","start_ms":100,"end_ms":1000,
      "source":{"kind":"clip","clip_id":"caption"},"time":{"in_ms":100}}}
  ]}));
  v.change(json!({"op":"seek","tape_ms":420}));
  let original = v.state["edit"]["history"].clone();
  v.change(json!({"op":"media_pool","action":"skim","clip_id":"caption","source_ms":420}));
  assert_eq!(v.state["pool_skim"]["ready"], true);
  v.change(json!({"op":"media_pool","action":"skim"}));
  let count = || {
    fs::read_dir(root.join("clips/.clip-review/cache"))
      .into_iter()
      .flatten()
      .flatten()
      .filter(|p| p.path().extension().is_some_and(|e| e == "mp4"))
      .count()
  };
  assert_eq!(count(), 0);
  v.change(json!({"op":"files","action":"match_layer","placement_id":"ink"}));
  assert_eq!(v.state["media"], "ready");
  assert_eq!(v.state["source_ms"], 620);
  let proxy = v.state["source_proxy"].as_bool().unwrap();
  assert_eq!(count(), usize::from(proxy));
  v.change(json!({"op":"marks","action":"set","start_ms":400,"end_ms":1000}));
  v.change(json!({"op":"test_monitor","control":"key-to-timeline"}));
  assert_eq!(v.state["tape_ms"], 420);
  v.change(json!({"op":"source_viewer","action":"load","clip_id":"caption","source_ms":620}));
  assert_eq!(v.state["source_viewer"]["ready"], true);
  assert_eq!(v.state["source_viewer"]["proxy"], proxy);
  assert_eq!(v.state["source_viewer"]["source_ms"], 620);
  assert_eq!(v.state["edit"]["history"], original);
  v.change(json!({"op":"project","action":"source","segment_id":"caption"}));
  assert_eq!(v.state["media"], "ready");
  assert_eq!(v.state["source_proxy"], proxy);
  assert_eq!(count(), usize::from(proxy));
  assert_eq!(fs::read(&source).unwrap(), bytes);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "browses primary and overlay tracks in a hidden sequence"]
fn scene_track_lookup_follows_the_playhead_without_parking_the_cut() {
  let (_folder, _, mut v) = fixture();
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
  };
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"art"},
    {"action":"track","id":"empty"},
    {"action":"track","id":"overlay-v20"},
    {"action":"insert","track":"art","placement":{"id":"wide","start_ms":0,"end_ms":400,"source":{"kind":"clip","clip_id":"intro"}}},
    {"action":"insert","track":"overlay-v20","placement":{"id":"line-09","start_ms":0,"end_ms":400,"source":{"kind":"clip","clip_id":"intro"}}},
    {"action":"insert","track":"overlay-v20","placement":{"id":"line-19","start_ms":600,"end_ms":1200,"source":{"kind":"clip","clip_id":"outro"},"surface":{"hidden":true}}}
  ]}));
  v.change(json!({"op":"view","library_scope":"all","library_query":"middle","library_mode":"grid","media_pool":false}));
  v.change(json!({"op":"seek","tape_ms":510}));
  let history = v.state["edit"]["history"].clone();
  let inspector = v.state["view"]["scene_inspector"].clone();
  let pool = json!({"op":"scene","action":"placements","pool":true});
  let lookup = json!({"op":"media_pool","action":"track","track":"overlay-v20"});
  click(&mut v, "browse-track-last");
  assert_eq!(
    v.state["view"]["library_reveal"],
    json!({"track":"overlay-v20","row":2})
  );
  assert_eq!(v.state["view"]["scene_inspector"], inspector);
  assert_eq!(v.state["tape_ms"], 510);
  assert_eq!(v.call(pool.clone())["data"]["total"], 2);
  v.change(json!({"op":"view","library_query":"V4 pattern 9"}));
  let hits = v.call(pool.clone());
  assert_eq!(hits["data"]["total"], 1);
  assert_eq!(hits["data"]["placements"][0]["id"], "line-09");
  assert!(v.state["view"]["library_reveal"]["row"].is_null());
  v.reject(json!({"op":"scene","action":"placements","pool":true,"query":"9"}));
  v.reject(json!({"op":"scene","action":"placements","track":"missing"}));
  v.reject(json!({"op":"media_pool","action":"track","track":"missing"}));
  let other = v.call(json!({"op":"scene","action":"placements","query":"V2 sample.mp4"}));
  assert_eq!(other["data"]["total"], 1);
  assert_eq!(other["data"]["placements"][0]["id"], "wide");
  v.change(json!({"op":"media_pool","action":"track","track":"empty"}));
  assert_eq!(v.call(pool.clone())["data"]["total"], 0);
  click(&mut v, "browse-track-primary");
  assert_eq!(v.state["view"]["library_scope"], "in_cut");
  assert_eq!(
    v.state["view"]["library_reveal"],
    json!({"track":"primary","row":2})
  );
  click(&mut v, "pool-back");
  assert_eq!(v.state["view"]["library_query"], "middle");
  assert_eq!(v.state["view"]["library_scope"], "all");
  assert_eq!(v.state["view"]["library_mode"], "grid");
  assert_eq!(v.state["view"]["media_pool"], false);
  assert_eq!(v.state["tape_ms"], 510);
  v.change(lookup);
  v.change(json!({"op":"seek","tape_ms":701}));
  click(&mut v, "pool-current-layer");
  assert_eq!(v.state["view"]["scene_inspector"], "line-19");
  assert_eq!(v.state["tape_ms"], 701);
  assert_eq!(v.state["edit"]["history"], history);
  // Let the visible pool finish decoding before using the poster shortcut.
  for _ in 0..5 {
    if v.call(json!({"op":"window_frame"}))["data"]["previews_pending"] == false {
      break;
    }
  }
  click(&mut v, "option-pool-current-layer");
  assert_eq!(v.state["view"]["scene_inspector"], "line-19");
  assert_eq!(v.state["tape_ms"], 900);
  assert_eq!(v.state["edit"]["history"], history);
  v.change(json!({"op":"seek","tape_ms":701}));
  v.change(json!({"op":"view","library_query":"hidden"}));
  let reveal = v.state["view"]["library_reveal"].clone();
  assert_eq!(reveal, json!({"track":"overlay-v20","row":1}));
  // The earlier revision has no additional tracks at all.
  v.change(json!({"op":"history","action":"preview","sequence_id":"first","revision":1}));
  assert_eq!(v.call(pool.clone())["data"]["total"], 0);
  assert_eq!(v.state["view"]["library_reveal"]["track"], "overlay-v20");
  v.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  assert_eq!(v.state["view"]["library_reveal"], reveal);
  assert_eq!(v.state["view"]["library_query"], "hidden");
  assert_eq!(v.state["tape_ms"], 701);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  assert!(v.state["view"]["library_reveal"].is_null());
  assert_eq!(v.state["view"]["library_query"], "middle");
  let parked=v.call(json!({"op":"scene","action":"placements","target_sequence":"first","track":"overlay-v20","query":"hidden pattern"}));
  assert_eq!(parked["state"]["sequence_id"], "second");
  assert_eq!(parked["data"]["total"], 1);
  assert_eq!(parked["data"]["placements"][0]["id"], "line-19");
}
