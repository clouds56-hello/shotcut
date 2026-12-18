use super::*;

fn click(v: &mut Viewer, control: &str) {
  v.change(json!({"op":"test_monitor","control":control}));
}

fn sample(v: &Viewer) -> [[u8; 3]; 2] {
  let window = v.capture();
  let w = &v.state["view"]["panel_widths"];
  let origin = w["media_pool"].as_u64().unwrap() as u32;
  let width = w["viewer"].as_u64().unwrap() as u32;
  let y = (play_button_y(v, &window) + 80) / 2;
  [1, 4].map(|i| window.get_pixel(origin + i * width / 8, y).0)
}

fn set_up(v: &mut Viewer) {
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"primary","patch":{"hidden":true}},
    {"action":"track","id":"cards","hidden":true},
    {"action":"insert","track":"cards","placement":{"id":"text","start_ms":0,"end_ms":400,
      "source":{"kind":"solid","color":[1,0,0,1]},"surface":{"hidden":true}}},
    {"action":"insert","track":"cards","placement":{"id":"badge","start_ms":400,"end_ms":800,
      "source":{"kind":"solid","color":[0,0,1,1]},"surface":{"pose":{"width":0.5,"height":0.5}}}},
    {"action":"track","id":"green"},
    {"action":"insert","track":"green","placement":{"id":"wash","start_ms":0,"end_ms":1200,
      "source":{"kind":"solid","color":[0,1,0,1]}}}
  ]}));
  v.change(json!({"op":"seek","tape_ms":450}));
}

const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const BLACK: [u8; 3] = [0, 0, 0];

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn solo_changes_the_monitor_and_hit_testing_but_leaves_the_edit_and_output_intact() {
  let (_folder, root, mut v) = fixture();
  set_up(&mut v);
  let head = v.state["edit"]["history"]["head"].clone();
  let timeline = v.timeline();
  let scene = v.call(json!({"op":"scene","action":"list"}))["data"].clone();
  assert_eq!(sample(&v), [GREEN; 2]);
  click(&mut v, "shift-scene-track-eye");
  assert_eq!(v.state["view"]["solo_tracks"], json!(["cards"]));
  assert_eq!(v.state["view"]["solo_gap"], false);
  assert_eq!(sample(&v), [BLACK, BLUE]);
  let query = json!({"op":"scene","action":"sample","point":[0.5,0.5]});
  let pick = v.call(query.clone());
  assert_eq!(pick["data"]["coverage"], "texture");
  assert_eq!(pick["data"]["hits"][0]["id"], "badge");
  assert_eq!(pick["data"]["composite_order"], json!(["wash"]));
  assert_eq!(
    render(&mut v, &root, "authored.png", 450)
      .get_pixel(160, 90)
      .0,
    GREEN
  );
  assert_eq!(sample(&v), [BLACK, BLUE]);
  click(&mut v, "scene-primary-eye");
  assert_eq!(v.state["view"]["solo_tracks"], json!(["cards", "primary"]));
  let both = sample(&v);
  assert_ne!(both[0], BLACK);
  assert_eq!(both[1], BLUE);
  click(&mut v, "shift-scene-primary-eye");
  for (at, gap) in [
    (399, true),
    (400, false),
    (799, false),
    (800, true),
    (450, false),
  ] {
    v.change(json!({"op":"seek","tape_ms":at}));
    assert_eq!(v.state["view"]["solo_gap"], gap);
    assert_eq!(sample(&v), [BLACK, if gap { BLACK } else { BLUE }]);
  }
  for down in [true, false] {
    v.change(json!({"op":"test_monitor","control":"key-b","down":down}));
    if down {
      assert_eq!(v.state["view"]["solo_tracks"], json!([]));
    } else {
      assert_eq!(v.state["view"]["solo_tracks"], json!(["cards"]));
      assert_eq!(sample(&v), [BLACK, BLUE]);
    }
  }
  click(&mut v, "scene-solo-exit");
  assert_eq!(sample(&v), [GREEN; 2]);
  click(&mut v, "shift-scene-primary-eye");
  assert_eq!(v.state["view"]["solo_tracks"], json!(["primary"]));
  assert_eq!(sample(&v)[0], both[0]);
  click(&mut v, "key-escape");
  assert_eq!(v.state["view"]["solo_tracks"], json!([]));
  assert_eq!(sample(&v), [GREEN; 2]);
  assert_eq!(v.timeline(), timeline);
  assert_eq!(v.state["edit"]["history"]["head"], head);
  assert_eq!(v.call(json!({"op":"scene","action":"list"}))["data"], scene);
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn solo_follows_track_ids_across_tab_changes_and_edits() {
  let (_folder, _root, mut v) = fixture();
  set_up(&mut v);
  let head = v.state["edit"]["history"]["head"].clone();
  let solo = json!({"op":"view","solo_tracks":["cards"]});
  v.change(solo.clone());
  for invalid in [
    json!(["cards", "cards"]),
    json!(["primary", "not-a-track"]),
    json!(["badge"]),
  ] {
    v.reject(json!({"op":"view","solo_tracks":invalid,"inspector":false}));
  }
  assert_eq!(sample(&v), [BLACK, BLUE]);
  click(&mut v, "option-scene-track-eye");
  assert_eq!(v.state["view"]["layer_comparison"], "cards");
  assert_eq!(v.state["view"]["solo_tracks"], json!([]));
  v.change(solo.clone());
  assert!(v.state["view"]["layer_comparison"].is_null());
  click(&mut v, "studio-program");
  assert_eq!(v.state["view"]["solo_tracks"], json!([]));
  assert_eq!(sample(&v), [GREEN; 2]);
  v.change(solo.clone());
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  assert_eq!(v.state["view"]["solo_tracks"], json!([]));
  v.change(
    json!({"op":"scene","target_sequence":"first","action":"apply","edits":[
      {"action":"reorder","track":"cards","index":1}
    ]}),
  );
  assert_eq!(v.state["sequence_id"], "second");
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(v.state["view"]["solo_tracks"], json!(["cards"]));
  assert_eq!(sample(&v), [BLACK, BLUE]);
  v.change(json!({"op":"view","solo_tracks":["cards","green"]}));
  assert_eq!(sample(&v), [GREEN, BLUE]);
  v.change(json!({"op":"scene","action":"apply","edits":[{"action":"remove_track","id":"cards"}]}));
  assert_eq!(v.state["view"]["solo_tracks"], json!(["green"]));
  v.change(json!({"op":"scene","action":"apply","edits":[{"action":"remove_track","id":"green"}]}));
  assert_eq!(v.state["view"]["solo_tracks"], json!([]));
  assert_eq!(sample(&v), [BLACK; 2]);
  assert_eq!(
    v.state["edit"]["history"]["head"].as_u64(),
    head.as_u64().map(|n| n + 3)
  );
  v.change(json!({"op":"undo"}));
  assert_eq!(sample(&v), [GREEN; 2]);
  v.change(json!({"op":"view","solo_tracks":["primary","green"]}));
  v.change(json!({"op":"view","solo_tracks":[]}));
  assert_eq!(v.state["view"]["solo_tracks"], json!([]));
}
