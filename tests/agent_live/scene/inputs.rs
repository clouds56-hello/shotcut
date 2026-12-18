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
  assert_eq!(plan["data"]["prior_timeline_id"], before["timeline_id"]);
  assert_ne!(plan["data"]["timeline_id"], before["timeline_id"]);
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
  assert_eq!(applied["prior_timeline_id"], before["timeline_id"]);
  assert_eq!(applied["timeline_id"], plan["data"]["timeline_id"]);
  assert_eq!(applied["timeline_id"], after["timeline_id"]);
  assert_eq!(after["shots"][2], before["shots"][2]);
  assert_eq!(after["scene"]["placements"], 1);
  assert_eq!(music(&v)["solo"], score["solo"]);
  let replacement = render(&mut v, &root, "swapped.png", 555);
  assert_ne!(orig, replacement);
  let no_change =
    v.call(json!({"op":"scene","action":"apply","edits":[first,second],"dry_run":true}));
  assert_eq!(no_change["data"]["changed"], false);
  for key in ["prior_timeline_id", "timeline_id"] {
    assert_eq!(no_change["data"][key], after["timeline_id"]);
  }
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
  let mut swap = json!({"op":"scene","action":"apply","target_sequence":"first","if_timeline":after["timeline_id"],"edits":[request],"dry_run":true});
  let planned = v.call(swap.clone())["data"].take();
  assert_eq!(planned["prior_timeline_id"], after["timeline_id"]);
  assert_ne!(planned["timeline_id"], after["timeline_id"]);
  assert_eq!(planned["effects_id"], after["effects_id"]);
  swap["dry_run"] = json!(false);
  let applied = v.change(swap);
  let read = |v: &Viewer| v.call(json!({"op":"timeline","target_sequence":"first"}))["data"].take();
  let parked = read(&v);
  assert_eq!(parked["shots"][1]["clip_id"], "outro");
  assert_eq!(planned["timeline_id"], parked["timeline_id"]);
  assert_eq!(applied["timeline_id"], parked["timeline_id"]);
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

#[test]
#[ignore = "extracts held and reversed frames from a parked cut in a hidden viewer"]
fn scene_png_copy_follows_the_input_clock_and_preserves_earlier_copies() {
  let (_folder, root, mut v) = fixture();
  let files = ["black.png", "blue.png"].map(|name| root.join(name));
  for (i, path) in files.iter().enumerate() {
    image::RgbaImage::from_pixel(160, 90, image::Rgba([4u8, 13, i as u8 * 236, 107]))
      .save(path)
      .unwrap();
  }
  let expected = files.each_ref().map(|path| fs::read(path).unwrap());
  let frames = v.change(json!({"op":"scene","action":"import_frames","paths":files,"fps":30}));
  for path in files {
    fs::remove_file(path).unwrap();
  }
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"drawing"},
    {"action":"insert","track":"drawing","placement":{"id":"sheet","start_ms":100,"end_ms":1200,
      "source":frames["source"],"time":{"keys":[
        {"time_ms":0,"source_ms":50},{"time_ms":400,"source_ms":50},{"time_ms":500,"source_ms":0},
        {"time_ms":1000,"source_ms":0}
      ]}}}
  ]}));
  v.change(json!({"op":"seek","tape_ms":300}));
  let head = v.state["edit"]["history"]["head"].clone();
  let file = |result: &Value| {
    assert_eq!(result["directory"], "Artwork");
    assert!(!result.to_string().contains(root.to_str().unwrap()));
    root
      .join("clips/Artwork")
      .join(result["file_name"].as_str().unwrap())
  };
  let cmd = json!({"op":"scene","action":"export_png","placement_id":"sheet"});
  let active = v.change(cmd.clone());
  let first = file(&active);
  assert_eq!(active["frame_index"], 1);
  assert_eq!(active["sha256"], frames["source"]["files"][1]);
  assert_eq!(fs::read(&first).unwrap(), expected[1]);
  fs::write(&first, b"my changes").unwrap();
  let mut invalid = cmd.clone();
  for t in [99, 1200, 1450] {
    invalid["time_ms"] = json!(t);
    v.reject(invalid.clone());
  }
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  let parked = v.state["tape_ms"].clone();
  let mut command = cmd;
  command["target_sequence"] = json!("first");
  command["if_revision"] = json!(0);
  v.reject(command.clone());
  command["if_revision"] = head;
  for (time, index) in [(100, 1usize), (534, 1), (535, 0), (830, 0), (1199, 0)] {
    command["time_ms"] = json!(time);
    let copied = v.change(command.clone());
    assert_eq!(copied["frame_index"], index, "{time}");
    assert_eq!(copied["sha256"], frames["source"]["files"][index]);
    assert_eq!(fs::read(file(&copied)).unwrap(), expected[index]);
    assert_eq!(v.state["tape_ms"], parked);
    assert_eq!(v.state["sequence_id"], "second");
  }
  assert_eq!(fs::read(&first).unwrap(), b"my changes");
  let output = root.join("clips/Artwork");
  assert_eq!(fs::read_dir(&output).unwrap().count(), 6);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "locates a held tail in a hidden viewer and shortens the placement"]
fn scene_hold_jump_uses_the_output_grid_without_creating_an_edit() {
  let (_folder, _root, mut v) = fixture();
  let mut batch = json!({"op":"scene","action":"apply","dry_run":true,"edits":[
    {"action":"track","id":"marks"},
    {"action":"insert","track":"marks","placement":{"id":"brush","start_ms":103,"end_ms":1200,
      "source":{"kind":"clip","clip_id":"intro"},"time":{"in_ms":50,"out_ms":458,"rate":2.}}}
  ]});
  let before = v.timeline();
  let plan = v.call(batch.clone())["data"].take();
  assert_eq!(
    plan["auto_holds"],
    json!([{"track":"marks","placement_id":"brush","start_ms":333,"end_ms":1200}])
  );
  assert_eq!(v.timeline(), before);
  batch["dry_run"] = json!(false);
  let wrote = v.change(batch);
  assert_eq!(plan["auto_holds"], wrote["auto_holds"]);
  let query = json!({"op":"scene","action":"placements","track":"marks"});
  let hold = |v: &Viewer| v.call(query.clone())["data"]["placements"][0]["auto_hold"].take();
  let range = json!({"start_ms":333,"end_ms":1200});
  assert_eq!(hold(&v), range);
  v.change(json!({"op":"seek","tape_ms":200}));
  v.change(json!({"op":"test_monitor","control":"scene-track-first"}));
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  v.change(json!({"op":"test_monitor","control":"scene-hold"}));
  assert_eq!(v.state["tape_ms"], 333);
  assert_eq!(v.state["view"]["scene_inspector"], "brush");
  let sample = v.call(json!({"op":"scene","action":"sample"}));
  let layer = &sample["data"]["layers"][0];
  assert_eq!(layer["auto_hold"], range);
  assert!(
    layer["source_ms"]
      .as_f64()
      .is_some_and(|t| (457.99..458.).contains(&t))
  );
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["edit"]["history"], history);
  let plan=v.call(json!({"op":"scene","action":"apply","dry_run":true,"edits":[{"action":"patch","id":"brush","patch":{"end_ms":333}}]}));
  assert_eq!(plan["data"]["auto_holds"], json!([]));
  assert_eq!(hold(&v), range);
  let applied=v.change(json!({"op":"scene","action":"apply","edits":[{"action":"patch","id":"brush","patch":{"end_ms":333}}]}));
  assert_eq!(applied["auto_holds"], json!([]));
  assert_eq!(hold(&v), Value::Null);
  v.change(json!({"op":"undo"}));
  assert_eq!(hold(&v), range);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  let mut other = query;
  other["target_sequence"] = json!("first");
  assert_eq!(v.call(other)["data"]["placements"][0]["auto_hold"], range);
  assert_eq!(v.state["sequence_id"], "second");
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "finds reused inputs from the inspector in a hidden native viewer"]
fn scene_input_uses_follow_the_cut_without_linking_placements() {
  let (_folder, _, mut v) = fixture();
  let click = |v: &mut Viewer, control: &str| {
    v.change(json!({"op":"test_monitor","control":control}));
  };
  // Different clips in the same recording must not be grouped together.
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"track","id":"red"},
    {"action":"track","id":"blue","hidden":true},
    {"action":"insert","track":"blue","placement":{"id":"late","start_ms":610,"end_ms":1150,"source":{"kind":"clip","clip_id":"intro"},"time":{"rate":0.5}}},
    {"action":"insert","track":"red","placement":{"id":"early","start_ms":0,"end_ms":500,"source":{"kind":"clip","clip_id":"intro"}}},
    {"action":"insert","track":"red","placement":{"id":"middle","start_ms":550,"end_ms":810,"source":{"kind":"clip","clip_id":"middle"}}},
    {"action":"insert","track":"red","placement":{"id":"flat","start_ms":900,"end_ms":1100,"source":{"kind":"solid","color":[1,1,1,1]}}}
  ]}));
  v.change(json!({"op":"view","library_scope":"all","library_query":"middle","library_mode":"grid","media_pool":false,"inspector":true}));
  v.change(json!({"op":"seek","tape_ms":200}));
  click(&mut v, "scene-track-first");
  let before = v.timeline();
  let history = v.state["edit"]["history"].clone();
  let pool = json!({"op":"scene","action":"placements","pool":true});
  let lookup = json!({"op":"media_pool","action":"input_uses","placement_id":"early"});
  let search = json!({"op":"scene","action":"placements","same_input_as":"early"});
  let uses = v.call(search.clone());
  assert_eq!(uses["data"]["total"], 2);
  let list = &uses["data"]["placements"];
  assert_eq!(list[0]["id"], "early");
  assert_eq!(list[1]["id"], "late");
  assert_eq!(list[1]["hidden"], true);
  assert_eq!(uses["state"]["view"]["media_pool"], false);
  for invalid in ["flat", "missing"] {
    v.reject(json!({"op":"scene","action":"placements","same_input_as":invalid}));
    v.reject(json!({"op":"media_pool","action":"input_uses","placement_id":invalid}));
  }
  v.reject(json!({"op":"scene","action":"placements","same_input_as":"early","pool":true}));
  click(&mut v, "scene-input-uses");
  assert_eq!(v.state["tape_ms"], 200);
  assert_eq!(
    v.state["view"]["library_reveal"],
    json!({"same_input_as":"early","row":1})
  );
  assert_eq!(v.call(pool.clone())["data"], uses["data"]);
  click(&mut v, "pool-other-use");
  assert_eq!(v.state["view"]["scene_inspector"], "late");
  assert_eq!(v.state["tape_ms"], 610);
  assert_eq!(v.state["view"]["library_reveal"]["row"], 2);
  click(&mut v, "scene-input-uses");
  assert_eq!(v.state["view"]["library_query"], "middle");
  assert_eq!(v.state["view"]["library_mode"], "grid");
  assert_eq!(v.state["view"]["media_pool"], false);
  assert_eq!(v.state["tape_ms"], 610);
  assert_eq!(v.state["edit"]["history"], history);
  assert_eq!(v.timeline(), before);
  v.change(lookup);
  v.change(json!({"op":"scene","action":"apply","edits":[{"action":"remove","id":"early"}]}));
  assert_eq!(v.call(pool.clone())["data"]["total"], 0);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.call(pool.clone())["data"]["total"], 2);
  v.change(json!({"op":"history","action":"preview","sequence_id":"first","revision":1}));
  assert_eq!(v.call(pool.clone())["data"]["total"], 0);
  v.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  assert_eq!(v.call(pool)["data"]["total"], 2);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  assert!(v.state["view"]["library_reveal"].is_null());
  assert_eq!(v.state["view"]["library_query"], "middle");
  let parked = v.call(json!({"op":"scene","action":"placements","same_input_as":"early","track":"blue","query":"hidden","target_sequence":"first"}));
  assert_eq!(parked["state"]["sequence_id"], "second");
  assert_eq!(parked["data"]["total"], 1);
  assert_eq!(parked["data"]["placements"][0]["id"], "late");
}
