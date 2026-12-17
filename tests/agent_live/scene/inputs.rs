use super::*;

#[test]
#[ignore = "replaces recording intervals and layers in a private native project"]
fn scene_replaces_shot_inputs_and_layers_together_on_both_tabs() {
  let (_folder, root, mut v) = fixture();
  let swap = |id: &str, clip: &str, start: u64, length: u64| {
    json!({
      "action":"replace_shot","shot_id":id,"clip_id":clip,
      "start_ms":start,"end_ms":start+length
    })
  };
  let before = v.timeline();
  let source = |v: &Viewer| v.call(json!({"op":"scene","action":"list"}))["data"].take();
  let music = |v: &Viewer| v.call(json!({"op":"music"}))["data"].take();
  let original = source(&v);
  v.change(json!({"op":"seek","tape_ms":555}));
  let score = music(&v);
  let head = v.state["edit"]["history"]["head"].clone();
  let orig = render(&mut v, &root, "orig.png", 555);
  let first = swap("first-shot-id", "outro", 2000, 320);
  let second = swap("cutaway", "middle", 1200, 600);
  let mut command = json!({"op":"scene","action":"apply","if_timeline":before["timeline_id"],"if_effects":original["effects_id"],"edits":[
    first,second,{"action":"track","id":"text"},
    {"action":"insert","track":"text","placement":{"id":"caption","start_ms":0,"end_ms":400,"source":{"kind":"clip","clip_id":"intro"}}}
  ]});
  for invalid in [
    first.clone(),
    swap("missing", "intro", 50, 320),
    swap("cutaway", "outro", 1000, 600),
    swap("cutaway", "outro", 2000, 400),
    swap("cutaway", "unavailable", 2000, 600),
    json!({"action":"remove","id":"unknown"}),
  ] {
    v.reject(json!({"op":"scene","action":"apply","edits":[first,invalid]}));
  }
  command["dry_run"] = json!(true);
  let plan = v.call(command.clone());
  assert_eq!(plan["data"]["replaced_shots"], 2);
  assert_eq!(plan["data"]["applied"], false);
  assert_eq!(v.timeline(), before);
  assert_eq!(source(&v), original);
  assert_eq!(v.state["edit"]["history"]["head"], head);
  command["dry_run"] = json!(false);
  let applied = v.change(command.clone());
  assert_eq!(applied["effects_id"], plan["data"]["effects_id"]);
  assert_eq!(v.state["tape_ms"], 555);
  assert_eq!(v.state["shot_id"], "cutaway");
  assert_eq!(v.state["clip_id"], "middle");
  assert_eq!(v.state["source_ms"], 1435);
  v.reject(command);
  let after = v.timeline();
  assert_eq!(after["duration_ms"], before["duration_ms"]);
  assert_eq!(after["shots"][2], before["shots"][2]);
  assert_eq!(after["scene"]["placements"], 1);
  assert_eq!(music(&v)["solo"], score["solo"]);
  let replacement = render(&mut v, &root, "swapped.png", 555);
  assert_ne!(orig, replacement);
  let no_change =
    v.call(json!({"op":"scene","action":"apply","edits":[first,second],"dry_run":true}));
  assert_eq!(no_change["data"]["changed"], false);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["tape_ms"], 555);
  assert_eq!(render(&mut v, &root, "undone.png", 555), orig);
  v.change(json!({"op":"redo"}));
  assert_eq!(v.timeline(), after);
  assert_eq!(v.state["tape_ms"], 555);
  assert_eq!(render(&mut v, &root, "redone.png", 555), replacement);

  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  v.change(json!({"op":"seek","tape_ms":317}));
  let live = v.timeline();
  let request = swap("cutaway", "outro", 2130, 600);
  v.change(json!({"op":"scene","action":"apply","target_sequence":"first","if_timeline":after["timeline_id"],"edits":[request]}));
  let read = |v: &Viewer| v.call(json!({"op":"timeline","target_sequence":"first"}))["data"].take();
  let parked = read(&v);
  assert_eq!(parked["shots"][1]["clip_id"], "outro");
  assert_eq!(parked["scene"], after["scene"]);
  v.change(json!({"op":"undo","target_sequence":"first"}));
  assert_eq!(read(&v), after);
  v.change(json!({"op":"redo","target_sequence":"first"}));
  assert_eq!(read(&v), parked);
  v.change(json!({"op":"edit","action":"save","target_sequence":"first"}));
  assert_eq!(v.timeline(), live);
  assert_eq!(v.state["sequence_id"], "second");
  assert_eq!(v.state["tape_ms"], 317);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(v.state["tape_ms"], 555);
  assert_eq!(v.state["clip_id"], "outro");
  let socket = v.socket.clone();
  drop(v);
  fs::remove_file(socket).unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(v.timeline()["shots"], parked["shots"]);
  assert_eq!(v.timeline()["scene"], parked["scene"]);
  assert_eq!(music(&v)["solo"], score["solo"]);
}

#[test]
#[ignore = "checks a centered dissolve on a hidden native timeline"]
fn scene_replacements_preserve_fixed_joins_or_reject_missing_handles() {
  let (_folder, _, mut v) = fixture();
  v.change(json!({"op":"transition","action":"set","from":"first-shot-id","to":"cutaway","kind":"dissolve","alignment":"center","duration_ms":200}));
  let before = v.timeline();
  let request = |start: u64| {
    json!({"op":"scene","action":"apply","edits":[
      {"action":"track","id":"title"},
      {"action":"replace_shot","shot_id":"cutaway","clip_id":"outro","start_ms":start,"end_ms":start+600}
    ]})
  };
  for start in [2000, 2099] {
    let mut dry = request(start);
    dry["dry_run"] = json!(true);
    v.reject(dry);
    v.reject(request(start));
  }
  assert_eq!(v.timeline(), before);
  let join =
    v.call(json!({"op":"effects","action":"list"}))["data"]["recipe"]["transitions"].clone();
  assert_eq!(join[0]["alignment"], "center");
  v.change(request(2100));
  let next = v.timeline();
  assert_eq!(before["duration_ms"], next["duration_ms"]);
  assert_eq!(next["shots"][1]["start_ms"], 2100);
  assert_eq!(
    v.call(json!({"op":"effects","action":"list"}))["data"]["recipe"]["transitions"],
    join
  );
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), before);
}
