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
  // The shelf extends into the last 20 ms of shot one, too.
  v.change(json!({"op":"view","library_query":"room 44 v2"}));
  let partial = v.call(json!({"op":"clips","pool":true}));
  assert_eq!(partial["data"]["total"], 2);
  assert_eq!(partial["data"]["clips"][0]["program"]["tape_ms"], 310);
  for query in ["room 44 v2 cutaway", "00:00.620", "cutaway"] {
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
  assert_eq!(
    v.call(json!({"op":"clips","pool":true}))["data"]["total"],
    2
  );
  v.change(json!({"op":"view","library_query":"reading cutaway"}));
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

#[test]
#[ignore = "checks short and overlapping Program matches with real poster pixels"]
fn program_search_reveals_late_layers_at_the_frame_that_matched() {
  let (_folder, _root, mut v) = fixture();
  v.change(json!({"op":"scene","action":"apply","edits":[{"action":"replace","scene":{
    "primary":{"hidden":true},"tracks":[
      {"id":"captions","placements":[
        {"id":"line-36","start_ms":320,"end_ms":820,"source":{"kind":"solid","color":[0,1,0,1]}},
        {"id":"line-37","start_ms":820,"end_ms":1100,"source":{"kind":"solid","color":[1,0,0,1]}}]},
      {"id":"effect","placements":[
        {"id":"glint","start_ms":880,"end_ms":900,"source":{"kind":"solid","color":[0,0,1,1]}}]}
  ]}}]}));
  let edit = v.state["edit"].clone();
  let timeline = v.timeline();
  v.change(
    json!({"op":"view","media_pool":true,"library_mode":"grid","media_pool_width":272,
    "library_scope":"program","library_query":"cutaway line-37"}),
  );
  let data = sample(&v);
  assert_eq!(data["shot"], 2);
  let frame = &data["program"];
  assert_eq!(frame["tape_ms"], 870);
  assert_eq!(frame["source_ms"], 750);
  assert_eq!(
    frame["match"],
    json!({"start_ms":820,"end_ms":920,"placement_ids":["line-37"]})
  );
  poster(&v, [255, 0, 0]);
  choose(&mut v, "select");
  assert_eq!(v.state["tape_ms"], 870);
  v.change(json!({"op":"media_pool","action":"test_pointer","row":1,"anchor":0.5,"open":true}));
  assert_eq!(v.state["view"]["scene_inspector"], "line-37");
  assert_eq!(v.state["tape_ms"], 870);
  v.change(json!({"op":"view","library_mode":"list"}));
  choose(&mut v, "source");
  assert_eq!(v.state["source_viewer"]["source_ms"], 750);
  v.change(json!({"op":"source_viewer","action":"hide"}));
  v.change(json!({"op":"view","library_query":"line-37 glint"}));
  let pair = sample(&v);
  assert_eq!(pair["program"]["tape_ms"], 890);
  assert_eq!(
    pair["program"]["match"]["placement_ids"],
    json!(["line-37", "glint"])
  );
  poster(&v, [0, 0, 255]);
  for query in ["line-36 line-37", "line-36 glint", "v3 line-36"] {
    v.change(json!({"op":"view","library_query":query}));
    assert_eq!(
      v.call(json!({"op":"clips","pool":true}))["data"]["total"],
      0
    );
  }
  v.change(json!({"op":"view","library_query":"line-37"}));
  let hits = v.call(json!({"op":"clips","pool":true}));
  assert_eq!(hits["data"]["total"], 2);
  assert_eq!(hits["data"]["clips"][1]["program"]["tape_ms"], 1010);
  v.change(json!({"op":"view","library_query":"cutaway"}));
  assert_eq!(sample(&v)["program"]["tape_ms"], 620);
  assert!(sample(&v)["program"]["match"].is_null());
  poster(&v, [0, 255, 0]);
  v.change(json!({"op":"view","library_query":""}));
  assert_eq!(
    v.call(json!({"op":"clips","pool":true}))["data"]["clips"][1]["program"]["tape_ms"],
    620
  );
  assert_eq!(v.state["edit"], edit);
  assert_eq!(v.timeline(), timeline);
}

#[test]
#[ignore = "keeps numbered names on their own layer and excludes zero-opacity intervals"]
fn program_queries_bind_numbers_to_the_input_and_respect_fade_boundaries() {
  let (_folder, _root, mut v) = fixture();
  v.change(
    json!({"op":"scene","action":"apply","edits":[{"action":"replace","scene":{
    "tracks":[
      {"id":"captions","name":"Sample","placements":[
        {"id":"line-23","start_ms":0,"end_ms":820,"source":{"kind":"solid","color":[0,1,0,1]}},
        {"id":"line-24","start_ms":820,"end_ms":920,"source":{"kind":"solid","color":[1,0,0,1]},
          "surface":{"pose":{"opacity":0},"keys":[
            {"time_ms":19,"pose":{"opacity":0}},
            {"time_ms":20,"pose":{"opacity":1}},
            {"time_ms":21,"pose":{"opacity":0}}]}}]},
      {"id":"banners","placements":[
        {"id":"flag-24","start_ms":0,"end_ms":840,"source":{"kind":"solid","color":[0,0,1,1]}},
        {"id":"flag-25","start_ms":840,"end_ms":1100,"source":{"kind":"solid","color":[0,0,1,1]}}]}
    ]}}]}),
  );
  v.change(json!({"op":"view","media_pool":true,"library_scope":"program"}));
  let before = v.timeline();
  for query in [
    "v2 24",
    "captions 24",
    "sample 24",
    "line-24",
    "line-24 flag-25",
  ] {
    v.change(json!({"op":"view","library_query":query}));
    let item = sample(&v);
    assert_eq!(item["shot_id"], "cutaway");
    assert_eq!(item["program"]["tape_ms"], 840);
    assert_eq!(item["program"]["match"]["start_ms"], 840);
    assert_eq!(item["program"]["match"]["end_ms"], 841);
  }
  for query in [
    "v2 2",
    "captions 25",
    "banners 23",
    "line-24 flag-24",
    "line-23 flag-25",
  ] {
    v.change(json!({"op":"view","library_query":query}));
    assert_eq!(
      v.call(json!({"op":"clips","pool":true}))["data"]["total"],
      0,
      "{query}"
    );
  }
  v.change(json!({"op":"view","library_scope":"layers","library_query":"v2 2"}));
  assert_eq!(
    v.call(json!({"op":"scene","action":"placements","pool":true}))["data"]["total"],
    0
  );
  assert_eq!(v.timeline(), before);
}
