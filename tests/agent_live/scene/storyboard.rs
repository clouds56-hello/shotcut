use super::*;

fn click(v: &mut Viewer, control: &str) {
  v.change(json!({"op":"test_monitor","control":control}));
}

fn setup(v: &mut Viewer) {
  v.change(json!({"op":"scene","action":"apply","edits":[
    {"action":"replace","scene":{"primary":{"hidden":true},"tracks":[
      {"id":"sky","name":"Sky","placements":[
        {"id":"glow","start_ms":300,"end_ms":900,"source":{"kind":"solid","color":[1,0,0,1]}},
        {"id":"drift","start_ms":900,"end_ms":989,"source":{"kind":"clip","clip_id":"intro"}}
      ]},
      {"id":"off","hidden":true,"placements":[
        {"id":"offscreen","start_ms":0,"end_ms":360,"source":{"kind":"clip","clip_id":"intro"}}
      ]}
    ]}}
  ]}));
}

fn inspect(v: &Viewer, id: &str) -> Value {
  v.call(json!({"op":"storyboard","action":"inspect","shot_id":id}))["data"].take()
}

fn list(v: &Viewer) -> Value {
  v.call(json!({"op":"storyboard","action":"list"}))["data"].take()
}

fn guide(v: &Viewer) -> Value {
  v.call(json!({"op":"storyboard","action":"guide","sequence_id":"first"}))["data"].take()
}

fn set_guide(v: &mut Viewer) -> Value {
  let key = inspect(v, "cutaway")["inputs"][1]["input_id"]
    .as_str()
    .unwrap()
    .to_owned();
  let previous = guide(v);
  let guide = json!({
    "reference_sequence_id":"second",
    "shots":{"cutaway":{"chapter":"Afterglow","title":"Last light","keywords":["crescent"]}},
    "inputs":{key:{"label":"Western wall","files":[
      {"label":"Atrium","role":"model","path":"art/room.blend"}
    ]}}
  });
  let command = json!({"op":"storyboard","action":"set_guide","sequence_id":"first",
    "if_guide":previous["guide_id"],"guide":guide});
  let mut dry = command.clone();
  dry["dry_run"] = json!(true);
  let predicted = v.call(dry)["data"]["guide_id"].clone();
  assert_eq!(self::guide(v), previous);
  let result = v.change(command.clone());
  assert_eq!(result["guide_id"], predicted);
  v.reject(command);
  assert_eq!(self::guide(v)["guide"], guide);
  guide
}

#[test]
#[ignore = "checks cut-wide input intervals, preview isolation and targeted reads"]
fn storyboard_finds_a_late_video_on_both_sides_of_a_cut() {
  let (_d, _root, mut v) = fixture();
  setup(&mut v);
  let listed = list(&v);
  assert_eq!(listed["total"], 3);
  assert_eq!(listed["counts"]["no_video"], 1);
  assert_eq!(listed["counts"]["layer_video"], 2);
  let shot = inspect(&v, "cutaway");
  assert_eq!(shot["inputs"][0]["visible"], json!([]));
  assert_eq!(shot["inputs"][2]["placement_id"], "drift");
  assert_eq!(shot["inputs"][2]["start_ms"], 900);
  assert_eq!(shot["inputs"][2]["end_ms"], 920);
  assert_eq!(inspect(&v, "second-shot-id")["inputs"][1]["start_ms"], 920);
  let timeline = v.timeline();
  let history = v.state["edit"]["history"].clone();
  v.change(json!({"op":"view","preview_visibility":{"tracks":{"sky":false}}}));
  assert_eq!(list(&v), listed);
  v.change(json!({"op":"media_pool","action":"storyboard","filter":"layer_video"}));
  let hits = v.call(json!({"op":"clips","pool":true}));
  assert_eq!(hits["data"]["total"], 2);
  assert_eq!(hits["data"]["clips"][0]["program"]["tape_ms"], 910);
  assert_eq!(v.state["view"]["storyboard"]["count"], 2);
  assert_eq!(v.timeline(), timeline);
  assert_eq!(v.state["edit"]["history"], history);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  assert_eq!(list(&v)["total"], 1);
  let parked = v.call(json!({"op":"storyboard","action":"list","target_sequence":"first"}));
  assert_eq!(parked["data"], listed);
  assert_eq!(parked["state"]["sequence_id"], "second");
}

#[test]
#[ignore = "reviews shot navigation, links, comparison and lookup return in one hidden viewer"]
fn storyboard_returns_to_the_same_shot_then_the_prior_pool() {
  let (_d, root, mut v) = fixture();
  setup(&mut v);
  v.change(json!({"op":"view","media_pool":true,"library_scope":"all","library_mode":"list","library_query":"intro"}));
  let timeline = v.timeline();
  let history = v.state["edit"]["history"].clone();
  let saved = set_guide(&mut v);
  let link = || json!({"op":"storyboard","action":"inspect","shot_id":"cutaway"});
  assert_eq!(
    v.call(link())["data"]["inputs"][1]["files"][0]["available"],
    false
  );
  fs::create_dir_all(root.join("workspace/art")).unwrap();
  fs::write(root.join("workspace/art/room.blend"), b"model").unwrap();
  assert_eq!(
    v.call(link())["data"]["inputs"][1]["files"][0]["available"],
    true
  );
  click(&mut v, "project-shots");
  assert_eq!(v.state["view"]["storyboard"]["count"], 3);
  v.change(json!({"op":"view","library_query":"#2 crescent western"}));
  assert_eq!(v.state["view"]["storyboard"]["count"], 1);
  v.capture();
  v.change(
    json!({"op":"media_pool","action":"test_pointer","row":1,"anchor":0.5,"click":"select"}),
  );
  assert_eq!(v.state["shot_id"], "cutaway");
  click(&mut v, "shots-jump-2");
  assert_eq!(v.state["tape_ms"], 910);
  assert_eq!(v.state["view"]["scene_inspector"], "drift");
  click(&mut v, "shots-compare");
  assert!(v.state["edit"]["comparison"].is_object());
  click(&mut v, "key-escape");
  assert!(v.state["edit"]["comparison"].is_null());
  assert_eq!(v.state["view"]["storyboard"]["shot_id"], "cutaway");
  assert_eq!(v.state["tape_ms"], 910);
  assert_eq!(v.state["view"]["library_query"], "#2 crescent western");
  click(&mut v, "key-escape");
  assert_eq!(v.state["view"]["library_scope"], "all");
  assert_eq!(v.state["view"]["library_mode"], "list");
  assert_eq!(v.state["view"]["library_query"], "intro");
  assert_eq!(v.timeline(), timeline);
  assert_eq!(v.state["edit"]["history"], history);
  v.change(json!({"op":"project","action":"snapshot","name":"Board"}));
  let socket = v.socket.clone();
  drop(v);
  fs::remove_file(socket).unwrap();
  let next = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  assert_eq!(guide(&next)["guide"], saved);
}

#[test]
#[ignore = "keeps a model credit tied to the actual input through edits and undo"]
fn guide_does_not_follow_a_replaced_input_or_accept_unsafe_paths() {
  let (_d, root, mut v) = fixture();
  setup(&mut v);
  let mut saved = set_guide(&mut v);
  let file = root.join("workspace/project.cutproj");
  let bytes = fs::read(&file).unwrap();
  let key = inspect(&v, "cutaway")["inputs"][1]["input_id"]
    .as_str()
    .unwrap()
    .to_owned();
  let id = guide(&v)["guide_id"].clone();
  for unsafe_path in ["../model.blend", "", "sub/../item"] {
    saved["inputs"][&key]["files"][0]["path"] = json!(unsafe_path);
    v.reject(json!({"op":"storyboard","action":"set_guide","sequence_id":"first","guide":saved,"if_guide":id}));
  }
  v.reject(json!({"op":"storyboard","action":"set_guide","sequence_id":"first","if_guide":id}));
  assert_eq!(fs::read(file).unwrap(), bytes);
  assert_eq!(list(&v)["counts"]["model"], 2);
  v.change(
    json!({"op":"scene","action":"apply","edits":[{"action":"patch","id":"glow","patch":{
    "source":{"kind":"solid","color":[0,1,0,1]}}}]}),
  );
  assert_eq!(inspect(&v, "cutaway")["inputs"][1]["files"], json!([]));
  v.change(json!({"op":"undo"}));
  assert_eq!(inspect(&v, "cutaway")["inputs"][1]["label"], "Western wall");
}

#[test]
#[ignore = "resumes a filtered shot board and the Media Pool behind it"]
fn resume_the_shot_board_with_its_previous_pool() {
  let (_d, root, mut v) = fixture();
  setup(&mut v);
  set_guide(&mut v);
  v.change(json!({"op":"view","media_pool":true,"library_scope":"all","library_mode":"list","library_query":"intro"}));
  v.change(json!({"op":"media_pool","action":"storyboard","filter":"model","chapter":"Afterglow"}));
  v.change(json!({"op":"view","library_query":"western"}));
  v.change(json!({"op":"seek","tape_ms":740}));
  let view = v.state["view"]["storyboard"].clone();
  assert_eq!(view["count"], 1);
  let snapshot = v.call(json!({"op":"session"}))["data"].clone();
  let socket = v.socket.clone();
  drop(v);
  fs::remove_file(socket).unwrap();
  let path = root.join("clips/.clip-review/session.json");
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(&path, serde_json::to_vec_pretty(&snapshot).unwrap()).unwrap();
  let mut v = Viewer::launch_with(
    &root,
    &["--project", "workspace/project.cutproj", "--resume"],
  );
  assert_eq!(v.state["tape_ms"], 740);
  assert_eq!(v.state["view"]["storyboard"], view);
  assert_eq!(v.state["view"]["library_query"], "western");
  click(&mut v, "key-escape");
  assert_eq!(v.state["view"]["library_scope"], "all");
  assert_eq!(v.state["view"]["library_mode"], "list");
  assert_eq!(v.state["view"]["library_query"], "intro");
}
