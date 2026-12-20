use super::*;

fn list(v: &Viewer) -> Vec<Value> {
  v.call(json!({"op":"assets","action":"list"}))["data"]["assets"]
    .as_array()
    .unwrap()
    .clone()
}

fn register(id: &Value) -> Value {
  json!({"op":"assets","action":"register_image","asset_id":id})
}

#[test]
#[ignore = "checks still registration and a single scene edit in a hidden viewer"]
fn register_image_reuses_a_clip_without_touching_the_view_or_cut() {
  let (_folder, root) = project();
  photo(&root.join("media/base.png"), [234, 12, 16]);
  fs::copy(root.join("score.wav"), root.join("media/voice.wav")).unwrap();
  let launch = || Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  let mut v = launch();
  let caps = v.call(json!({"op":"capabilities"}))["data"].take();
  assert!(
    caps["assets_actions"]
      .as_array()
      .unwrap()
      .contains(&json!("register_image"))
  );
  let items = list(&v);
  let id = &items[0]["asset_id"];
  let song = &items[1]["asset_id"];
  let op = register(id);
  v.reject(register(song));
  v.reject(json!({"op":"assets","action":"reveal_image","clip_id":"intro"}));
  v.reject(register(&json!("unknown")));
  v.reject(json!({"op":"assets","action":"register_image","asset_id":id,"duration_ms":300}));
  v.change(op.clone());
  let receipt = v.state["assets"]["registered_image"].clone();
  assert_eq!(receipt["asset_id"], *id);
  assert_eq!(receipt["created"], true, "{}", v.state["assets"]);
  assert_eq!(receipt["max_hold_ms"], 60_000);
  assert!(!receipt.to_string().contains('/'));
  let clip = &receipt["clip_id"];
  assert!(clip.as_str().unwrap().starts_with("still-"));
  assert_eq!(v.state["assets"]["open"], false);
  assert!(v.state["assets"]["selected"].is_null());
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"seek","tape_ms":530}));
  v.change(json!({"op":"assets","action":"open"}));
  prepare(&mut v, song);
  v.change(json!({"op":"assets","action":"seek","position_ms":721}));
  v.change(json!({"op":"assets","action":"search","query":"voice"}));
  v.change(json!({"op":"assets","action":"focus","viewer":"timeline"}));
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  v.change(op.clone());
  assert_eq!(v.state["assets"]["registered_image"]["created"], false);
  assert_eq!(v.state["assets"]["registered_image"]["clip_id"], *clip);
  assert_eq!(v.state["assets"]["selected"]["asset_id"], *song);
  assert!(v.state["assets"]["selected_clip_id"].is_null());
  assert_eq!(v.state["assets"]["position_ms"], 721);
  assert_eq!(v.state["assets"]["query"], "voice");
  assert_eq!(v.state["assets"]["focus"], "timeline");
  assert_eq!(v.state["tape_ms"], 530);
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["edit"]["history"], history);
  let mut apply = json!({"op":"scene","action":"apply","if_timeline":before["timeline_id"],"dry_run":true,"edits":[
    {"action":"replace_shot","shot_id":"cutaway","clip_id":clip,"start_ms":0,"end_ms":600},
    {"action":"track","id":"top"},
    {"action":"insert","track":"top","placement":{"id":"layer","start_ms":10,"end_ms":200,"source":{"kind":"clip","clip_id":clip}}}
  ]});
  let plan = v.call(apply.clone())["data"].take();
  assert_eq!(plan["applied"], false);
  assert_eq!(v.timeline(), before);
  apply["dry_run"] = json!(false);
  v.change(apply);
  let after = v.timeline();
  assert_eq!(after["timeline_id"], plan["timeline_id"]);
  assert_eq!(after["duration_ms"], before["duration_ms"]);
  assert_eq!(after["shots"][1]["clip_id"], *clip);
  assert_eq!(after["shots"][1]["kind"], "image");
  assert_eq!(v.state["tape_ms"], 530);
  let frame = scene::render(&mut v, &root, "registered.png", 530);
  let center = frame.get_pixel(frame.width() / 2, frame.height() / 2);
  assert!(center[0] > 184 && center[1] < 48, "{center:?}");
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"redo"}));
  assert_eq!(v.timeline(), after);
  v.change(json!({"op":"edit","action":"save"}));
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  fs::remove_file(root.join("media/base.png")).unwrap();
  let mut v = launch();
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(v.timeline(), after);
  let pinned = &list(&v)[0]["asset_id"];
  assert_ne!(*pinned, *id);
  prepare(&mut v, pinned);
  assert_eq!(v.state["assets"]["selected_clip_id"], *clip);
  v.change(register(pinned));
  assert_eq!(v.state["assets"]["registered_image"]["created"], false);
  assert_eq!(v.state["assets"]["registered_image"]["clip_id"], *clip);
}

#[test]
#[ignore = "checks independent audio and image selections across imports and rescans"]
fn register_image_and_import_keep_auditioning_without_reusing_a_changed_source() {
  let (_folder, root) = project();
  let original = root.join("media/title.png");
  let other = root.join("title.png");
  photo(&original, [17, 227, 40]);
  photo(&other, [234, 110, 16]);
  fs::copy(root.join("score.wav"), root.join("media/voice.wav")).unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  let items = list(&v);
  let photo_id = &items[0]["asset_id"];
  let song = &items[1]["asset_id"];
  v.change(json!({"op":"assets","action":"open"}));
  v.change(json!({"op":"assets","action":"search","query":"voice"}));
  prepare(&mut v, song);
  v.change(json!({"op":"assets","action":"seek","position_ms":252}));
  v.change(json!({"op":"assets","action":"play"}));
  v.change(json!({"op":"assets","action":"import","paths":[other,original]}));
  let imported = v.state["assets"]["imported_ids"][0].clone();
  assert_ne!(imported, *photo_id);
  assert_eq!(v.state["assets"]["imported_ids"][1], *photo_id);
  assert_eq!(v.state["assets"]["playing"], true);
  assert_eq!(v.state["assets"]["matches"], 1);
  assert_eq!(v.state["assets"]["selected"]["asset_id"], *song);
  v.change(json!({"op":"assets","action":"refresh"}));
  assert_eq!(v.state["assets"]["playing"], true);
  assert!(v.state["assets"]["position_ms"].as_u64().unwrap() > 252);
  v.change(json!({"op":"assets","action":"pause"}));
  let cursor = v.state["assets"]["position_ms"].clone();
  v.change(register(&imported));
  assert_eq!(v.state["assets"]["position_ms"], cursor);
  let alternate = v.state["assets"]["registered_image"]["clip_id"].clone();
  assert!(alternate.is_string());
  prepare(&mut v, photo_id);
  assert!(v.state["assets"]["selected_clip_id"].is_null());
  photo(&original, [62, 45, 236]);
  v.change(register(photo_id));
  assert!(v.state["assets"]["error"].is_string());
  assert!(v.state["assets"]["registered_image"].is_null());
  v.change(json!({"op":"assets","action":"refresh"}));
  assert!(v.state["assets"]["selected"].is_null());
  assert_eq!(v.state["assets"]["ready"], false);
  assert_eq!(v.state["assets"]["query"], "voice");
  v.reject(register(photo_id));
  let source = list(&v)
    .into_iter()
    .find(|a| a["kind"] == "image" && a["imported"] == false)
    .unwrap();
  assert_ne!(source["asset_id"], *photo_id);
  v.change(register(&source["asset_id"]));
  assert_eq!(v.state["assets"]["registered_image"]["created"], true);
  assert_ne!(v.state["assets"]["registered_image"]["clip_id"], alternate);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "adds a photo to Clips by clicking the hidden native browser and dock"]
fn register_image_button_works_in_the_browser_and_dock_without_inserting_a_shot() {
  let (_folder, root) = project();
  photo(&root.join("media/plate.png"), [24, 229, 48]);
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
  };
  click(&mut v, "assets-open");
  assert_eq!(v.state["assets"]["layout"], "browser");
  click(&mut v, "asset-first");
  click(&mut v, "asset-register");
  assert_eq!(v.state["assets"]["registered_image"]["created"], true);
  let first = v.state["assets"]["selected_clip_id"].clone();
  assert!(first.is_string());
  assert_eq!(v.state["assets"]["layout"], "browser");
  click(&mut v, "asset-locate");
  assert_eq!(v.state["assets"]["open"], false);
  assert_eq!(v.state["clip_id"], first);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let before = v.timeline();
  click(&mut v, "assets-open");
  click(&mut v, "asset-shorter");
  photo(&root.join("media/added.png"), [23, 2, 240]);
  click(&mut v, "assets-refresh");
  assert_eq!(v.state["assets"]["selected_clip_id"], first);
  assert_eq!(v.state["assets"]["image_duration_ms"], 2500);
  click(&mut v, "asset-first");
  assert!(v.state["assets"]["selected_clip_id"].is_null());
  click(&mut v, "asset-register");
  let second = v.state["assets"]["selected_clip_id"].clone();
  assert!(second.is_string());
  assert_ne!(first, second);
  assert_eq!(v.state["assets"]["layout"], "dock");
  assert_eq!(v.state["assets"]["focus"], "source");
  assert_eq!(v.timeline(), before);
  let position = v.state["tape_ms"].clone();
  click(&mut v, "asset-locate");
  assert_eq!(v.state["assets"]["open"], false);
  assert_eq!(v.state["view"]["library_reveal"]["clip_id"], second);
  assert_eq!(v.state["tape_ms"], position);
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"media_pool","action":"back"}));
  click(&mut v, "assets-open");
  assert_eq!(v.state["assets"]["selected_clip_id"], second);
  click(&mut v, "asset-after");
  assert_eq!(v.timeline()["shots"][1]["clip_id"], second);
  assert_eq!(v.timeline()["shots"][1]["end_ms"], 2500);
}
