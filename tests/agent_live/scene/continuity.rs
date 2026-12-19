use super::*;

fn click(v: &mut Viewer, control: &str) {
  v.change(json!({"op":"test_monitor","control":control}));
}

pub(super) fn ready(v: &mut Viewer, request: Option<Value>) -> Value {
  let deadline = Instant::now() + Duration::from_secs(15);
  let current = v.state["revision"].clone();
  let query = request.clone().unwrap_or_else(|| json!({"op":"state"}));
  loop {
    let mut reply = v.call(query.clone());
    assert_eq!(reply["state"]["revision"], current);
    let data = if request.is_some() {
      reply["data"].take()
    } else {
      reply["state"]["view"]["layer_continuity"].clone()
    };
    if data["status"] == "ready" {
      v.wait_for(current.as_u64().unwrap());
      return data;
    }
    assert!(
      data["status"] == "scanning" && Instant::now() < deadline,
      "{data}"
    );
    thread::sleep(Duration::from_millis(50));
  }
}

pub(super) fn artwork(v: &mut Viewer, root: &Path) -> Value {
  let gray = [30, 30, 30, 255];
  let red = [210, 30, 30, 255];
  let blue = [30, 30, 210, 255];
  let clear = [0, 0, 0, 0];
  let files = [gray, red, gray, gray, blue, blue, gray, gray, clear, gray]
    .into_iter()
    .enumerate()
    .map(|(i, p)| {
      let path = root.join(format!("frame-{i}.png"));
      image::RgbaImage::from_pixel(160, 90, image::Rgba(p))
        .save(&path)
        .unwrap();
      path
    })
    .collect::<Vec<_>>();
  v.change(json!({"op":"scene","action":"import_frames","paths":files,"fps":30}))["source"].take()
}

#[test]
#[ignore = "checks the frame change graph and independent read-only requests offscreen"]
fn input_changes_link_to_frames_without_overwriting_the_comparison() {
  let (_folder, root, mut v) = fixture();
  let frames = artwork(&mut v, &root);
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"art"},
    {"action":"insert","track":"art","placement":{
      "id":"paper","start_ms":100,"end_ms":433,"source":frames,"surface":{"pose":{"opacity":0.0}}
    }},
    {"action":"insert","track":"art","placement":{
      "id":"ink","start_ms":600,"end_ms":940,"source":frames,
      "time":{"keys":[{"time_ms":0,"source_ms":300},{"time_ms":300,"source_ms":0}]}
    }}
  ]}));
  let edits = v.timeline();
  let history = v.state["edit"]["history"].clone();
  v.change(json!({"op":"seek","tape_ms":100}));
  click(&mut v, "scene-track-first");
  click(&mut v, "scene-compare");
  click(&mut v, "input-changes");
  let scan = ready(&mut v, None);
  assert_eq!(scan["placement_id"], "paper");
  assert_eq!(scan["frame_count"], 10);
  assert!(scan["delta"].is_null());
  assert!(v.state["view"]["layer_alpha"].is_null());
  let marks = scan["changes"].as_array().unwrap();
  assert_eq!(marks.len(), 3, "{marks:?}");
  for (i, (before, start, end, kind)) in [
    (100, 133, 166, "return"),
    (200, 233, 300, "return"),
    (333, 366, 400, "transparent"),
  ]
  .into_iter()
  .enumerate()
  {
    assert_eq!(marks[i]["start_ms"], start);
    assert_eq!(marks[i]["before_ms"], before);
    assert_eq!(marks[i]["after_ms"], end);
    assert_eq!(marks[i]["end_ms"], end);
    assert_eq!(marks[i]["kind"], kind);
  }
  let before = v.watch_cursor();
  let snapshot = v.call(json!({"op":"session"}))["data"].clone();
  let query = ready(
    &mut v,
    Some(json!({"op":"scene","action":"continuity","placement_id":"paper"})),
  );
  assert_eq!(query["changes"], scan["changes"]);
  assert_eq!(query["timeline_id"], edits["timeline_id"]);
  assert_eq!(query["sample_size"], json!([128, 72]));
  assert!(query["deltas"][0].is_null());
  assert_eq!(query["deltas"].as_array().unwrap().len(), 10);
  let other = ready(
    &mut v,
    Some(json!({"op":"scene","action":"continuity","placement_id":"ink"})),
  );
  assert_eq!(other["placement_id"], "ink");
  assert_eq!(other["changes"][0]["start_ms"], 633);
  assert_eq!(other["changes"][0]["kind"], "transparent");
  assert_eq!(before, v.watch_cursor());
  assert_eq!(v.call(json!({"op":"session"}))["data"], snapshot);
  assert_eq!(v.state["view"]["layer_continuity"], scan);
  for (id, at) in [
    ("change-next", 133),
    ("change-next", 233),
    ("change-next", 366),
    ("change-next", 133),
    ("shift-change-next", 366),
    ("shift-change-next", 233),
  ] {
    click(&mut v, id);
    assert_eq!(v.state["tape_ms"], at);
    assert_eq!(v.state["view"]["layer_continuity"]["sample_ms"], at);
  }
  click(&mut v, "change-strip");
  assert!([233, 266].contains(&v.state["tape_ms"].as_u64().unwrap()));
  click(&mut v, "input-white");
  assert_eq!(
    v.state["view"]["layer_continuity"]["changes"],
    scan["changes"]
  );
  v.change(json!({"op":"seek","tape_ms":520}));
  assert!(v.state["view"]["layer_continuity"].is_null());
  v.reject(json!({"op":"test_monitor","control":"change-next"}));
  v.change(json!({"op":"seek","tape_ms":705}));
  let reversed = ready(&mut v, None);
  assert_eq!(reversed["changes"], other["changes"]);
  click(&mut v, "layer-contribution");
  assert!(v.state["view"]["layer_continuity"].is_null());
  click(&mut v, "scene-compare-close");
  assert_eq!(v.timeline(), edits);
  assert_eq!(v.state["edit"]["history"], history);
}

#[test]
#[ignore = "keeps the primary scan inside the dominant shot when tabs reuse IDs"]
fn primary_changes_follow_the_cut_and_reject_a_stale_target() {
  let (_folder, _root, mut v) = fixture();
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(
    json!({"op":"scene","action":"apply","edits":[{"action":"primary","patch":{"hidden":true}}]}),
  );
  v.change(json!({"op":"seek","tape_ms":120}));
  click(&mut v, "inspect-hidden-layers");
  click(&mut v, "scene-compare");
  assert_eq!(v.state["view"]["layer_comparison"], "primary");
  click(&mut v, "input-changes");
  let active = ready(&mut v, None);
  assert_eq!(active["shot_id"], "first-shot-id");
  assert_eq!(active["frame_count"], 10);
  assert_eq!(active["end_ms"], 320);
  let head = v.state["edit"]["history"]["head"].clone();
  for extra in [
    json!({}),
    json!({"shot_id":"no-such-shot"}),
    json!({"shot_id":"first-shot-id","placement_id":"other"}),
    json!({"shot_id":"first-shot-id","time_ms":320}),
    json!({"placement_id":"unknown"}),
    json!({"shot_id":"first-shot-id","limit":2}),
  ] {
    let mut request = extra;
    request["op"] = json!("scene");
    request["action"] = json!("continuity");
    v.reject(request);
  }
  let query = ready(
    &mut v,
    Some(
      json!({"op":"scene","action":"continuity","shot_id":"first-shot-id","target_sequence":"second"}),
    ),
  );
  assert_eq!(query["sequence_id"], "second");
  assert_eq!(query["end_ms"], 840);
  assert_eq!(query["frame_count"], 26);
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.state["view"]["layer_continuity"], active);
  v.change(json!({"op":"seek","tape_ms":320}));
  let incoming = ready(&mut v, None);
  assert_eq!(incoming["shot_id"], "cutaway");
  assert_eq!(incoming["start_ms"], 333);
  assert!(incoming["sample_ms"].is_null());
  click(&mut v, "input-changes");
  assert!(v.state["view"]["layer_continuity"].is_null());
  assert_eq!(v.state["edit"]["history"]["head"], head);
}

#[test]
#[ignore = "checks neighbor previews over the current Program in the offscreen GPUI scene"]
fn a_stationary_pointer_previews_the_next_event_after_a_seek() {
  let (_folder, root, mut v) = fixture();
  let frames = artwork(&mut v, &root);
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"background"},
    {"action":"track","id":"art"},
    {"action":"insert","track":"background","placement":{
      "id":"plate","start_ms":0,"end_ms":600,"source":{"kind":"solid","color":[0.05,0.9,0.03,1]}
    }},
    {"action":"insert","track":"art","placement":{
      "id":"paper","start_ms":100,"end_ms":433,"source":frames,"surface":{"pose":{"opacity":0.0}}
    }}
  ]}));
  v.change(json!({"op":"seek","tape_ms":100}));
  click(&mut v, "scene-track-second");
  click(&mut v, "scene-compare");
  click(&mut v, "input-changes");
  let data = ready(&mut v, None);
  assert_eq!(data["placement_id"], "paper");
  let before = v.timeline();
  let paired = |image: &image::RgbImage, channel: usize| {
    // The isolated red or blue flash occupies one or two columns of
    // the tooltip, with the unchanged green Program directly beneath.
    let saturated =
      |p: &image::Rgb<u8>, i: usize| p[i] > 158 && p[(i + 1) % 3] < 92 && p[(i + 2) % 3] < 92;
    let mut span = None;
    for (y, row) in image.rows().enumerate() {
      let mut first = 0;
      for (x, p) in row.enumerate() {
        if !saturated(p, channel) {
          first = x + 1;
        }
        if x + 1 >= first + 90 {
          span = Some(((first + 45) as u32, y as u32));
          break;
        }
      }
      if span.is_some() {
        break;
      }
    }
    let Some((x, y)) = span else { return false };
    let rows = (y..image.height())
      .take_while(|&y| saturated(image.get_pixel(x, y), channel))
      .count() as u32;
    rows >= 50
      && (y + rows..(y + rows * 3).min(image.height()))
        .filter(|&y| saturated(image.get_pixel(x, y), 1))
        .count()
        > 30
  };
  click(&mut v, "hover-change-next");
  for (time, channel) in [(100, 0), (166, 2)] {
    if time != 100 {
      v.change(json!({"op":"seek","tape_ms":time}));
    }
    thread::sleep(Duration::from_millis(760));
    let deadline = Instant::now() + Duration::from_secs(8);
    while !paired(&v.capture(), channel) {
      assert!(
        Instant::now() < deadline,
        "missing channel {channel} above the green Program at {time}"
      );
      thread::sleep(Duration::from_millis(80));
    }
    assert_eq!(v.state["tape_ms"], time);
  }
  assert_eq!(v.timeline(), before);
}
