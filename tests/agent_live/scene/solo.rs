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

#[test]
#[ignore = "checks an offscreen monitor, scene output and the saved sequence"]
fn preview_eyes_do_not_write_a_draft_or_change_an_export() {
  let (_folder, root, mut v) = fixture();
  set_up(&mut v);
  v.change(json!({"op":"edit","action":"save"}));
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  // Frame exports are recorded in the sequence. Compare the whole file
  // between exports so any write from the monitor itself fails this test.
  let document = || fs::read(root.join("workspace/first.cut")).unwrap();
  let result = render(&mut v, &root, "frame.png", 450);
  let clean = document();
  assert_eq!(v.state["edit"]["draft_sequences"], json!([]));
  assert_eq!(sample(&v), [GREEN; 2]);
  let cursor = v.watch_cursor();
  v.change(json!({"op":"view","preview_visibility":{"tracks":{"green":false}}}));
  assert_eq!(sample(&v), [BLACK; 2]);
  assert_eq!(v.state["view"]["solo_tracks"], json!([]));
  let changed = v.watch_cursor();
  for key in ["timeline", "effects", "edit"] {
    assert_eq!(cursor[key], changed[key]);
  }
  assert_ne!(cursor["view"], changed["view"]);
  click(&mut v, "scene-track-eye");
  assert_eq!(sample(&v), [BLACK, BLUE]);
  let tracks = json!({"cards":true,"green":false});
  assert_eq!(v.state["view"]["preview_visibility"]["tracks"], tracks);
  let point = json!({"op":"scene","action":"sample","point":[0.5,0.5]});
  let frame = v.call(point.clone());
  assert_eq!(frame["data"]["hits"][0]["id"], "badge");
  assert_eq!(frame["data"]["composite_order"], json!(["wash"]));
  click(&mut v, "scene-primary-eye");
  let pixels = sample(&v);
  assert_ne!(pixels[0], BLACK);
  assert_eq!(pixels[1], BLUE);
  click(&mut v, "scene-primary-eye");
  assert_eq!(v.state["view"]["preview_visibility"]["tracks"], tracks);
  assert!(clean == document(), "The preview changed the sequence file");
  assert!(render(&mut v, &root, "again.png", 450).as_raw() == result.as_raw());
  let exported = document();
  assert_eq!(sample(&v), [BLACK, BLUE]);
  click(&mut v, "visibility-edit");
  click(&mut v, "visibility-cancel");
  assert_eq!(sample(&v), [BLACK, BLUE]);
  click(&mut v, "key-escape");
  assert_eq!(sample(&v), [GREEN; 2]);
  assert_eq!(v.state["edit"]["history"], history);
  assert_eq!(v.state["edit"]["draft_sequences"], json!([]));
  assert_eq!(v.timeline(), before);
  assert!(
    exported == document(),
    "Closing a preview wrote to the sequence"
  );
}

#[test]
#[ignore = "checks private visibility on a real edit and through solo and tab changes"]
fn preview_visibility_follows_the_tab_and_preserves_a_real_edit() {
  let (_folder, _root, mut v) = fixture();
  set_up(&mut v);
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  let trial = json!({"tracks":{"cards":true,"green":false},"placements":{"text":true}});
  for invalid in [
    json!({"tracks":{"no-such-track":true}}),
    json!({"placements":{"green":true}}),
    json!({"tracks":{"primary":"off"}}),
    json!({"place":{}}),
  ] {
    v.reject(json!({"op":"view","inspector":false,"preview_visibility":invalid}));
  }
  v.reject(json!({"op":"view","solo_tracks":["green"],"preview_visibility":trial}));
  v.change(json!({"op":"view","preview_visibility":trial}));
  assert_eq!(sample(&v), [BLACK, BLUE]);
  v.change(json!({"op":"seek","tape_ms":200}));
  let red = [255, 0, 0];
  assert_eq!(sample(&v), [red; 2]);
  click(&mut v, "shift-scene-track-eye");
  assert_eq!(sample(&v), [BLACK; 2]);
  click(&mut v, "key-escape");
  assert_eq!(sample(&v), [red; 2]);
  for down in [true, false] {
    v.change(json!({"op":"test_monitor","control":"key-b","down":down}));
    if !down {
      assert_eq!(sample(&v), [red; 2])
    }
  }
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  let empty = json!({"tracks":{},"placements":{}});
  assert_eq!(v.state["view"]["preview_visibility"], empty);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(v.state["view"]["preview_visibility"], trial);
  assert_eq!(sample(&v), [red; 2]);
  click(&mut v, "visibility-reset");
  assert_eq!(sample(&v), [GREEN; 2]);
  assert_eq!(v.state["edit"]["history"], history);
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"undo"}));
  assert_ne!(v.timeline()["timeline_id"], before["timeline_id"]);
  v.change(json!({"op":"redo"}));
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["view"]["preview_visibility"], empty);
}

#[test]
#[ignore = "checks offscreen review when the editor changes the underlying composition"]
fn preview_visibility_reconciles_changes_by_id_and_applies_only_on_confirmation() {
  let (_folder, _root, mut v) = fixture();
  set_up(&mut v);
  let trial =
    json!({"tracks":{"primary":true,"green":false,"cards":true},"placements":{"text":true}});
  v.change(json!({"op":"view","preview_visibility":trial}));
  let empty = json!({"tracks":{},"placements":{}});
  click(&mut v, "visibility-edit");
  // A newer edit must invalidate an outstanding confirmation. Absolute
  // visibility prevents an already matched switch from flipping again.
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"reorder","track":"green","index":0},
    {"action":"track","id":"cards","hidden":false},
    {"action":"remove","id":"text"}
  ]}));
  let reduced = json!({"tracks":{"primary":true,"green":false},"placements":{}});
  assert_eq!(v.state["view"]["preview_visibility"], reduced);
  let before = v.timeline();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  let colors = sample(&v);
  assert_ne!(colors[0], BLACK);
  assert_eq!(colors[1], BLUE);
  click(&mut v, "visibility-edit");
  click(&mut v, "key-escape");
  assert_eq!(v.state["view"]["preview_visibility"], reduced);
  assert_eq!(v.timeline(), before);
  click(&mut v, "visibility-edit");
  click(&mut v, "visibility-apply");
  assert_eq!(v.state["view"]["preview_visibility"], empty);
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  let list = v.call(json!({"op":"scene","action":"list"}));
  assert_eq!(list["data"]["scene"]["primary"]["hidden"], false);
  let green = &list["data"]["scene"]["tracks"][0];
  assert_eq!(green["id"], "green");
  assert_eq!(green["hidden"], true);
  assert_eq!(sample(&v), colors);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["view"]["preview_visibility"], empty);
  assert_eq!(sample(&v), [GREEN, BLUE]);
  v.change(json!({"op":"view","preview_visibility":reduced}));
  click(&mut v, "studio-program");
  assert_eq!(sample(&v), [GREEN, BLUE]);
  v.change(json!({"op":"redo"}));
  assert_eq!(sample(&v), colors);
}

#[test]
#[ignore = "checks offscreen review of an older revision while a real draft stays open"]
fn history_eyes_cannot_create_a_branch_or_overwrite_working_visibility() {
  let (_folder, root, mut v) = fixture();
  set_up(&mut v);
  v.change(json!({"op":"edit","action":"save"}));
  let saved = v.state["edit"]["history"]["head"].clone();
  let earlier = v.timeline();
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"cards","hidden":false}
  ]}));
  let working = v.timeline();
  let draft = v.state["edit"]["history"].clone();
  assert_eq!(draft["draft"], true);
  assert_ne!(working["timeline_id"], earlier["timeline_id"]);
  let file = root.join("workspace/first.cut");
  let before = fs::read(&file).unwrap();
  v.change(json!({"op":"view","preview_visibility":{"placements":{"wash":false}}}));
  let filter = v.state["view"]["preview_visibility"].clone();
  assert_eq!(sample(&v), [BLACK, BLUE]);
  v.change(json!({"op":"history","action":"preview","sequence_id":"first","revision":saved}));
  v.change(json!({"op":"seek","tape_ms":450}));
  assert_eq!(v.state["edit"]["preview_revision"], saved);
  assert_eq!(sample(&v), [GREEN; 2]);
  v.change(json!({"op":"view","preview_visibility":{"tracks":{"green":false}}}));
  assert_eq!(sample(&v), [BLACK; 2]);
  click(&mut v, "scene-track-eye");
  assert_eq!(sample(&v), [BLACK, BLUE]);
  v.reject(json!({"op":"test_monitor","control":"visibility-edit"}));
  v.reject(json!({"op":"test_monitor","control":"visibility-apply"}));
  assert_eq!(v.timeline(), earlier);
  assert_eq!(v.state["edit"]["preview_revision"], saved);
  v.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  assert_eq!(v.state["view"]["preview_visibility"], filter);
  assert_eq!(sample(&v), [BLACK, BLUE]);
  assert_eq!(v.state["edit"]["history"], draft);
  assert_eq!(v.timeline(), working);
  assert!(
    before == fs::read(file).unwrap(),
    "Review wrote to the document"
  );
}

#[test]
#[ignore = "checks both ends of the layer stack in a laptop-sized offscreen viewer"]
fn a_six_track_stack_keeps_the_top_and_bottom_eyes_available_without_scrolling() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  documents::migrate(&root);
  let layout = narrow_session(&root).join("session.json");
  let mut session: Value = serde_json::from_slice(&fs::read(&layout).unwrap()).unwrap();
  session["window"]["frame"]["size"] = json!({"width":1160, "height":768});
  fs::write(layout, session.to_string()).unwrap();
  let mut v = Viewer::launch_with(
    &root,
    &["--project", "workspace/project.cutproj", "--resume"],
  );
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let tracks: Vec<_> = (2..=7)
    .map(|i| {
      json!({
        "id":format!("v{i}"),
        "placements":[{"id":format!("input-{i}"),"start_ms":0,"end_ms":1000,
          "source":{"kind":"solid","color":[0,0,1,1]}}]
      })
    })
    .collect();
  v.change(
    json!({"op":"scene","action":"apply","edits":[{"action":"replace","scene":{"tracks":tracks}}]}),
  );
  v.change(json!({"op":"view","timeline_thumbnails":"filmstrip","video_height":0}));
  v.change(json!({"op":"seek","tape_ms":400}));
  let head = v.state["edit"]["history"]["head"].clone();
  click(&mut v, "scene-track-first");
  assert_eq!(v.state["view"]["scene_inspector"], "input-2");
  click(&mut v, "scene-top-eye");
  click(&mut v, "scene-track-eye");
  assert_eq!(
    v.state["view"]["preview_visibility"]["tracks"],
    json!({"v7":false,"v2":false})
  );
  click(&mut v, "visibility-reset");
  assert_eq!(v.state["edit"]["history"]["head"], head);
  v.change(json!({"op":"view","preview_visibility":{"tracks":{"v7":false},"placements":{"input-2":false}}}));
  // With the timeline hidden, both ends of the stack must be reachable
  // from the Inspector without scrolling the selected layer out of sight.
  click(&mut v, "timeline-panel-toggle");
  assert_eq!(v.state["view"]["timeline_collapsed"], true);
  click(&mut v, "scene-first-track-action");
  assert_eq!(v.state["view"]["preview_visibility"]["tracks"], json!({}));
  assert_eq!(
    v.state["view"]["preview_visibility"]["placements"],
    json!({"input-2":false})
  );
  assert_eq!(v.state["view"]["scene_inspector"], "input-2");
  assert_eq!(v.state["tape_ms"], 400);
  click(&mut v, "visibility-reset");
  click(&mut v, "scene-eye");
  click(&mut v, "scene-placement-eye");
  assert_eq!(
    v.state["view"]["preview_visibility"]["tracks"]["primary"],
    false
  );
  assert_eq!(
    v.state["view"]["preview_visibility"]["placements"]["input-7"],
    false
  );
  click(&mut v, "visibility-reset");
  click(&mut v, "key-t");
  assert_eq!(v.state["view"]["scene_inspector"], "input-2");
  click(&mut v, "scene-selected-eye");
  assert_eq!(
    v.state["view"]["preview_visibility"]["placements"]["input-2"],
    false
  );
  assert_eq!(v.state["edit"]["history"]["head"], head);
}

#[test]
#[ignore = "reveals an authored hidden track in the Inspector without affecting the export"]
fn inspector_track_action_never_clears_other_eyes_or_saves_a_draft() {
  let (_folder, root, mut v) = fixture();
  set_up(&mut v);
  v.change(json!({"op":"edit","action":"save"}));
  let before = v.timeline();
  let head = v.state["edit"]["history"]["head"].clone();
  click(&mut v, "scene-track-first");
  assert_eq!(v.state["view"]["scene_inspector"], "badge");
  let others = json!({"tracks":{"green":false},"placements":{"text":true}});
  v.change(json!({"op":"view","timeline_collapsed":true,"preview_visibility":others}));
  assert_eq!(v.state["view"]["preview_visibility"], others);
  assert_eq!(sample(&v), [BLACK; 2]);
  click(&mut v, "scene-selected-track-action");
  assert_eq!(sample(&v), [BLACK, BLUE]);
  assert_eq!(
    v.state["view"]["preview_visibility"],
    json!({"tracks":{"green":false,"cards":true},"placements":{"text":true}})
  );
  assert_eq!(v.state["view"]["scene_inspector"], "badge");
  assert_eq!(v.state["tape_ms"], 450);
  assert_eq!(
    render(&mut v, &root, "authored.png", 450)
      .get_pixel(160, 90)
      .0,
    GREEN
  );
  click(&mut v, "scene-selected-track-action");
  assert_eq!(sample(&v), [BLACK; 2]);
  assert_eq!(v.state["view"]["preview_visibility"], others);
  click(&mut v, "key-escape");
  assert_eq!(sample(&v), [GREEN; 2]);
  assert_eq!(v.state["edit"]["history"]["head"], head);
  assert_eq!(v.timeline()["timeline_id"], before["timeline_id"]);
  assert_eq!(v.state["edit"]["draft_sequences"], json!([]));
}

#[test]
#[ignore = "checks that changing an eye from an input comparison preserves the other temporary switches"]
fn preview_eyes_merge_back_into_a_suspended_monitor_when_leaving_a_pair() {
  let (_folder, _root, mut v) = fixture();
  set_up(&mut v);
  let history = v.state["edit"]["history"].clone();
  let trial = json!({"tracks":{"primary":true},"placements":{"text":true}});
  click(&mut v, "scene-open");
  v.change(json!({"op":"view","preview_visibility":trial}));
  click(&mut v, "scene-picture-v3");
  assert_eq!(v.state["view"]["layer_comparison"], "green");
  assert_eq!(
    v.state["view"]["preview_visibility"],
    json!({"tracks":{},"placements":{}})
  );
  click(&mut v, "scene-selected-eye");
  assert_eq!(v.state["view"]["layer_comparison"], Value::Null);
  let hidden = json!({"tracks":{"primary":true},"placements":{"text":true,"wash":false}});
  assert_eq!(v.state["view"]["preview_visibility"], hidden);
  click(&mut v, "scene-picture-v2");
  assert_eq!(v.state["view"]["layer_comparison"], "cards");
  click(&mut v, "scene-selected-track-action");
  assert_eq!(v.state["view"]["layer_comparison"], Value::Null);
  assert_eq!(
    v.state["view"]["preview_visibility"],
    json!({"tracks":{"primary":true,"cards":true},"placements":{"text":true,"wash":false}})
  );
  click(&mut v, "key-escape");
  assert_eq!(v.state["edit"]["history"], history);
}
