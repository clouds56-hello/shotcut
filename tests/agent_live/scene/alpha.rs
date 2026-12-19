use super::*;

fn ready(v: &mut Viewer) -> Value {
  wait_for_scan(v, "ready")
}

fn wait_for_scan(v: &mut Viewer, status: &str) -> Value {
  // A background scan never holds transport or the main wait fence.
  let deadline = Instant::now() + Duration::from_secs(12);
  loop {
    v.state = v.call(json!({"op":"state"}))["state"].take();
    let result = &v.state["view"]["layer_alpha"];
    if result["status"] == status {
      // Ensure the rendered click targets also refer to this scan.
      v.wait_for(v.state["revision"].as_u64().unwrap());
      return v.state["view"]["layer_alpha"].clone();
    }
    assert!(
      result["status"] == "scanning" && Instant::now() < deadline,
      "{result}"
    );
    thread::sleep(Duration::from_millis(40));
  }
}

fn frame_strip(v: &mut Viewer, root: &Path, alpha: &[u8], fps: u32) -> Value {
  let files = alpha
    .iter()
    .enumerate()
    .map(|(i, &a)| {
      let f = root.join(format!("tile-{i}.png"));
      image::RgbaImage::from_pixel(96, 54, image::Rgba([40, 80, 255, a]))
        .save(&f)
        .unwrap();
      f
    })
    .collect::<Vec<_>>();
  v.change(json!({"op":"scene","action":"import_frames","paths":files,"fps":fps}))["source"].take()
}

fn click(v: &mut Viewer, control: &str) {
  v.change(json!({"op":"test_monitor","control":control}));
}

#[test]
#[ignore = "checks exact alpha gaps and navigation in an offscreen viewer"]
fn scene_alpha_strip_finds_holes_on_the_shared_frame_grid_and_preserves_the_edit() {
  let (_folder, root, mut v) = fixture();
  let frames = frame_strip(&mut v, &root, &[0, 255, 0, 255, 0, 0, 90, 0, 255, 0], 30);
  let blank = frame_strip(&mut v, &root, &[0, 0], 30);
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"paper"},
    {"action":"insert","track":"paper","placement":{
      "id":"first-page","start_ms":100,"end_ms":433,"source":frames,
      "surface":{"pose":{"opacity":0.0}}
    }},
    {"action":"insert","track":"paper","placement":{
      "id":"blank-page","start_ms":600,"end_ms":750,"source":blank
    }},
    {"action":"insert","track":"paper","placement":{
      "id":"return","start_ms":900,"end_ms":1199,"source":frames,
      "time":{"keys":[{"time_ms":0,"source_ms":266},{"time_ms":266,"source_ms":0}]}
    }}
  ]}));
  let before = v.timeline();
  let edits = v.call(json!({"op":"scene","action":"list"}))["data"].take();
  let head = v.state["edit"]["history"]["head"].clone();
  v.change(json!({"op":"seek","tape_ms":134}));
  click(&mut v, "scene-track-first");
  click(&mut v, "scene-compare");
  click(&mut v, "input-alpha");
  let scan = ready(&mut v);
  assert_eq!(scan["frame_count"], 10);
  assert_eq!(scan["sample_ms"], 133);
  assert_eq!(scan["coverage"], 1.);
  assert_eq!(scan["fully_transparent"], false);
  assert_eq!(
    scan["gaps"],
    json!([
      {"start_ms":166,"end_ms":200},{"start_ms":233,"end_ms":300},{"start_ms":333,"end_ms":366}
    ])
  );
  for (button, time) in [
    ("alpha-next", 166),
    ("alpha-next", 233),
    ("shift-alpha-next", 166),
    ("shift-alpha-next", 333),
    ("alpha-next", 166),
  ] {
    click(&mut v, button);
    assert_eq!(v.state["tape_ms"], time);
    assert_eq!(v.state["view"]["layer_alpha"]["coverage"], 0.);
    assert_eq!(v.state["view"]["scene_inspector"], "first-page");
  }
  click(&mut v, "alpha-strip");
  assert!([233, 266].contains(&v.state["tape_ms"].as_u64().unwrap()));
  click(&mut v, "input-white");
  assert!(v.state["view"]["layer_alpha"].is_null());
  v.reject(json!({"op":"test_monitor","control":"alpha-next"}));
  click(&mut v, "input-alpha");
  v.change(json!({"op":"seek","tape_ms":500}));
  assert!(v.state["view"]["layer_alpha"].is_null());
  v.change(json!({"op":"seek","tape_ms":633}));
  let fade = ready(&mut v);
  assert_eq!(fade["placement_id"], "blank-page");
  assert_eq!(fade["fully_transparent"], true);
  assert_eq!(fade["gaps"], json!([]));
  v.change(json!({"op":"seek","tape_ms":900}));
  let reversed = ready(&mut v);
  assert_eq!(reversed["placement_id"], "return");
  assert_eq!(reversed["gaps"][0]["start_ms"], 933);
  assert_eq!(reversed["gaps"][0]["end_ms"], 966);
  click(&mut v, "layer-contribution");
  assert!(v.state["view"]["layer_alpha"].is_null());
  click(&mut v, "scene-compare-close");
  assert_eq!(v.timeline(), before);
  assert_eq!(v.call(json!({"op":"scene","action":"list"}))["data"], edits);
  assert_eq!(v.state["edit"]["history"]["head"], head);
}

#[test]
#[ignore = "distinguishes unavailable artwork from transparency in an offscreen composition"]
fn scene_alpha_scan_retries_missing_artwork_and_respects_repeats() {
  let (_folder, root, mut v) = fixture();
  let source = frame_strip(&mut v, &root, &[10, 0, 255], 10);
  let last = source["files"][2].as_str().unwrap();
  let asset = root
    .join("clips/.clip-review/scene")
    .join(format!("{last}.png"));
  let moved = asset.with_extension("offline");
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"sheets"},
    {"action":"insert","track":"sheets","placement":{
      "id":"page","start_ms":0,"end_ms":712,"source":source,
      "time":{"repeat":true}
    }}
  ]}));
  let head = v.state["edit"]["history"]["head"].clone();
  v.change(json!({"op":"seek","tape_ms":33}));
  click(&mut v, "scene-track-first");
  click(&mut v, "scene-compare");
  fs::rename(&asset, &moved).unwrap();
  click(&mut v, "input-alpha");
  let missing = wait_for_scan(&mut v, "unavailable");
  assert!(missing.get("gaps").is_none());
  assert!(missing.get("coverage").is_none());
  v.reject(json!({"op":"test_monitor","control":"alpha-next"}));
  click(&mut v, "input-grid");
  fs::rename(&moved, &asset).unwrap();
  click(&mut v, "input-alpha");
  let scan = ready(&mut v);
  assert_eq!(scan["end_ms"], 712);
  assert_eq!(
    scan["gaps"],
    json!([
      {"start_ms":100,"end_ms":200},{"start_ms":400,"end_ms":500}
    ])
  );
  assert_eq!(v.state["edit"]["history"]["head"], head);
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"patch","id":"page","patch":{"time":{"in_ms":200,"repeat":false}}}
  ]}));
  let after = ready(&mut v);
  assert_eq!(after["gaps"], json!([]));
  assert_eq!(after["coverage"], 1.);
  click(&mut v, "input-black");
  assert!(v.state["view"]["layer_alpha"].is_null());
}
