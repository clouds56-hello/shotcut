use super::*;

fn sample(v: &Viewer) -> Value {
  let results = v.call(json!({"op":"clips","pool":true}));
  assert_eq!(results["data"]["total"], 1);
  results["data"]["clips"][0].clone()
}

fn poster(v: &Viewer, expected: [u8; 3]) {
  let width = v.state["view"]["panel_widths"]["media_pool"]
    .as_u64()
    .unwrap() as u32;
  for _ in 0..30 {
    let image = v.capture();
    let count = image
      .enumerate_pixels()
      .filter(|(x, _, p)| *x < width && p.0 == expected)
      .count();
    if count >= 1500 {
      return;
    }
    std::thread::sleep(Duration::from_millis(20));
  }
  panic!("Missing {expected:?} Program poster in the Media Pool");
}

fn choose(v: &mut Viewer, click: &str) {
  v.capture();
  v.change(json!({"op":"media_pool","action":"test_pointer","row":1,"anchor":0.5,"click":click}));
}

#[test]
#[ignore = "compares rendered pool pixels, navigation and edits in a hidden window"]
fn program_cards_follow_the_edit_independently_of_preview_eyes_and_solo() {
  let (_folder, _root, mut v) = fixture();
  let change = |color: [u8; 4], name: &str| {
    json!({"op":"scene","action":"apply","edits":[
    {"action":"replace","scene":{"primary":{"hidden":true},"tracks":[
    {"id":"screen","name":name,"placements":[
    {"id":"shelf-44","start_ms":300,"end_ms":900,"source":{"kind":"solid","color":color}}]},
    {"id":"hidden","hidden":true,"placements":[
    {"id":"absent","start_ms":0,"end_ms":1200,"source":{"kind":"solid","color":[1,1,1,1]}}]},
    {"id":"transparent","placements":[{"id":"faded","start_ms":0,"end_ms":1200,
      "surface":{"pose":{"opacity":0}},"source":{"kind":"solid","color":[1,1,1,1]}}]}
    ]}}]})
  };
  v.change(change([1, 0, 0, 1], "Reading room"));
  v.change(json!({"op":"view","media_pool":true,"library_mode":"grid","media_pool_width":272}));
  v.change(json!({"op":"test_monitor","control":"pool-program"}));
  let timeline = v.timeline();
  let edit = v.state["edit"].clone();
  assert_eq!(v.state["view"]["library_scope"], "program");
  for query in ["room 44 v2", "00:00.620", "cutaway"] {
    v.change(json!({"op":"view","library_query":query}));
    let shot = sample(&v);
    assert_eq!(shot["shot"], 2);
    assert_eq!(shot["clip_id"], "intro");
    assert_eq!(shot["program"]["tape_ms"], 620);
    assert_eq!(shot["program"]["source_ms"], 500);
    assert_eq!(shot["program"]["primary_active"], false);
    let layers = shot["program"]["layers"].as_array().unwrap();
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0]["placement_id"], "shelf-44");
  }
  poster(&v, [255, 0, 0]);
  v.change(
    json!({"op":"view","library_mode":"list","preview_visibility":{"tracks":{"screen":false}}}),
  );
  choose(&mut v, "select");
  assert_eq!(v.state["tape_ms"], 620);
  assert_eq!(
    v.state["view"]["preview_visibility"]["tracks"]["screen"],
    false
  );
  assert!(v.state["pool_skim"].is_null());
  poster(&v, [255, 0, 0]);
  v.change(json!({"op":"view","solo_tracks":["primary"]}));
  poster(&v, [255, 0, 0]);
  v.change(json!({"op":"view","solo_tracks":[]}));
  v.change(json!({"op":"view","preview_visibility":{}}));
  assert_eq!(v.timeline(), timeline);
  assert_eq!(v.state["edit"], edit);
  v.change(json!({"op":"view","library_query":"reading"}));
  v.change(change([0, 1, 0, 1], "Garden"));
  assert_eq!(
    v.call(json!({"op":"clips","pool":true}))["data"]["total"],
    0
  );
  v.change(json!({"op":"view","library_query":"garden"}));
  poster(&v, [0, 255, 0]);
  v.change(json!({"op":"undo"}));
  assert_eq!(
    v.call(json!({"op":"clips","pool":true}))["data"]["total"],
    0
  );
  v.change(json!({"op":"view","library_query":"reading"}));
  poster(&v, [255, 0, 0]);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  assert_eq!(
    v.call(json!({"op":"clips","pool":true}))["data"]["total"],
    0
  );
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(sample(&v)["shot"], 2);
  poster(&v, [255, 0, 0]);
}

#[test]
#[ignore = "checks Program and original source clocks through a freeze and dissolve"]
fn program_card_click_seeks_the_sample_or_opens_its_retimed_source() {
  let (_folder, _root, mut v) = fixture();
  v.change(
    json!({"op":"speed","action":"set_curve","shot_id":"first-shot-id",
    "speed":{"rate":2,"keyframes":[{"source_ms":1160,"hold_ms":160}]}}),
  );
  v.change(
    json!({"op":"transition","action":"set","from":"first-shot-id",
    "to":"cutaway","kind":"dissolve","duration_ms":80}),
  );
  v.change(
    json!({"op":"view","library_scope":"program","media_pool":true,
    "library_query":"first-shot","library_mode":"grid","skim":true}),
  );
  let timeline = v.timeline();
  let shot = sample(&v);
  assert_eq!(shot["program"]["tape_ms"], 140);
  assert_eq!(shot["program"]["source_ms"], 1160);
  choose(&mut v, "select");
  assert_eq!(v.state["shot_id"], "first-shot-id");
  assert_eq!(v.state["tape_ms"], 140);
  assert_eq!(v.state["effects"]["view"], "program");
  assert!(v.state["pool_skim"].is_null());
  v.change(json!({"op":"view","library_mode":"list"}));
  choose(&mut v, "source");
  assert_eq!(v.state["source_viewer"]["source_ms"], 1160);
  assert_eq!(v.state["tape_ms"], 140);
  assert_eq!(v.timeline(), timeline);
}

fn card(v: &Viewer, row: usize) -> image::RgbImage {
  let end = Instant::now() + Duration::from_secs(10);
  loop {
    let frame = v.call(json!({"op":"window_frame"}));
    let data = &frame["data"];
    assert!(Instant::now() < end, "Posters did not settle");
    if data["previews_pending"] != false {
      thread::sleep(Duration::from_millis(40));
      continue;
    }
    let path = v
      .socket
      .parent()
      .unwrap()
      .join("clips/.clip-review/ui-checks")
      .join(data["file"].as_str().unwrap());
    let image = image::open(path).unwrap().into_rgb8();
    let r = &data["pool_thumbnails"][row.to_string()];
    let [x, y, w, h] = serde_json::from_value::<[u32; 4]>(r.clone()).expect("Fully visible card");
    return image::imageops::crop_imm(&image, x, y, w, h).to_image();
  }
}

fn difference(card: &image::RgbImage, frame: &image::RgbImage) -> f32 {
  let (w, h) = card.dimensions();
  let frame = image::imageops::resize(frame, w, h, image::imageops::FilterType::Triangle);
  let mut total = 0;
  let mut count = 0;
  // Exclude the selection border and timecode.
  for y in 4..h - 20 {
    for x in 4..w - 4 {
      for (a, b) in card
        .get_pixel(x, y)
        .0
        .into_iter()
        .zip(frame.get_pixel(x, y).0)
      {
        total += u32::from(a.abs_diff(b));
        count += 1;
      }
    }
  }
  total as f32 / count as f32
}

#[test]
#[ignore = "compares authored camera and grade pixels against a rendered output frame"]
fn program_poster_tracks_camera_and_color_edits_and_undo() {
  let (_folder, root, mut v) = fixture();
  v.change(json!({"op":"view","media_pool":true,"media_pool_width":332,
    "library_grid_columns":1,"library_scope":"program","library_mode":"grid","library_query":"cutaway"}));
  let before = card(&v, 2);
  let at = sample(&v)["program"]["tape_ms"].as_u64().unwrap();
  let source = render(&mut v, &root, "plain.png", at);
  let raw = difference(&before, &source);
  assert!(raw < 10., "Plain frame error {raw}");
  let time = v.state["tape_ms"].clone();
  v.change(
    json!({"op":"shot","action":"patch","shot_id":"cutaway","patch":{
    "camera":{"keyframes":[{"time_ms":0,"center_x":0.4,"center_y":0.6,"zoom":2}]},
    "color":{"exposure":0.8},"filters":{"vignette":0.45}}}),
  );
  let edited = card(&v, 2);
  let expected = render(&mut v, &root, "graded.png", at);
  let processed = difference(&edited, &expected);
  assert!(processed < 10., "Processed frame error {processed}");
  assert!(difference(&edited, &source) > 25.);
  assert_eq!(v.state["tape_ms"], time);
  v.change(json!({"op":"undo"}));
  assert!(difference(&card(&v, 2), &source) < 10.);
}
