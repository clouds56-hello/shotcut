use super::*;

fn create(id: &str) -> Value {
  json!({"op":"files","action":"create_clip","clip_id":id,"description":"Crossing snow",
    "image_quality":{"score":4,"reason":"The subject stays sharp."}})
}

fn folder() -> (tempfile::TempDir, PathBuf) {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  (folder, root)
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn first_saved_range_is_searchable_and_survives_a_relaunch() {
  let (_dir, root) = folder();
  fixtures(&root);
  fs::create_dir(root.join("empty")).unwrap();
  let launch = || Viewer::launch_with(&root, &["--clips-dir", "empty", "--source-dir", "media"]);
  let source = root.join("media/sample.mp4");
  let original = fs::read(&source).unwrap();
  let mut v = launch();
  v.reject(create("no_marks"));
  v.change(json!({"op":"files","action":"filter","scope":"unclipped"}));
  v.change(json!({"op":"marks","action":"set","start_ms":1240,"end_ms":1880}));
  v.change(json!({"op":"seek","source_ms":1480}));
  v.change(json!({"op":"view","zoom":"clip"}));
  v.reject(create("../overwrite"));
  let mut bad = create("bad");
  bad["image_quality"]["score"] = json!(0);
  v.reject(bad);
  let mut input = create("snow");
  input["time_points"] = json!([{"time_ms":1880,"description":"Outside the range."}]);
  v.reject(input.clone());
  input["time_points"][0] = json!({"time_ms":1600,"description":"Mid turn"});
  input["editorial_note"] = json!("Use the whole arc.");
  let previous = v.state.clone();
  let receipt = v.change(input.clone());
  assert_eq!(receipt["clip_id"], "snow");
  assert_eq!(
    v.state["files"]["creation"]["error"],
    Value::Null,
    "{}",
    v.state["files"]["creation"]
  );
  assert_eq!(v.state["files"]["creation"]["pending"], false);
  assert_eq!(v.state["clip_count"], 1);
  assert_eq!(v.state["files"]["clip_count"], 1);
  assert_eq!(v.state["files"]["visible_count"], 0);
  assert_eq!(v.state["files"]["unclipped_count"], 0);
  assert_eq!(v.state["source_ms"], previous["source_ms"]);
  assert_eq!(v.state["range"], previous["range"]);
  assert_eq!(v.state["view"]["viewport"], previous["view"]["viewport"]);
  v.reject(input);
  let json = fs::read(root.join("empty/snow.json")).unwrap();
  let clip: Value = serde_json::from_slice(&json).unwrap();
  assert_eq!(clip["source_file"], "sample.mp4");
  assert_eq!(clip["start_ms"], 1240);
  assert_eq!(clip["end_ms"], 1880);
  assert_eq!(clip["time_points"][0]["description"], "Mid turn");
  assert!(clip.get("metadata_path").is_none());
  assert!(clip.get("linked_source").is_none());
  v.change(json!({"op":"files","action":"clips"}));
  assert_eq!(v.state["clip_id"], "snow");
  assert_eq!(v.state["visible_count"], 1);
  v.change(json!({"op":"flag","segment_id":"snow","decision":"pick"}));
  v.change(json!({"op":"filter","query":"Crossing","decision":"pick","score":4}));
  assert_eq!(v.state["visible_count"], 1);
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let v = launch();
  let page = v.call(json!({"op":"clips"}));
  assert_eq!(page["data"]["total"], 1);
  assert_eq!(page["data"]["clips"][0]["decision"], "pick");
  assert_eq!(fs::read(source).unwrap(), original);
  assert_eq!(fs::read(root.join("empty/snow.json")).unwrap(), json);
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn background_authorship_preserves_repeated_shots_and_the_playhead() {
  let (_dir, root) = folder();
  let originals = project_fixtures(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"seek","shot_id":"second-shot-id","source_ms":1640}));
  v.change(json!({"op":"view","library_scope":"all","library_query":"Crossing"}));
  let pool = json!({"op":"clips","pool":true});
  assert_eq!(v.call(pool.clone())["data"]["total"], 0);
  let timeline = v.timeline();
  let before = v.state.clone();
  let mut request = create("entry");
  request["source_file"] = json!("sample.mp4");
  request["start_ms"] = json!(240);
  v.reject(request.clone());
  request["end_ms"] = json!(720);
  let cursor = v.watch_cursor();
  v.change(request.clone());
  assert!(v.state["files"]["creation"]["error"].is_null());
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["tape_ms"], before["tape_ms"]);
  assert_eq!(v.state["shot_id"], "second-shot-id");
  assert_eq!(v.timeline(), timeline);
  let page = v.call(pool);
  assert_eq!(page["data"]["total"], 1);
  assert_eq!(page["data"]["clips"][0]["clip_id"], "entry");
  assert_eq!(page["data"]["clips"][0]["used"], false);
  assert_eq!(page["data"]["clips"][0]["source_collection"], "synthetic");
  assert_ne!(v.watch_cursor()["decisions"], cursor["decisions"]);
  v.change(json!({"op":"files","action":"match"}));
  let files = v.call(json!({"op":"files","action":"list"}));
  assert_eq!(files["data"]["files"][0]["clips"][1]["clip_id"], "entry");
  v.change(json!({"op":"files","action":"clips","clip_id":"entry"}));
  assert_eq!(v.state["source_ms"], 240);
  assert_eq!(v.state["visible_count"], 4);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(v.timeline(), timeline);
  assert_eq!(v.state["tape_ms"], before["tape_ms"]);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn a_form_remembers_its_range_and_nested_clips_can_be_marked_again() {
  let (_dir, root) = folder();
  let originals = fixtures(&root);
  let mut v = Viewer::launch(&root);
  let form = json!({"op":"files","action":"compose_clip"});
  let save = json!({"op":"files","action":"save_clip"});
  v.reject(form.clone());
  v.change(json!({"op":"files","action":"match"}));
  v.reject(form.clone());
  v.reject(json!({"op":"files","action":"mark_clip","clip_id":"missing"}));
  v.reject(json!({"op":"files","action":"locate","clip_id":"missing"}));
  v.change(json!({"op":"marks","action":"set","start_ms":200,"end_ms":600}));
  v.change(json!({"op":"seek","source_ms":360}));
  assert_eq!(v.state["files"]["active_clip_id"], "intro");
  v.change(form.clone());
  assert_eq!(v.state["files"]["clip_form"]["has_description"], false);
  assert_eq!(v.state["files"]["clip_form"]["score"], Value::Null);
  v.reject(save.clone());
  v.change(json!({"op":"files","action":"cancel_clip"}));
  v.reject(save.clone());

  let mut filled = form.clone();
  filled["description"] = json!("从画面左侧入镜，压低重心完成一个弯。");
  filled["image_quality"] = json!({"score":4,"reason":"主体清晰，构图稍偏。"});
  v.change(filled.clone());
  let pending = v.state["files"]["clip_form"].clone();
  assert_eq!(pending["start_ms"], 200);
  assert_eq!(pending["end_ms"], 600);
  assert_eq!(pending["score"], 4);
  assert_eq!(pending["has_reason"], true);
  v.reject(filled.clone());
  v.change(json!({"op":"files","action":"clips"}));
  assert!(v.state["files"]["clip_form"].is_null());
  v.change(json!({"op":"files","action":"open"}));
  v.change(json!({"op":"marks","action":"set","start_ms":280,"end_ms":920}));
  v.change(form);
  assert_eq!(v.state["files"]["clip_form"], pending);
  assert_eq!(pending["last_frame_ms"], 560);
  v.change(json!({"op":"files","action":"form_frame","edge":"out"}));
  assert_eq!(v.state["source_ms"], 560);
  v.change(json!({"op":"files","action":"form_frame","edge":"in"}));
  assert_eq!(v.state["source_ms"], 200);
  v.change(json!({"op":"seek","source_ms":360}));
  assert_eq!(v.state["clip_count"], 3);
  assert_eq!(
    fs::read_dir(root.join("clips"))
      .unwrap()
      .filter_map(Result::ok)
      .filter(|e| e.path().extension().is_some_and(|s| s == "json"))
      .count(),
    3
  );

  let receipt = v.change(save.clone());
  let id = receipt["clip_id"].as_str().unwrap();
  assert_eq!(receipt["start_ms"], 200);
  assert_eq!(receipt["end_ms"], 600);
  assert_eq!(v.state["range"], json!({"start":280,"end":920}));
  assert_eq!(v.state["files"]["active_clip_id"], id);
  assert_eq!(v.state["source_ms"], 360);
  assert!(v.state["files"]["clip_form"].is_null());
  v.reject(save);
  let persisted: Value =
    serde_json::from_slice(&fs::read(root.join(format!("clips/{id}.json"))).unwrap()).unwrap();
  assert_eq!(persisted["description"], filled["description"]);
  assert_eq!(persisted["image_quality"], filled["image_quality"]);

  v.change(json!({"op":"files","action":"mark_clip","clip_id":"intro"}));
  assert_eq!(v.state["files"]["active_clip_id"], "intro");
  assert_eq!(v.state["files"]["marked_clip_id"], "intro");
  assert_eq!(v.state["source_ms"], 360);
  assert_eq!(v.state["range"], json!({"start":0,"end":1000}));
  v.change(json!({"op":"view","zoom":"clip"}));
  assert_eq!(v.state["view"]["viewport_span_ms"], 1250);
  v.change(json!({"op":"marks","action":"clear"}));
  assert_eq!(v.state["files"]["active_clip_id"], id);
  v.change(json!({"op":"view","zoom":"clip"}));
  // A 400 ms action fits inside the minimum one-second viewport.
  assert_eq!(v.state["view"]["viewport_span_ms"], 1000);
  assert_eq!(v.state["files"]["origin"]["clip_id"], "intro");
  v.change(json!({"op":"files","action":"focus_match"}));
  assert_eq!(v.state["view"]["viewport_span_ms"], 1250);
  assert_eq!(v.state["files"]["active_clip_id"], id);
  assert_eq!(v.state["source_ms"], 360);
  assert!(v.state["range"].is_null());
  v.change(json!({"op":"seek","source_ms":600}));
  assert_eq!(v.state["files"]["active_clip_id"], "intro");
  v.change(json!({"op":"files","action":"mark_clip","clip_id":id}));
  assert_eq!(v.state["range"], json!({"start":200,"end":600}));
  assert_eq!(v.state["source_ms"], 600);
  assert_eq!(v.state["files"]["marked_clip_id"], id);
  v.reject(filled);
  v.change(json!({"op":"files","action":"locate","clip_id":id}));
  assert_eq!(v.state["files"]["active_clip_id"], id);
  assert_eq!(v.state["source_ms"], 200);
  assert_eq!(v.state["range"], json!({"start":200,"end":600}));
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn a_failed_save_keeps_the_index_and_original_files_intact() {
  use std::io::Write;

  let (_dir, root) = folder();
  fixtures(&root);
  let mut v = Viewer::launch(&root);
  v.change(json!({"op":"files","action":"match"}));
  v.change(json!({"op":"marks","action":"set","start_ms":200,"end_ms":600}));
  let before = v.state.clone();
  let existing = root.join("clips/taken.json");
  fs::write(&existing, b"unchanged").unwrap();
  v.change(create("taken"));
  assert!(
    v.state["files"]["creation"]["error"]
      .as_str()
      .unwrap()
      .contains("exists")
  );
  assert_eq!(fs::read(existing).unwrap(), b"unchanged");
  assert_eq!(v.state["clip_count"], before["clip_count"]);
  assert_eq!(
    v.state["files"]["clip_count"],
    before["files"]["clip_count"]
  );

  v.change(
    json!({"op":"files","action":"compose_clip","description":"Test pattern",
    "image_quality":{"score":4,"reason":"Clear"}}),
  );
  fs::OpenOptions::new()
    .append(true)
    .open(root.join("media/sample.mp4"))
    .unwrap()
    .write_all(&[0; 8])
    .unwrap();
  let receipt = v.change(json!({"op":"files","action":"save_clip"}));
  let id = receipt["clip_id"].as_str().unwrap();
  let form = &v.state["files"]["clip_form"];
  assert!(form["error"].as_str().unwrap().contains("changed"));
  assert_eq!(form["pending"], false);
  assert_eq!(form["has_description"], true);
  assert_eq!(form["score"], 4);
  assert!(!root.join(format!("clips/{id}.json")).exists());
  assert_eq!(v.state["clip_count"], before["clip_count"]);
  assert_eq!(v.state["range"], before["range"]);
  assert_eq!(v.state["source_ms"], before["source_ms"]);
  v.change(json!({"op":"files","action":"cancel_clip"}));
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn files_match_actual_shot_ranges_even_when_an_unused_clip_covers_the_frame() {
  let (_dir, root) = folder();
  let originals = project_fixtures(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  let source = json!({"op":"files","action":"match"});
  let target = json!({"op":"project","action":"match_frame","sequence_id":"first",
    "clip_id":"middle","shot_id":"second-shot-id"});
  let timeline = json!({"op":"view","file_inspector":"shots","inspector":true});
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.reject(timeline.clone());
  v.change(json!({"op":"seek","shot_id":"second-shot-id","source_ms":1560}));
  let before = v.state.clone();
  v.change(source.clone());
  v.change(timeline);
  assert_eq!(v.state["view"]["file_inspector"], "shots");
  assert_eq!(v.state["files"]["shot_count"], 4);
  let retained = json!({"start":1440,"end":1880});
  let exact = json!([{"sequence_id":"first","clip_id":"middle","shot_id":"second-shot-id",
    "retained":retained,"shot":3}]);
  assert_eq!(v.state["files"]["matches"], exact);
  v.change(json!({"op":"marks","action":"set","start_ms":1520,"end_ms":1640}));
  let range = v.state["range"].clone();
  v.change(create("tight"));
  assert_eq!(v.state["files"]["active_clip_id"], "tight");
  assert_eq!(v.state["files"]["matches"], exact);
  let list = v.call(json!({"op":"files","action":"list"}));
  let clips = &list["data"]["files"][0]["clips"];
  assert_eq!(clips[1]["project_uses"][1]["retained"], retained);
  assert_eq!(clips[2]["project_uses"], json!([]));
  let mut wrong = target.clone();
  wrong["clip_id"] = json!("tight");
  v.reject(wrong);
  v.change(target.clone());
  assert_eq!(v.state["tape_ms"], before["tape_ms"]);
  assert_eq!(v.state["source_ms"], before["source_ms"]);
  assert_eq!(v.state["shot_id"], "second-shot-id");
  v.change(source);
  assert_eq!(v.state["range"], range);
  v.change(json!({"op":"seek","source_ms":1880}));
  assert_eq!(v.state["files"]["matches"], json!([]));
  let mut past = target.clone();
  past["source_ms"] = json!(1880);
  v.reject(past);
  v.change(json!({"op":"seek","source_ms":1560}));

  // A trim away from the displayed frame changes the file indicators even
  // when the shot count and the list of current matches stay the same.
  let cursor = v.watch_cursor();
  let usage = v.state["files"]["usage_id"].clone();
  v.change(
    json!({"op":"trim","target_sequence":"first","shots":[{"shot_id":"cutaway","end_ms":720}]}),
  );
  assert_ne!(v.state["files"]["usage_id"], usage);
  assert_ne!(v.watch_cursor()["playback"], cursor["playback"]);
  assert_eq!(v.state["files"]["shot_count"], 4);
  assert_eq!(v.state["files"]["matches"], exact);
  assert_eq!(v.state["source_ms"], 1560);
  let cursor = v.watch_cursor();
  v.change(
    json!({"op":"project","action":"replace","sequence_id":"second","background":true,
    "shots":[{"shot_id":"same","clip_id":"tight","start_ms":1520,"end_ms":1640}]}),
  );
  let matches = &v.state["files"]["matches"];
  assert_eq!(matches[0], exact[0]);
  assert_eq!(matches[1]["sequence_id"], "second");
  assert_eq!(matches[1]["clip_id"], "tight");
  assert_ne!(v.watch_cursor()["playback"], cursor["playback"]);
  v.change(json!({"op":"remove","target_sequence":"first","shot_id":"second-shot-id"}));
  assert_eq!(v.state["files"]["shot_count"], 3);
  assert_eq!(v.state["files"]["matches"].as_array().unwrap().len(), 1);
  v.reject(target);
  assert_eq!(v.state["source_ms"], 1560);
  assert_eq!(v.state["range"], range);
  v.change(
    json!({"op":"project","action":"match_frame","sequence_id":"second",
    "shot_id":"same","clip_id":"tight","source_ms":1560}),
  );
  assert_eq!(v.state["shot_id"], "same");
  assert_eq!(v.state["source_ms"], 1560);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn a_matched_ruler_follows_its_placement_without_changing_source_marks_or_playheads() {
  let (_dir, root) = folder();
  let originals = project_fixtures(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  let file = |action: &str| json!({"op":"files","action":action});
  let open = json!({"op":"project","action":"open","sequence_id":"first"});
  let seek = |time| json!({"op":"seek","source_ms":time});
  v.reject(file("focus_match"));
  v.reject(file("mark_match"));
  v.reject(file("clear_match"));
  v.change(open.clone());
  v.change(json!({"op":"seek","shot_id":"second-shot-id","source_ms":1560}));
  let tape = v.state["tape_ms"].clone();
  v.change(file("match"));
  let origin = json!({"kind":"shot", "sequence_id":"first", "shot_id":"second-shot-id","shot":3,
    "clip_id":"middle","source_ms":1560,"retained":1440..1880});
  assert_eq!(v.state["files"]["origin"], origin);
  assert_eq!(v.state["source_ms"], 1560);
  assert!(v.state["range"].is_null());
  assert_eq!(v.state["view"]["viewport"], json!(1160..2160));
  v.change(json!({"op":"view","zoom":"fit"}));
  v.change(json!({"op":"view","zoom":"clip"}));
  assert_eq!(v.state["view"]["viewport"], json!(1160..2160));
  v.change(file("mark_match"));
  assert_eq!(v.state["range"], origin["retained"]);
  v.change(json!({"op":"marks","action":"set","start_ms":1203,"end_ms":1563}));
  let saved = v.state["range"].clone();
  v.change(seek(2800));
  v.change(file("focus_match"));
  assert_eq!(v.state["source_ms"], 2800);
  assert_eq!(v.state["view"]["viewport"], json!(1160..2160));
  v.change(open.clone());
  assert_eq!(v.state["tape_ms"], tape);
  assert!(v.state["files"]["origin"].is_null());
  v.change(file("open"));
  assert_eq!(v.state["source_ms"], 2800);
  assert_eq!(v.state["range"], saved);
  assert_eq!(v.state["view"]["viewport"], json!(1160..2160));
  assert_eq!(v.state["files"]["origin"], origin);

  // The other use of "middle" keeps its own range. Only the selected
  // placement can change this bracket, even when it moves to another row.
  v.change(json!({"op":"trim","target_sequence":"first",
    "shots":[{"shot_id":"first-shot-id","end_ms":1240}]}));
  assert_eq!(v.state["files"]["origin"], origin);
  v.change(json!({"op":"trim","target_sequence":"first",
    "shots":[{"shot_id":"second-shot-id","start_ms":1600}]}));
  assert_eq!(v.state["files"]["origin"]["retained"], json!(1600..1880));
  assert_eq!(v.state["files"]["origin"]["source_ms"], 1560);
  v.change(json!({"op":"move","target_sequence":"first","shot_id":"second-shot-id","to_shot":1}));
  assert_eq!(v.state["files"]["origin"]["shot"], 1);
  assert_eq!(v.state["view"]["viewport"], json!(1160..2160));
  assert_eq!(v.state["range"], saved);
  assert_eq!(v.state["source_ms"], 2800);
  v.change(file("focus_match"));
  assert_eq!(v.state["view"]["viewport"], json!(1240..2240));
  v.change(json!({"op":"remove","target_sequence":"first","shot_id":"second-shot-id"}));
  assert!(v.state["files"]["origin"].is_null());
  v.reject(file("mark_match"));
  assert_eq!(v.state["range"], saved);
  v.change(json!({"op":"files","action":"locate","clip_id":"middle"}));
  assert_eq!(v.state["files"]["origin"]["kind"], "clip");
  assert_eq!(v.state["source_ms"], 1000);
  assert_eq!(v.state["range"], saved);
  assert_eq!(v.state["view"]["viewport"], json!(875..2125));
  let cursor = v.watch_cursor();
  v.change(file("clear_match"));
  assert!(v.state["files"]["origin"].is_null());
  assert_ne!(v.watch_cursor()["playback"], cursor["playback"]);
  assert_eq!(v.state["range"], saved);
  v.change(json!({"op":"files","action":"clips","clip_id":"middle"}));
  v.change(file("match"));
  assert_eq!(v.state["files"]["origin"]["kind"], "clip");
  assert_eq!(v.state["files"]["origin"]["retained"], json!(1000..2000));
  assert_eq!(v.state["range"], saved);
  v.change(json!({"op":"view","zoom":"fit"}));
  v.change(file("clips"));
  v.change(file("open"));
  assert_eq!(v.state["view"]["viewport"], json!(0..3000));
  assert_eq!(v.state["files"]["origin"]["kind"], "clip");
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4"}));
  assert!(v.state["files"]["origin"].is_null());
  assert_eq!(v.state["range"], saved);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn recording_filters_track_all_working_cuts_without_moving_the_viewer() {
  let (_dir, root) = folder();
  let originals = project_fixtures(&root);
  let movie = root.join("media/sample.mp4");
  for file in ["extra.mp4", "raw.mp4"] {
    fs::copy(&movie, root.join("media").join(file)).unwrap();
  }
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  let filter =
    |scope: &str, usage: &str| json!({"op":"files","action":"filter","scope":scope,"usage":usage});
  let visible = json!({"op":"files","action":"list","visible":true});
  let open = |file: &str| json!({"op":"files","action":"open","source_file":file, "source_ms":520});
  v.change(json!({"op":"filter","usage":"used"}));
  v.change(open("raw.mp4"));
  v.change(json!({"op":"marks","action":"set","start_ms":220,"end_ms":640}));
  v.change(filter("clipped", "unused"));
  assert_eq!(
    v.state["files"]["usage_counts"],
    json!({"all":1, "used":1, "unused":0})
  );
  assert_eq!(v.state["files"]["visible_count"], 0);
  let mut save = create("option");
  save["source_file"] = json!("extra.mp4");
  save["start_ms"] = json!(280);
  save["end_ms"] = json!(1340);
  v.change(save);
  assert_eq!(v.state["files"]["clipped_count"], 2);
  assert_eq!(v.state["files"]["unclipped_count"], 1);
  assert_eq!(
    v.state["files"]["usage_counts"],
    json!({"all":2,"used":1,"unused":1})
  );
  let list = v.call(visible.clone());
  assert_eq!(list["data"]["total"], 1);
  let extra = &list["data"]["files"][0];
  assert_eq!(extra["source_file"], "extra.mp4");
  assert_eq!(extra["used"], false);
  assert_eq!(extra["shot_count"], 0);
  assert_eq!(extra["clip_count"], 1);
  v.reject(json!({"op":"files","action":"filter","usage":"missing","query":"bad"}));
  assert_eq!(v.call(visible.clone())["data"], list["data"]);

  let parked = v.state.clone();
  let cursor = v.watch_cursor();
  v.change(
    json!({"op":"project","action":"replace","sequence_id":"second","background":true,
    "shots":[{"shot_id":"a","clip_id":"option","start_ms":320,"end_ms":800},
             {"shot_id":"b","clip_id":"option","start_ms":640,"end_ms":1120}]}),
  );
  assert_eq!(v.state["files"]["visible_count"], 0);
  assert_eq!(v.state["view"]["file_usage"], "unused");
  assert_eq!(
    v.state["view"]["file_usage_counts"],
    json!({"all":2,"used":2,"unused":0})
  );
  assert_ne!(v.watch_cursor()["view"], cursor["view"]);
  assert_eq!(v.watch_cursor()["playback"], cursor["playback"]);
  v.change(filter("clipped", "used"));
  let list = v.call(visible.clone());
  let used = list["data"]["files"].as_array().unwrap();
  assert_eq!(used.len(), 2);
  assert_eq!(used[0]["shot_count"], 2);
  assert_eq!(used[0]["clips"][0]["project_uses"][1]["shot_id"], "b");
  assert_eq!(used[1]["shot_count"], 3);
  // A trim on a recording other than the one in the viewer changes its
  // thumbnail and view cursor without changing any usage counts.
  let cursor = v.watch_cursor();
  let counts = v.state["files"]["usage_counts"].clone();
  v.change(json!({"op":"trim","target_sequence":"second","shots":[{"shot_id":"b","end_ms":1000}]}));
  assert_eq!(v.state["files"]["usage_counts"], counts);
  assert_ne!(v.watch_cursor()["view"], cursor["view"]);
  assert_eq!(v.watch_cursor()["playback"], cursor["playback"]);
  assert_eq!(
    v.call(visible.clone())["data"]["files"][0]["clips"][0]["project_uses"][1]["retained"]["end"],
    1000
  );
  v.change(json!({"op":"files","action":"filter","query":"EXTRA"}));
  assert_eq!(
    v.state["files"]["usage_counts"],
    json!({"all":1,"used":1,"unused":0})
  );
  assert_eq!(v.state["files"]["visible_count"], 1);
  assert_eq!(v.state["files"]["source_file"], "raw.mp4");
  assert_eq!(v.state["source_ms"], parked["source_ms"]);
  assert_eq!(v.state["range"], parked["range"]);

  v.change(open("sample.mp4"));
  assert_eq!(v.state["files"]["query"], "");
  assert_eq!(v.state["files"]["usage"], "all");
  assert_eq!(v.state["files"]["scope"], "all");
  assert_eq!(v.state["files"]["shot_count"], 3);
  v.change(filter("marked", "unused"));
  assert_eq!(
    v.call(visible.clone())["data"]["files"][0]["source_file"],
    "raw.mp4"
  );
  v.change(json!({"op":"files","action":"clips"}));
  assert_eq!(v.state["view"]["usage"], "used");
  let restored = v.call(json!({"op":"clips","visible":true}));
  let ids: Vec<_> = restored["data"]["clips"]
    .as_array()
    .unwrap()
    .iter()
    .map(|clip| &clip["segment_id"])
    .collect();
  assert_eq!(ids, ["intro", "middle", "option"]);

  // A foreground edit must keep a parked, filtered file list up to date.
  v.change(filter("clipped", "unused"));
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"remove","shot_id":"cutaway"}));
  let sample = &v.call(json!({"op":"files","action":"list"}))["data"]["files"][2];
  assert_eq!(sample["shot_count"], 2);
  assert_eq!(v.call(visible)["data"]["total"], 0);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn locate_a_working_shot_inside_the_recording_without_leaving_files() {
  let (_dir, root) = folder();
  let originals = project_fixtures(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  let show = json!({"op":"files","action":"show_shots","source_file":"sample.mp4"});
  let locate = |sequence: &str, shot: &str, clip: &str| {
    json!({
      "op":"files","action":"locate_shot","sequence_id":sequence,"shot_id":shot,"clip_id":clip
    })
  };
  let second = locate("first", "second-shot-id", "middle");
  v.reject(second.clone());
  v.change(json!({"op":"project","action":"open","sequence_id":"first","background":true}));
  v.reject(json!({"op":"files","action":"show_shots","source_file":"unknown.mp4"}));
  v.change(show.clone());
  assert_eq!(v.state["files"]["origin"]["shot_id"], "cutaway");
  assert_eq!(v.state["source_ms"], 200);
  assert_eq!(v.state["view"]["file_inspector"], "shots");
  v.change(json!({"op":"view","file_inspector":"clips","inspector":false,"zoom":"fit"}));
  v.change(json!({"op":"marks","action":"set","start_ms":280,"end_ms":560}));
  v.change(json!({"op":"seek","source_ms":2400}));
  v.change(show.clone());
  assert_eq!(v.state["source_ms"], 2400);
  assert_eq!(v.state["view"]["viewport"], json!(0..3000));
  assert_eq!(v.state["view"]["visible_panels"]["inspector"], true);
  assert_eq!(v.state["view"]["file_inspector"], "shots");
  v.change(second.clone());
  assert_eq!(v.state["source_ms"], 1440);
  assert_eq!(v.state["files"]["origin"]["retained"], json!(1440..1880));
  assert_eq!(v.state["view"]["viewport"], json!(1160..2160));
  assert_eq!(v.state["range"], json!(280..560));
  v.reject(locate("first", "second-shot-id", "intro"));
  v.reject(locate("second", "second-shot-id", "middle"));
  // The same shot ID in a different sequence refers to a different clip.
  v.change(locate("second", "first-shot-id", "outro"));
  assert_eq!(v.state["source_ms"], 2120);
  assert_eq!(v.state["files"]["origin"]["sequence_id"], "second");
  v.change(json!({"op":"move","target_sequence":"first","shot_id":"second-shot-id","to_shot":1}));
  v.change(json!({"op":"trim","target_sequence":"first","shots":[{"shot_id":"second-shot-id","start_ms":1600}]}));
  v.change(second.clone());
  assert_eq!(v.state["files"]["origin"]["shot"], 1);
  assert_eq!(v.state["source_ms"], 1600);
  v.change(json!({"op":"remove","target_sequence":"first","shot_id":"second-shot-id"}));
  v.reject(second);
  let state = v.call(json!({"op":"state"}));
  assert!(state["state"]["files"]["origin"].is_null());
  assert_eq!(state["state"]["source_ms"], 1600);
  assert_eq!(state["state"]["range"], json!(280..560));
  v.change(json!({"op":"files","action":"compose_clip","description":"Keep this take"}));
  v.reject(show);
  assert_eq!(
    v.call(json!({"op":"state"}))["state"]["files"]["clip_form"]["has_description"],
    true
  );
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "clicks the measured controls inside a hidden GPUI scene"]
fn usage_buttons_select_recording_shots_without_clicking_the_thumbnail_or_timeline() {
  let (_dir, root) = folder();
  project_fixtures(&root);
  fs::copy(root.join("media/sample.mp4"), root.join("media/other.mp4")).unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  let click = |button: &str, row: usize| json!({"op":"files","action":"test_click","button":button,"row":row});
  let badge = click("usage", 2);
  v.reject(badge.clone());
  v.change(json!({"op":"files","action":"open","source_file":"other.mp4"}));
  v.change(json!({"op":"view","file_mode":"grid","inspector":false,"media_pool":true}));
  v.reject(click("usage", 0));
  v.reject(click("usage", 1));
  v.reject(click("locate_shot", 1));
  v.change(badge.clone());
  assert_eq!(v.state["files"]["source_file"], "sample.mp4");
  assert_eq!(v.state["source_ms"], 200);
  assert_eq!(v.state["view"]["file_inspector"], "shots");
  v.change(json!({"op":"marks","action":"set","start_ms":900,"end_ms":1800}));
  v.change(click("locate_shot", 3));
  assert!(v.state["sequence_id"].is_null());
  assert_eq!(v.state["source_ms"], 1440);
  assert_eq!(v.state["files"]["origin"]["shot_id"], "second-shot-id");
  assert_eq!(v.state["range"], json!(900..1800));
  v.change(json!({"op":"view","file_mode":"list","file_inspector":"clips","zoom":"fit"}));
  v.change(badge);
  assert_eq!(v.state["view"]["file_inspector"], "shots");
  assert_eq!(v.state["source_ms"], 1440);
  assert_eq!(v.state["view"]["viewport"], json!(0..3000));
  assert_eq!(v.state["range"], json!(900..1800));
  v.change(click("locate_shot", 4));
  assert_eq!(v.state["files"]["origin"]["sequence_id"], "second");
  assert_eq!(v.state["files"]["active"], true);
  assert_eq!(v.state["source_ms"], 2120);
}

#[path = "file_review.rs"]
mod file_review;

#[path = "file_tape.rs"]
mod file_tape;

#[path = "file_order.rs"]
mod file_order;

#[path = "grid.rs"]
mod grid;
