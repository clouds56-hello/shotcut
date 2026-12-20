//! Verify navigation through the real GPUI player and immutable export.
use super::*;

#[path = "observer/playback.rs"]
mod playback;

fn click(v: &mut Viewer, control: &str) {
  v.change(json!({"op":"test_monitor","control":control}));
}

fn check_edit(v: &Viewer, timeline: &Value, history: &Value) {
  assert_eq!(v.timeline()["timeline_id"], timeline["timeline_id"]);
  assert_eq!(v.timeline()["effects_id"], timeline["effects_id"]);
  assert_eq!(v.state["edit"]["history"], *history);
  assert_eq!(v.state["edit"]["draft_sequences"], json!([]));
}

fn scene(v: &mut Viewer) {
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"primary","patch":{"world":true}},
    {"action":"track","id":"sky"},
    {"action":"insert","track":"sky","placement":{"id":"banner","start_ms":80,"end_ms":530,
      "source":{"kind":"solid","color":[0,1,0,1]},
      "surface":{"world":true,"pose":{"width":0.8,"height":0.4,"z":0.15}}}},
    {"action":"track","id":"type"},
    {"action":"insert","track":"type","placement":{"id":"label","start_ms":560,"end_ms":950,
      "source":{"kind":"solid","color":[1,0,0,1]},
      "surface":{"pose":{"x":1.05,"y":0.5,"width":0.65,"height":0.5}}}},
    {"action":"camera","camera":{},"keys":[
      {"time_ms":290,"camera":{"x":0.55,"zoom":1.2,"z":1.15}},
      {"time_ms":622,"camera":{"x":0.50,"zoom":1.17,"z":1.22}},
      {"time_ms":900,"camera":{"x":0.48,"zoom":1.12,"z":1.25}}
    ]}
  ]}));
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"view","media_pool":false,"inspector":false,"zoom":"fit"}));
}

#[test]
#[ignore = "plays a hidden native sequence and checks the external monitor"]
fn observer_gestures_keep_one_picture_clock_and_leave_the_export_and_history_alone() {
  let (_dir, root, mut v) = fixture();
  scene(&mut v);
  v.change(json!({"op":"seek","tape_ms":144}));
  let before = render(&mut v, &root, "camera-before.png", 144);
  let timeline = v.timeline();
  let history = v.state["edit"]["history"].clone();
  let initial = v.state["tape_ms"].clone();
  assert_eq!(v.state["view"]["perspective"], "camera");
  click(&mut v, "studio-canvas");
  let display = &v.state["view"]["observer"]["displayed"];
  assert_eq!(display["at_ms"], initial);
  assert_eq!(display["flat"], false);
  assert_eq!(display["layers"].as_array().unwrap().len(), 2);
  assert_eq!(display["lens"]["perspective"], "canvas");
  assert_eq!(display["camera_point"], Value::Null);
  let camera = display["camera"].clone();
  let first = v.capture();
  let first_picture = v.state["preload"]["first_picture_ms"].as_u64().unwrap();
  v.change(json!({"op":"test_monitor","control":"observer-picture","drag_px":63}));
  assert_eq!(v.state["preload"]["first_picture_ms"], first_picture);
  let pan = v.state["view"]["observer"]["pan"].clone();
  assert!(pan[0].as_f64().unwrap() > 0.);
  assert_eq!(v.state["playing"], false);
  assert!(
    first != v.capture(),
    "Panning should move the observer picture"
  );
  click(&mut v, "studio-scene");
  let original = v.state["view"]["observer"].clone();
  assert_eq!(v.state["preload"]["first_picture_ms"], first_picture);
  assert_eq!(original["pan"], json!([0.0, 0.0]));
  assert!(original["displayed"]["camera_point"].is_array());
  click(&mut v, "observer-track-2");
  assert_eq!(v.state["view"]["scene_inspector"], "banner");
  assert_eq!(v.state["tape_ms"], initial);
  v.change(json!({"op":"test_monitor","control":"observer-picture","drag_px":-77}));
  let observer = &v.state["view"]["observer"];
  assert_ne!(observer["yaw_deg"], original["yaw_deg"]);
  assert_ne!(observer["displayed"]["gate"], original["displayed"]["gate"]);
  assert_eq!(observer["displayed"]["camera"], camera);
  assert_eq!(
    observer["displayed"]["lens"]["yaw_deg"],
    observer["yaw_deg"]
  );
  assert_eq!(v.state["tape_ms"], initial);
  click(&mut v, "observer-inset");
  click(&mut v, "observer-guides");
  click(&mut v, "observer-spread");
  let observer = &v.state["view"]["observer"];
  assert_eq!(observer["spread"], true);
  assert_eq!(observer["guides"], false);
  assert_eq!(observer["camera_inset"], false);
  click(&mut v, "observer-reset");
  assert_eq!(v.state["view"]["observer"]["yaw_deg"], original["yaw_deg"]);
  click(&mut v, "key-viewer-tools");
  click(&mut v, "observer-top");
  assert_eq!(v.state["view"]["observer"]["pitch_deg"], 89.0);
  click(&mut v, "key-viewer-fit");
  assert_eq!(
    v.state["view"]["observer"]["pitch_deg"],
    original["pitch_deg"]
  );
  click(&mut v, "key-viewer-guides");
  assert_eq!(v.state["view"]["observer"]["guides"], true);
  click(&mut v, "key-viewer-tools");
  let external = render(&mut v, &root, "camera-after.png", 144);
  assert!(
    before == external,
    "Observer navigation changed export pixels"
  );
  v.change(json!({"op":"view","perspective":"canvas"}));
  assert_eq!(v.state["view"]["observer"]["pan"], pan);
  click(&mut v, "observer-inset");
  click(&mut v, "observer-camera");
  assert_eq!(v.state["view"]["perspective"], "camera");
  assert_eq!(v.state["tape_ms"], initial);
  check_edit(&v, &timeline, &history);
}

#[test]
#[ignore = "scrubs a hidden sequence through cuts on a local time ruler"]
fn observer_shot_timeline_follows_subsecond_shots_and_preserves_shared_layers() {
  let (_dir, _root, mut v) = fixture();
  scene(&mut v);
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  v.change(json!({"op":"seek","tape_ms":182}));
  click(&mut v, "timeline-shots");
  let shot = &v.state["view"]["shot"];
  assert_eq!(shot["number"], 1);
  assert_eq!(shot["shot_id"], "first-shot-id");
  assert_eq!(shot["end_ms"], 320);
  assert_eq!(shot["local_ms"], 182);
  assert_eq!(shot["shared_placements"], json!(["banner"]));
  click(&mut v, "hover-shot-scrub");
  assert_eq!(v.state["tape_ms"], 182);
  assert_eq!(v.state["view"]["shot"]["number"], 1);
  click(&mut v, "shot-card-2");
  assert_eq!(v.state["view"]["shot"]["local_ms"], 0);
  click(&mut v, "timeline-shot-detail");
  assert_eq!(v.state["view"]["timeline_mode"], "shot");
  assert_eq!(v.state["view"]["shot"]["duration_ms"], 600);
  v.change(json!({"op":"seek","shot_id":"cutaway","shot_ms":127}));
  assert_eq!(v.state["tape_ms"], 447);
  v.reject(json!({"op":"seek","shot_ms":600}));
  v.reject(json!({"op":"seek","shot_ms":12,"source_ms":240}));
  assert_eq!(v.state["view"]["shot"]["tracks"], json!([1, 2, 3]));
  assert_eq!(
    v.state["view"]["shot"]["shared_placements"],
    json!(["banner", "label"])
  );
  click(&mut v, "shot-scrub");
  let local = v.state["view"]["shot"]["local_ms"].as_u64().unwrap();
  assert!(local.abs_diff(300) <= 2);
  assert_eq!(v.state["tape_ms"], 320 + local);
  click(&mut v, "shot-camera-keys");
  assert_eq!(v.state["tape_ms"], 622);
  assert_eq!(v.state["view"]["shot"]["local_ms"], 302);
  click(&mut v, "shot-next");
  assert_eq!(v.state["view"]["shot"]["number"], 3);
  assert_eq!(v.state["view"]["timeline_layer_rows"], json!([3]));
  assert_eq!(v.state["tape_ms"], 920);
  click(&mut v, "shot-prev");
  click(&mut v, "shot-prev");
  assert_eq!(v.state["view"]["timeline_layer_rows"], json!([2]));
  v.change(json!({"op":"seek","tape_ms":320}));
  assert_eq!(v.state["view"]["shot"]["local_ms"], 0);
  click(&mut v, "timeline-tracks");
  assert_eq!(v.state["view"]["timeline_mode"], "tracks");
  check_edit(&v, &before, &history);
}

#[test]
#[ignore = "follows the active shot inputs alongside the playing area without replacing its tracks"]
fn observer_inputs_follow_the_cut_and_stay_linked_to_the_spatial_inspector() {
  let (_dir, _root, mut v) = fixture();
  scene(&mut v);
  let timeline = v.timeline();
  let history = v.state["edit"]["history"].clone();
  v.change(json!({"op":"view","timeline_mode":"shots","perspective":"scene"}));
  click(&mut v, "double-shot-card-2");
  assert_eq!(v.state["view"]["timeline_mode"], "shot");
  assert_eq!(v.state["view"]["shot"]["number"], 2);
  v.change(json!({"op":"seek","tape_ms":420}));
  click(&mut v, "shot-inputs");
  assert_eq!(v.state["view"]["storyboard"]["inputs_only"], true);
  assert_eq!(v.state["view"]["storyboard"]["shot_id"], "cutaway");
  assert_eq!(v.state["view"]["storyboard"]["inputs"], 3);
  assert_eq!(v.state["view"]["timeline_collapsed"], false);
  click(&mut v, "shots-jump-1");
  assert_eq!(v.state["view"]["perspective"], "scene");
  assert_eq!(v.state["view"]["scene_inspector"], "banner");
  assert_eq!(v.state["tape_ms"], 420);
  click(&mut v, "shot-next");
  assert_eq!(v.state["view"]["storyboard"]["inputs"], 2);
  assert_eq!(
    v.state["view"]["storyboard"]["shot_id"],
    v.state["view"]["shot"]["shot_id"]
  );
  click(&mut v, "timeline-shots");
  assert_eq!(v.state["view"]["storyboard"]["inputs_only"], true);
  click(&mut v, "shot-inputs-close");
  assert!(v.state["view"]["storyboard"].is_null());
  v.change(json!({"op":"media_pool","action":"shot_inputs"}));
  assert_eq!(v.state["view"]["timeline_mode"], "shots");
  click(&mut v, "project-shots");
  assert_eq!(v.state["view"]["timeline_collapsed"], true);
  assert!(v.state["view"]["storyboard"]["inputs_only"].is_null());
  click(&mut v, "timeline-shot-detail");
  assert_eq!(v.state["view"]["timeline_mode"], "shot");
  assert!(v.state["view"]["storyboard"].is_null());
  check_edit(&v, &timeline, &history);
}

#[test]
#[ignore = "navigates with unsaved edits in an offscreen project"]
fn observer_navigation_leaves_existing_drafts_and_undo_steps_alone() {
  let (_dir, _root, mut v) = fixture();
  let initial = v.timeline();
  v.change(json!({"op":"trim","shots":[{"shot_id":"cutaway","start_ms":320}]}));
  let draft = v.timeline();
  let edit = v.state["edit"].clone();
  v.change(json!({"op":"view","timeline_mode":"shot","perspective":"scene"}));
  v.change(json!({"op":"test_monitor","control":"observer-picture","drag_px":89}));
  v.change(json!({"op":"view","perspective":"canvas","observer":{"zoom":2.2,"pan":[0.1,0.25]}}));
  v.change(json!({"op":"view","perspective":"camera","timeline_mode":"shots"}));
  assert_eq!(v.state["edit"]["history"], edit["history"]);
  assert_eq!(v.state["edit"]["draft_sequences"], edit["draft_sequences"]);
  assert_eq!(v.timeline(), draft);
  v.change(json!({"op":"undo"}));
  // An explicit undo appends a revision in a sequence document. It must
  // undo the trim itself in one step, without walking through view changes.
  let reverted = v.timeline();
  assert_eq!(reverted["shots"], initial["shots"]);
  assert_eq!(reverted["effects_id"], initial["effects_id"]);
  assert_ne!(reverted["timeline_id"], draft["timeline_id"]);
  assert_eq!(v.state["edit"]["can_redo"], true);
  assert_eq!(
    v.state["edit"]["history"]["count"],
    edit["history"]["count"].as_u64().unwrap() + 1
  );
  assert_eq!(
    v.state["edit"]["history"]["checkpoint"],
    edit["history"]["checkpoint"]
  );
  v.change(json!({"op":"redo"}));
  assert_eq!(v.timeline()["shots"], draft["shots"]);
}

#[test]
#[ignore = "checks per-sequence observer preferences and validation in a hidden viewer"]
fn observer_isolates_tabs_and_rejects_invalid_changes_atomically() {
  let (_dir, _root, mut v) = fixture();
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  v.reject(json!({"op":"view","observer":{"zoom":2.}}));
  v.reject(
    json!({"op":"view","timeline_mode":"shot","perspective":"canvas","observer":{"yaw_deg":20}}),
  );
  v.reject(json!({"op":"view","perspective":"scene","observer":{"pan":[-9,0]}}));
  v.reject(json!({"op":"view","perspective":"scene","timeline_mode":"shot","mixer":true}));
  assert_eq!(v.state["view"]["perspective"], "camera");
  assert_eq!(v.state["view"]["timeline_mode"], "tracks");
  v.change(json!({"op":"view","timeline_mode":"shot","perspective":"scene","observer":{"yaw_deg":230,"pitch_deg":18.5,"zoom":1.5,"pan":[0,-0.1]}}));
  assert_eq!(v.state["view"]["observer"]["yaw_deg"], -130.0);
  assert_eq!(v.state["view"]["observer"]["displayed"]["flat"], true);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  assert_eq!(v.state["view"]["perspective"], "camera");
  assert_eq!(v.state["view"]["timeline_mode"], "tracks");
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(v.state["view"]["perspective"], "scene");
  assert_eq!(v.state["view"]["timeline_mode"], "shot");
  assert_eq!(
    v.state["view"]["observer"]["displayed"]["lens"]["yaw_deg"],
    -130.0
  );
  v.change(json!({"op":"view","timeline_options":true}));
  assert_eq!(v.state["view"]["timeline_mode"], "tracks");
  let marks = v.state["timeline_marks"].clone();
  click(&mut v, "timeline-shot-detail");
  assert_eq!(v.state["view"]["timeline_mode"], "shot");
  assert_eq!(v.state["timeline_marks"], marks);
  assert_eq!(v.state["view"]["timeline_options"], false);
  v.change(json!({"op":"view","mixer":true}));
  assert_eq!(v.state["view"]["timeline_mode"], "tracks");
  click(&mut v, "timeline-shots");
  assert_eq!(v.state["view"]["mixer"], false);
  check_edit(&v, &before, &history);
}

#[test]
#[ignore = "uses native hidden monitor controls at the minimum review window size"]
fn observer_modes_and_local_seeking_work_with_a_narrow_viewer() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  documents::migrate(&root);
  narrow_session(&root);
  let mut v = Viewer::launch_with(
    &root,
    &["--project", "workspace/project.cutproj", "--resume"],
  );
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  scene(&mut v);
  v.change(json!({"op":"view","media_pool":true,"inspector":true}));
  v.change(json!({"op":"seek","tape_ms":167}));
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  let clock = v.state["tape_ms"].clone();
  let cursor = v.watch_cursor();
  click(&mut v, "timeline-shots");
  click(&mut v, "studio-canvas");
  click(&mut v, "sequence-frame-rate");
  assert_eq!(v.state["view"]["playback_options"], true);
  assert_eq!(v.state["view"]["timeline_mode"], "shots");
  assert_eq!(v.state["playback_preview"]["forward_width"], 640);
  click(&mut v, "close-playback-options");
  let live = v.watch_cursor();
  for key in ["timeline", "edit", "effects", "cut"] {
    assert_eq!(cursor[key], live[key], "Unexpected change to {key}");
  }
  assert_ne!(cursor["view"], live["view"]);
  assert_eq!(v.state["tape_ms"], clock);
  click(&mut v, "option-observer-picture");
  let target = v.state["view"]["scene_inspector"].clone();
  click(&mut v, "option-observer-picture");
  let second = v.state["view"]["scene_inspector"].clone();
  assert!(target == "banner" || second == "banner");
  assert!(target == "primary" || second == "primary");
  assert_eq!(v.state["tape_ms"], clock);
  click(&mut v, "studio-scene");
  click(&mut v, "timeline-shot-detail");
  click(&mut v, "sequence-frame-rate");
  assert_eq!(v.state["view"]["playback_options"], true);
  assert_eq!(v.state["view"]["timeline_mode"], "shot");
  click(&mut v, "close-playback-options");
  click(&mut v, "observer-guides");
  assert_eq!(v.state["view"]["observer"]["guides"], false);
  click(&mut v, "shot-scrub");
  assert!(v.state["tape_ms"].as_u64().unwrap().abs_diff(160) <= 2);
  click(&mut v, "observer-camera");
  assert_eq!(v.state["view"]["perspective"], "camera");
  click(&mut v, "timeline-tracks");
  assert_eq!(v.state["view"]["timeline_mode"], "tracks");
  check_edit(&v, &before, &history);
}

#[test]
#[ignore = "updates one active and one parked cut under a stationary observer"]
fn observer_redraws_real_agent_edits_without_leaking_view_state_between_cuts() {
  let (_dir, _root, mut v) = fixture();
  // The editor only accepts targeted writes to open sequence documents.
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  scene(&mut v);
  v.change(json!({"op":"seek","tape_ms":170}));
  v.change(json!({"op":"view","perspective":"scene","observer":{"yaw_deg":-60,"zoom":1.15},"timeline_mode":"shot"}));
  v.change(json!({"op":"media_pool","action":"shot_inputs"}));
  let history = v.state["edit"]["history"].clone();
  let timeline = v.timeline();
  let picture = v.state["view"]["observer"]["displayed"].clone();
  v.change(
    json!({"op":"scene","action":"apply","target_sequence":"second","edits":[
      {"action":"track","id":"underlay"}
    ]}),
  );
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["tape_ms"], 170);
  assert_eq!(v.state["view"]["observer"]["displayed"], picture);
  assert_eq!(v.state["edit"]["draft_sequences"], json!(["second"]));
  v.change(
    json!({"op":"scene","action":"apply","target_sequence":"first","edits":[
      {"action":"patch","id":"banner","patch":{"surface":{"pose":{"z":0.42}}}}
    ]}),
  );
  let view = &v.state["view"];
  let rendered = &view["observer"]["displayed"];
  assert_eq!(view["storyboard"]["inputs_only"], true);
  assert_eq!(view["timeline_mode"], "shot");
  assert_eq!(view["perspective"], "scene");
  assert_eq!(rendered["at_ms"], 170);
  assert_eq!(rendered["lens"], picture["lens"]);
  assert_ne!(rendered["layers"], picture["layers"]);
  assert_eq!(rendered["camera"], picture["camera"]);
  let edited = v.state["edit"].clone();
  assert_eq!(
    edited["history"]["count"],
    history["count"].as_u64().unwrap() + 1
  );
  v.change(json!({"op":"view","observer":{"zoom":1.4,"pan":[0.1,0.1]}}));
  assert_eq!(v.state["edit"]["history"], edited["history"]);
  assert_eq!(
    v.state["edit"]["draft_sequences"],
    edited["draft_sequences"]
  );
  v.change(json!({"op":"undo","target_sequence":"first"}));
  assert!((v.state["view"]["observer"]["zoom"].as_f64().unwrap() - 1.4).abs() < 0.0001);
  assert_eq!(
    v.state["edit"]["history"]["count"],
    history["count"].as_u64().unwrap() + 2
  );
  assert_eq!(
    v.state["edit"]["history"]["checkpoint"],
    history["checkpoint"]
  );
  let restored = v.timeline();
  assert_eq!(restored["effects_id"], timeline["effects_id"]);
  assert_eq!(restored["shots"], timeline["shots"]);
  let visible = v.state["edit"]["history"].clone();
  v.change(json!({"op":"undo","target_sequence":"second"}));
  assert_eq!(v.state["edit"]["history"], visible);
  assert_eq!(v.state["view"]["perspective"], "scene");
  assert_eq!(v.state["view"]["timeline_mode"], "shot");
}

#[test]
#[ignore = "groups contiguous shots without merging repeated chapter names"]
fn observer_chapters_follow_the_shot_order_and_jump_without_authoring_marks() {
  let (_dir, _root, mut v) = fixture();
  let prior = v.call(json!({"op":"storyboard","action":"guide","sequence_id":"first"}));
  v.change(
    json!({"op":"storyboard","action":"set_guide","sequence_id":"first",
    "if_guide":prior["data"]["guide_id"],"guide":{"shots":{
      "first-shot-id":{"chapter":"Dawn"},
      "cutaway":{"chapter":"Noon"},
      "second-shot-id":{"chapter":"Dawn"}
    }}}),
  );
  let timeline = v.timeline();
  let history = v.state["edit"]["history"].clone();
  let marks = v.state["timeline_marks"].clone();
  v.change(json!({"op":"view","perspective":"canvas","timeline_mode":"shots"}));
  for (number, ms, name) in [(3, 920, "Dawn"), (2, 320, "Noon"), (1, 0, "Dawn")] {
    click(&mut v, &format!("shot-chapter-{number}"));
    assert_eq!(v.state["tape_ms"], ms);
    assert_eq!(v.state["view"]["shot"]["chapter"], name);
    assert_eq!(v.state["view"]["perspective"], "canvas");
  }
  assert_eq!(v.state["timeline_marks"], marks);
  check_edit(&v, &timeline, &history);
}

#[test]
#[ignore = "checks preview-only visibility and view navigation against the saved sequence bytes"]
fn observer_visibility_and_position_do_not_follow_each_other_into_the_edit() {
  let (_dir, root, mut v) = fixture();
  scene(&mut v);
  let doc = || fs::read(root.join("workspace/first.cut")).unwrap();
  let original = doc();
  v.change(json!({"op":"seek","tape_ms":240}));
  let initial = v.timeline();
  let history = v.state["edit"]["history"].clone();
  v.change(
    json!({"op":"view","timeline_mode":"shot","perspective":"scene",
    "observer":{"pitch_deg":-20,"yaw_deg":54},"preview_visibility":{"tracks":{"primary":false}}}),
  );
  let layers = |v: &Viewer| {
    v.state["view"]["observer"]["displayed"]["layers"]
      .as_array()
      .unwrap()
      .iter()
      .map(|layer| layer["track"].as_u64().unwrap())
      .collect::<Vec<_>>()
  };
  assert_eq!(layers(&v), [2]);
  click(&mut v, "studio-canvas");
  assert_eq!(layers(&v), [2]);
  v.change(json!({"op":"view","preview_visibility":{"placements":{"banner":false}}}));
  assert_eq!(layers(&v), [1]);
  click(&mut v, "studio-scene");
  assert_eq!(
    v.state["view"]["observer"]["displayed"]["lens"]["yaw_deg"],
    54.
  );
  assert_eq!(layers(&v), [1]);
  v.change(json!({"op":"view","preview_visibility":{}}));
  assert_eq!(layers(&v).len(), 2);
  v.change(json!({"op":"view","solo_tracks":["sky"]}));
  assert_eq!(layers(&v), [2]);
  click(&mut v, "studio-program");
  assert_eq!(v.state["view"]["perspective"], "camera");
  assert_eq!(v.state["view"]["solo_tracks"], json!(["sky"]));
  click(&mut v, "studio-program");
  assert_eq!(v.state["view"]["solo_tracks"], json!([]));
  assert_eq!(v.state["tape_ms"], 240);
  check_edit(&v, &initial, &history);
  assert!(
    doc() == original,
    "Changing the viewpoint or preview visibility altered a cut file"
  );
}

#[test]
#[ignore = "moves a synchronized inset without orbiting or starting a draft"]
fn observer_inset_drag_keeps_both_cameras_and_the_playhead_still() {
  let (_dir, _root, mut v) = fixture();
  v.change(json!({"op":"seek","tape_ms":215}));
  let timeline = v.timeline();
  let history = v.state["edit"]["history"].clone();
  click(&mut v, "studio-canvas");
  let start = v.state["view"]["observer"].clone();
  assert_eq!(start["inset_position"], json!([1.0, 1.0]));
  let first = v.capture();
  v.change(json!({"op":"test_monitor","control":"observer-camera","drag_px":-195}));
  let position = v.state["view"]["observer"]["inset_position"].clone();
  assert!(position[0].as_f64().unwrap() < 1.);
  assert_eq!(position[1], 1.);
  assert!(first != v.capture());
  assert_eq!(v.state["view"]["perspective"], "canvas");
  assert_eq!(v.state["view"]["observer"]["displayed"], start["displayed"]);
  click(&mut v, "studio-scene");
  assert_eq!(v.state["view"]["observer"]["inset_position"], position);
  v.reject(json!({"op":"view","observer":{"inset_position":[1.01,0.],"zoom":1.4}}));
  v.change(json!({"op":"view","observer":{"inset_position":[0.,0.25]}}));
  click(&mut v, "observer-camera");
  assert_eq!(v.state["view"]["perspective"], "camera");
  assert_eq!(v.state["tape_ms"], 215);
  assert_eq!(v.state["edit"]["draft_sequences"], json!([]));
  check_edit(&v, &timeline, &history);
}

#[test]
#[ignore = "checks a native layered shot before and after separating the screen graphics"]
fn observer_spacing_separates_overlays_without_moving_world_layers_or_export_pixels() {
  let (_dir, root, mut v) = fixture();
  scene(&mut v);
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"second_caption"},
    {"action":"insert","track":"second_caption","placement":{"id":"caption","start_ms":300,"end_ms":920,
      "source":{"kind":"solid","color":[0,0,1,1]},
      "surface":{"pose":{"x":1.05,"y":0.5,"width":0.65,"height":0.5}}}}
  ]}));
  v.change(json!({"op":"edit","action":"save"}));
  let timeline = v.timeline();
  let history = v.state["edit"]["history"].clone();
  v.change(json!({"op":"seek","tape_ms":650}));
  let output = render(&mut v, &root, "before-separation.png", 650);
  v.change(json!({"op":"view","perspective":"scene","observer":{"yaw_deg":0,"pitch_deg":0}}));
  let layer = |v: &Viewer, track: u64| {
    v.state["view"]["observer"]["displayed"]["layers"]
      .as_array()
      .unwrap()
      .iter()
      .find(|l| l["track"] == track)
      .unwrap()
      .clone()
  };
  let world = layer(&v, 1);
  let gate = v.state["view"]["observer"]["displayed"]["gate"].clone();
  let original = layer(&v, 3)["projection"].clone();
  assert_eq!(layer(&v, 4)["projection"], original);
  click(&mut v, "observer-spread");
  assert_eq!(layer(&v, 1), world);
  assert_eq!(v.state["view"]["observer"]["displayed"]["gate"], gate);
  let position = |l: Value| {
    let p = &l["projection"]["corners"][0];
    p[0].as_f64().unwrap() / p[3].as_f64().unwrap() / 2.
  };
  assert!(position(layer(&v, 3)) - position(layer(&v, 4)) > 0.04);
  let offset = layer(&v, 4)["inspection_offset"].clone();
  click(&mut v, "observer-track-4");
  assert_eq!(v.state["view"]["scene_inspector"], "caption");
  assert!(output == render(&mut v, &root, "after-separation.png", 650));
  v.change(json!({"op":"seek","tape_ms":470}));
  assert_eq!(layer(&v, 4)["inspection_offset"], offset);
  assert_eq!(layer(&v, 2)["inspection_offset"], json!([0., 0.]));
  v.change(json!({"op":"seek","tape_ms":650}));
  click(&mut v, "observer-spread");
  assert_eq!(layer(&v, 4)["projection"], original);
  check_edit(&v, &timeline, &history);
}
