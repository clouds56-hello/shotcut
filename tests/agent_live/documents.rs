use super::*;

#[path = "documents/media.rs"]
mod media;

pub(super) fn migrate(root: &Path) {
  let status = Command::new(APP)
    .current_dir(root)
    .args([
      "migrate",
      "--project",
      "project.json",
      "--output",
      "workspace",
      "--full",
    ])
    .status()
    .unwrap();
  assert!(status.success());
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn named_edits_keep_history_previews_and_return_to_the_updated_head() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  migrate(&root);
  let mut v = Viewer::launch_with(
    &root,
    &[
      "--project",
      "workspace/project.cutproj",
      "--agent-track",
      "score.wav",
    ],
  );
  let open = json!({"op":"project","action":"open","sequence_id":"second"});
  let timeline = json!({"op":"timeline","target_sequence":"second"});
  let preview = json!({"op":"history","action":"preview","sequence_id":"second","revision":1});
  let history = json!({"op":"history","action":"list","sequence_id":"second"});
  let resume = json!({"op":"history","action":"resume","sequence_id":"second"});
  v.change(open.clone());
  v.change(json!({"op":"trim","shots":[{"shot_id":"first-shot-id","start_ms":2240}]}));
  v.change(json!({"op":"seek","tape_ms":120}));
  let head = v.timeline();
  v.change(preview.clone());
  v.change(json!({"op":"seek","tape_ms":400}));
  let visible = v.timeline();
  assert_ne!(visible["timeline_id"], head["timeline_id"]);
  assert_eq!(v.call(timeline.clone())["data"]["shots"], head["shots"]);
  let trim = |revision: u64, guard: &Value| {
    json!({"op":"trim","target_sequence":"second",
    "if_revision":revision,"if_timeline":guard,"shots":[{"shot_id":"first-shot-id","end_ms":2800}]})
  };
  v.reject(trim(1, &head["timeline_id"]));
  v.reject(trim(2, &visible["timeline_id"]));
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  v.change(trim(2, &head["timeline_id"]));
  let working = v.call(timeline.clone())["data"].take();
  let shot = &working["shots"][0];
  assert_eq!(shot["start_ms"], 2240);
  assert_eq!(shot["end_ms"], 2800);
  assert_eq!(v.timeline()["shots"], visible["shots"]);
  assert_eq!(v.state["tape_ms"], 400);
  assert_eq!(v.state["edit"]["history"]["branch"], "main");
  assert_eq!(v.state["edit"]["history"]["head"], 3);
  let checkpoint = json!({"op":"edit","action":"save","target_sequence":"second"});
  v.change(checkpoint.clone());
  assert_eq!(v.state["edit"]["history"]["checkpoint"], 4);
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  let exported = v.call(json!({"op":"edit","action":"export","target_sequence":"second"}));
  assert_eq!(exported["data"]["shots"][0]["start_ms"], 2240);
  let job = v.change(json!({"op":"render","action":"frame","target_sequence":"second","time_ms":200,"width":320,"output":"head.png"}));
  let done = media_inputs::completed_render(&v, &job);
  assert_eq!(done["is_current"], true);
  v.change(json!({"op":"music","action":"load","number":1,"target_sequence":"second"}));
  assert_eq!(v.state["music"]["attached"], false);
  assert_eq!(v.state["render"]["is_current"], true);
  let music = v.call(json!({"op":"music","action":"state","target_sequence":"second"}));
  assert_eq!(music["data"]["file_name"], "score.wav");
  let list = v.call(history.clone());
  let revision = &list["data"]["revisions"][4];
  assert_eq!(revision["parent"], 4);
  assert_eq!(revision["actor"], "agent");
  assert_eq!(revision["operation"], "music.load");
  v.change(json!({"op":"timeline_marks","action":"set","target_sequence":"second","start_ms":100,"end_ms":320}));
  assert!(v.state["timeline_marks"]["range"].is_null());

  // Moving the preview into the tab bar must not change routing.
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let first = v.timeline();
  v.change(json!({"op":"trim","target_sequence":"second","if_revision":5,"shots":[{"shot_id":"first-shot-id","end_ms":2760}]}));
  assert_eq!(v.state["render"]["is_current"], false);
  let project = v.call(json!({"op":"project","action":"list"}));
  let second = &project["data"]["sequences"][1];
  assert_eq!(second["preview_revision"], 1);
  assert_eq!(second["history"]["head"], 6);
  assert_eq!(second["playhead_ms"], 120);
  assert_eq!(v.timeline()["shots"], first["shots"]);
  assert_eq!(v.call(timeline.clone())["data"]["shots"][0]["end_ms"], 2760);
  v.change(open.clone());
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  assert_eq!(v.state["tape_ms"], 400);
  assert_eq!(v.timeline()["shots"], visible["shots"]);
  v.change(resume.clone());
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.state["music"]["file_name"], "score.wav");
  assert_eq!(v.state["edit"]["can_undo"], true);
  assert_eq!(v.state["timeline_marks"]["range"], json!(100..320));
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline()["shots"], working["shots"]);

  // Replacing the working cut after a save must also leave review intact.
  v.change(checkpoint);
  v.change(preview);
  let summary = v.change(
    json!({"op":"project","action":"replace","background":true,"sequence_id":"second",
    "shots":[{"shot_id":"fresh","clip_id":"intro","start_ms":100,"end_ms":600}]}),
  );
  assert_eq!(summary["sequences"][1]["preview_revision"], 1);
  assert_eq!(
    summary["sequences"][1]["history"],
    v.state["edit"]["history"]
  );
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  assert_eq!(v.timeline()["shots"], visible["shots"]);
  v.change(resume);
  assert_eq!(v.timeline()["shots"][0]["shot_id"], "fresh");
  assert_eq!(v.state["edit"]["history"]["branch"], "main");
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn directly_opened_revisions_prepare_their_working_audio_and_bookmark() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  project_fixtures(&root);
  migrate(&root);
  let args = ["--project", "workspace/project.cutproj"];
  let mut v = Viewer::launch_with(&root, &args);
  let open = json!({"op":"project","action":"open","sequence_id":"first"});
  let base = json!({"op":"project","action":"open","sequence_id":"first","base":true});
  let target = json!({"op":"timeline","target_sequence":"first"});
  let resume = json!({"op":"history","action":"resume","sequence_id":"first"});
  v.change(open.clone());
  v.change(json!({"op":"trim","shots":[{"shot_id":"first-shot-id","start_ms":1080}]}));
  v.change(json!({"op":"edit","action":"save"}));
  v.change(json!({"op":"seek","tape_ms":480}));
  v.change(json!({"op":"project","action":"library"}));
  v.change(base);
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  assert_eq!(v.timeline()["shots"][0]["start_ms"], 1000);
  assert_eq!(v.call(target.clone())["data"]["shots"][0]["start_ms"], 1080);
  let trim = json!({"op":"trim","target_sequence":"first","if_revision":3,
    "shots":[{"shot_id":"first-shot-id","start_ms":1120}]});
  v.change(trim.clone());
  v.reject(trim);
  v.change(resume.clone());
  assert_eq!(v.timeline()["shots"][0]["start_ms"], 1120);
  assert_eq!(v.state["edit"]["history"]["head"], 4);
  assert_eq!(v.state["music"]["loading"], false);
  drop(v);
  fs::remove_file(root.join("s")).unwrap();

  // An unopened sequence can also be addressed through a snapshot.
  let mut v = Viewer::launch_with(&root, &args);
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  v.change(json!({"op":"history","action":"preview","sequence_id":"first","revision":1}));
  assert_eq!(v.state["sequence_id"], "second");
  v.change(
    json!({"op":"trim","target_sequence":"first","if_revision":4,
    "shots":[{"shot_id":"first-shot-id","start_ms":1160}]}),
  );
  assert_eq!(v.call(target)["data"]["shots"][0]["start_ms"], 1160);
  v.change(open);
  assert_eq!(v.state["edit"]["preview_revision"], 1);
  v.change(resume);
  assert_eq!(v.timeline()["shots"][0]["start_ms"], 1160);
  assert_eq!(v.state["edit"]["history"]["branch"], "main");
  assert_eq!(v.state["edit"]["history"]["head"], 5);
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn viewer_zoom_is_local_to_the_monitor_and_keeps_the_edit_intact() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  migrate(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  let caps = v.call(json!({"op":"capabilities"}));
  assert_eq!(caps["data"]["viewer_zoom"], json!([1., 8.]));
  assert_eq!(
    caps["data"]["viewer_guides"]["aspect"],
    json!(["original", "9:16", "4:5", "1:1"])
  );
  v.change(json!({"op":"view","viewer_zoom":3.,"viewer_center":[0.25,0.5]}));
  assert_eq!(v.state["view"]["viewer_zoom"], 3.);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"seek","tape_ms":720}));
  let before = v.state.clone();
  let timeline = v.timeline();
  assert_eq!(before["view"]["viewer_zoom"], 1.);
  let cursor = v.watch_cursor();
  v.change(json!({"op":"view","viewer_zoom":4.,"viewer_center":[1.,0.],"viewer_tools":true}));
  let after = &v.state["view"];
  assert_eq!(after["viewer_zoom"], 4.);
  assert_eq!(after["viewer_tools"], true);
  assert_eq!(after["viewport"], before["view"]["viewport"]);
  let region = after["viewer_region"].as_array().unwrap();
  assert!(region[0].as_f64().unwrap() > 0.4);
  assert!(region[1].as_f64().unwrap() < 0.0001);
  assert!(region[2].as_f64().unwrap() > 0.9999);
  assert_ne!(v.watch_cursor()["view"], cursor["view"]);
  for invalid in [
    json!({"op":"view","viewer_zoom":0.5,"viewer_tools":false}),
    json!({"op":"view","viewer_zoom":8.1}),
    json!({"op":"view","viewer_center":[-0.1,0.],"inspector":false}),
    json!({"op":"view","viewer_center":[1.]}),
    json!({"op":"view","viewer_zoom":2.,"video_height":1}),
    json!({"op":"view","viewer_zoom":1.,"viewer_guides":{"aspect":"5:4"}}),
    json!({"op":"view","viewer_zoom":1.,"viewer_guides":{"unknown":true}}),
  ] {
    v.reject(invalid);
  }
  let state = v.call(json!({"op":"state"}));
  assert_eq!(state["state"]["view"], *after);

  assert!(after["viewer_guide_region"].is_null());
  v.change(json!({"op":"view","viewer_guides":{"aspect":"9:16","center":true,"thirds":true}}));
  let guide = v.state["view"]["viewer_guide_region"].clone();
  assert!(guide.is_array());
  assert_eq!(v.state["view"]["viewer_guides"]["enabled"], true);
  v.change(json!({"op":"view","viewer_guides":{"enabled":false}}));
  assert!(v.state["view"]["viewer_guide_region"].is_null());
  v.change(json!({"op":"view","viewer_guides":{"enabled":true,"title_safe":true}}));
  assert_eq!(v.state["view"]["viewer_guide_region"], guide);
  assert_eq!(v.state["view"]["viewer_guides"]["thirds"], true);
  v.change(json!({"op":"view","viewer_zoom":1.,"viewer_tools":false}));
  assert_eq!(v.state["view"]["viewer_guide_region"], guide);
  assert_eq!(v.state["view"]["viewer_center"], json!([0.5, 0.5]));
  for field in [
    "source_ms",
    "shot_id",
    "tape_ms",
    "edit",
    "effects",
    "playing",
  ] {
    assert_eq!(before[field], v.state[field], "{field}");
  }
  assert_eq!(v.timeline(), timeline);
  v.change(json!({"op":"effects","action":"view","view":"framing"}));
  assert!(v.state["view"]["viewer_guide_region"].is_null());
  v.change(json!({"op":"effects","action":"view","view":"program"}));
  assert_eq!(v.state["view"]["viewer_guide_region"], guide);
  v.change(json!({"op":"project","action":"library"}));
  assert_eq!(v.state["view"]["viewer_guides"]["enabled"], false);
  assert_eq!(v.state["view"]["viewer_zoom"], 3.);
  assert_eq!(v.state["view"]["viewer_center"], json!([0.25, 0.5]));
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn panel_widths_reflow_without_editing_or_switching_the_active_shot() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  migrate(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  let first = json!({"op":"project","action":"open","sequence_id":"first"});
  let caps = v.call(json!({"op":"capabilities"}));
  assert_eq!(
    caps["data"]["panel_widths"]["sequence"]["media_pool"],
    json!([200, 640])
  );
  v.change(json!({"op":"view","media_pool_width":380,"inspector_width":245}));
  v.reject(json!({"op":"view","media_pool_width":220}));
  v.change(first.clone());
  v.change(json!({"op":"seek","tape_ms":720}));
  let timeline = v.timeline();
  let shot = v.state["shot_id"].clone();
  let source = v.state["source_ms"].clone();
  let original = v.state["view"]["panel_widths"].clone();
  assert_eq!(v.state["view"]["media_pool_width"], 0);
  v.change(json!({"op":"view","media_pool":true,"inspector":true,
    "media_pool_width":345,"inspector_width":300,"notes_width":325}));
  let view = &v.state["view"];
  assert_eq!(view["library_columns"], 3);
  assert_eq!(view["panel_widths"]["media_pool"], 345);
  assert_eq!(view["panel_widths"]["inspector"], 300);
  v.reject(json!({"op":"view","media_pool_width":500,"inspector_width":245,"library_mode":"list"}));
  v.reject(json!({"op":"view","notes_width":641}));
  v.change(json!({"op":"notes","action":"panel","open":true}));
  let view = &v.state["view"];
  assert_eq!(view["library_columns"], 3);
  assert_eq!(view["panel_widths"]["media_pool"], 345);
  assert_eq!(view["panel_widths"]["notes"], 325);
  assert_eq!(view["panel_widths"]["inspector"], 0);
  v.change(json!({"op":"view","inspector":true,"library_mode":"list"}));
  assert_eq!(v.state["view"]["panel_widths"]["inspector"], 300);
  assert_eq!(v.state["view"]["library_columns"], 1);
  v.change(json!({"op":"view","cinema":true}));
  assert!(v.state["view"]["library_columns"].is_null());
  assert_eq!(v.state["view"]["panel_widths"]["media_pool"], 0);
  v.change(json!({"op":"view","cinema":false}));
  v.change(json!({"op":"project","action":"library"}));
  assert_eq!(v.state["view"]["media_pool_width"], 380);
  assert_eq!(v.state["view"]["inspector_width"], 245);
  v.change(first);
  assert_eq!(v.state["view"]["media_pool_width"], 345);
  v.change(json!({"op":"view","media_pool_width":0,"inspector_width":0,"notes_width":0}));
  assert_eq!(v.state["view"]["panel_widths"], original);
  assert_eq!(v.state["shot_id"], shot);
  assert_eq!(v.state["source_ms"], source);
  assert_eq!(v.state["tape_ms"], 720);
  assert_eq!(v.timeline(), timeline);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn fixed_playhead_follows_the_output_clock_without_changing_edits() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  migrate(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  let first = json!({"op":"project","action":"open","sequence_id":"first"});
  let pin = json!({"op":"view","fixed_playhead":true,"zoom":"in"});
  assert_eq!(
    v.call(json!({"op":"capabilities"}))["data"]["fixed_playhead"],
    true
  );
  v.change(first.clone());
  let original = v.timeline();
  assert_eq!(v.state["view"]["fixed_playhead"], false);
  v.change(pin.clone());
  assert_eq!(v.state["view"]["fixed_playhead"], true);
  for (ms, start, end) in [
    (0, 0, 500),
    (680, 180, 1180),
    (1240, 740, 1360),
    (400, 0, 900),
  ] {
    v.change(json!({"op":"seek","tape_ms":ms}));
    assert_eq!(v.state["tape_ms"], ms);
    assert_eq!(v.state["view"]["viewport_span_ms"], 1000);
    assert_eq!(
      v.state["view"]["viewport"],
      json!({"start":start,"end":end})
    );
  }
  v.change(json!({"op":"project","action":"library"}));
  assert!(v.state["view"]["fixed_playhead"].is_null());
  v.reject(pin);
  v.change(first);
  assert_eq!(v.state["view"]["fixed_playhead"], true);
  assert_eq!(v.state["tape_ms"], 400);
  v.change(json!({"op":"view","zoom":"fit"}));
  assert_eq!(v.state["view"]["fixed_playhead"], false);
  assert_eq!(v.state["view"]["viewport"], json!({"start":0,"end":1360}));
  v.change(json!({"op":"view","zoom":"fit","fixed_playhead":true}));
  assert_eq!(v.state["view"]["viewport"], json!({"start":0,"end":1080}));
  v.reject(json!({"op":"view","zoom":"frames","viewport_span_ms":1000}));
  v.reject(json!({"op":"view","fixed_playhead":false,"viewport_span_ms":0}));
  assert_eq!(v.state["view"]["fixed_playhead"], true);
  v.change(json!({"op":"view","viewport_span_ms":1250}));
  assert_eq!(v.state["view"]["viewport"], json!({"start":0,"end":1025}));
  v.change(json!({"op":"view","zoom":"frames"}));
  assert_eq!(v.state["view"]["viewport_span_ms"], 1000);
  assert_eq!(v.state["view"]["viewport"], json!({"start":0,"end":900}));
  v.change(json!({"op":"view","fixed_playhead":false}));
  assert_eq!(v.state["tape_ms"], 400);
  assert_eq!(v.state["view"]["viewport"], json!({"start":0,"end":1000}));
  v.change(json!({"op":"view","viewport_span_ms":50_000}));
  assert_eq!(v.state["view"]["viewport_span_ms"], 1360);
  assert_eq!(v.timeline(), original);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn saved_edit_references_follow_sequence_ownership() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  migrate(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  let open = |id: &str| json!({"op":"project","action":"open","sequence_id":id});
  let pick = json!({"op":"edit","action":"select","version":3});
  for id in ["first", "second", "first"] {
    v.change(open(id));
    v.change(json!({"op":"edit","action":"save"}));
  }
  v.reject(pick.clone());
  v.change(json!({"op":"project","action":"source"}));
  let info = v.call(json!({"op":"edit","action":"list"}))["data"].take();
  assert_eq!(
    info["version_sequences"],
    json!({"1":"first","2":"second","3":"first"})
  );
  assert_eq!(info["selected_sequence"], "first");
  assert_eq!(info["selected_version"], 3);
  assert_eq!(info["reference_version"], 1);
  assert_eq!(info["reference_sequence"], "first");
  let original = v.state["source_ms"].clone();
  v.change(json!({"op":"edit","action":"select","version":3,"reference":2}));
  assert_eq!(v.state["edit"]["reference_sequence"], "second");
  v.reject(json!({"op":"edit","action":"select","version":2,"reference":2}));
  v.reject(json!({"op":"edit","action":"select","version":2,"reference":99}));
  v.change(pick);
  assert_eq!(v.state["edit"]["reference_version"], 1);
  assert_eq!(v.state["source_ms"], original);
  v.change(open("second"));
  v.change(json!({"op":"project","action":"library"}));
  assert_eq!(v.state["edit"]["selected_version"], 2);
  assert!(v.state["edit"]["reference_version"].is_null());
  v.change(json!({"op":"edit","action":"select","version":1}));
  assert_eq!(v.state["edit"]["reference_version"], 3);
  v.change(json!({"op":"edit","action":"save","target_sequence":"second"}));
  assert_eq!(v.state["edit"]["selected_version"], 1);
  assert_eq!(v.state["edit"]["reference_version"], 3);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn match_frame_round_trips_repeated_clips_and_both_sides_of_a_dissolve() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  migrate(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  let source = json!({"op":"project","action":"source"});
  let target = |clip: &str, shot: &str| {
    json!({
      "op":"project","action":"match_frame","sequence_id":"first","clip_id":clip,"shot_id":shot
    })
  };
  let first = target("middle", "first-shot-id");
  let last = target("middle", "second-shot-id");
  v.change(json!({"op":"project","action":"library"}));
  v.change(json!({"op":"seek","segment_id":"middle","source_ms":1560}));
  v.change(json!({"op":"marks","action":"set","start_ms":1160,"end_ms":1840}));
  let marks = v.state["range"].clone();
  assert!(!marks.is_null());
  v.reject(target("intro", "cutaway"));
  v.reject(target("middle", "cutaway"));
  let mut wrong = first.clone();
  wrong["sequence_id"] = json!("second");
  v.reject(wrong);
  for invalid in [999, 1320] {
    let mut request = first.clone();
    request["source_ms"] = json!(invalid);
    v.reject(request);
  }
  v.change(last.clone());
  assert_eq!(v.state["shot_id"], "second-shot-id");
  assert_eq!(v.state["source_ms"], 1560);
  assert_eq!(v.state["tape_ms"], 1040);
  v.reject(first.clone());
  v.change(source.clone());
  assert_eq!(v.state["source_ms"], 1560);
  assert_eq!(v.state["range"], marks);
  v.change(first.clone());
  assert_eq!(v.state["source_ms"], 1000);
  assert_eq!(v.state["tape_ms"], 0);
  v.change(json!({
    "op":"transition","action":"set","from":"first-shot-id","to":"cutaway",
    "kind":"dissolve","duration_ms":200
  }));
  let edited = v.timeline();
  v.change(source.clone());
  v.change(json!({"op":"history","action":"preview","sequence_id":"first","revision":1}));
  let mut outgoing = first;
  outgoing["source_ms"] = json!(1280);
  v.change(outgoing);
  assert_eq!(v.timeline(), edited);
  assert_eq!(v.state["tape_ms"], 280);
  assert_eq!(v.state["source_ms"], 1280);
  assert_eq!(v.state["shot_id"], "first-shot-id");
  assert_eq!(v.state["effects"]["view"], "source");
  v.change(source.clone());
  assert_eq!(v.state["source_ms"], 1280);
  v.change(json!({"op":"seek","segment_id":"intro","source_ms":240}));
  v.change(target("intro", "cutaway"));
  assert_eq!(v.state["tape_ms"], 160);
  assert_eq!(v.state["source_ms"], 240);
  assert_eq!(v.state["shot_id"], "cutaway");
  assert_eq!(v.state["effects"]["view"], "source_incoming");
  v.change(json!({"op":"files","action":"match"}));
  assert_eq!(v.state["files"]["origin"]["shot_id"], "cutaway");
  assert_eq!(v.state["source_ms"], 240);
  v.change(target("intro", "cutaway"));
  assert_eq!(v.state["effects"]["view"], "source_incoming");
  assert_eq!(v.state["tape_ms"], 160);
  v.change(source);
  assert_eq!(v.state["source_ms"], 240);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn library_usage_tracks_the_working_cut_across_background_edits_and_history() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  migrate(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  let library = json!({"op":"project","action":"library"});
  let open = json!({"op":"project","action":"open","sequence_id":"first"});
  let used = json!({"op":"filter","usage":"used"});
  let remove = json!({"op":"remove","target_sequence":"first","shot_id":"cutaway"});
  let page = json!({"op":"clips","visible":true});
  v.change(library.clone());
  v.change(used.clone());
  assert_eq!(v.state["visible_count"], 3);
  v.change(open.clone());
  v.change(remove);
  v.change(library.clone());
  assert_eq!(v.state["visible_count"], 2);
  assert_eq!(v.state["clip_id"], "middle");
  v.change(json!({"op":"seek","source_ms":1400}));
  v.change(json!({"op":"undo","target_sequence":"first"}));
  assert_eq!(v.state["visible_count"], 3);
  assert_eq!(v.state["source_ms"], 1400);
  v.change(json!({"op":"redo","target_sequence":"first"}));
  assert_eq!(v.state["visible_count"], 2);
  assert_eq!(v.state["source_ms"], 1400);
  assert_eq!(
    v.call(page.clone())["data"]["clips"][0]["project_uses"][1]["shot"],
    2
  );
  v.change(json!({"op":"filter","usage":"unused"}));
  assert_eq!(v.state["visible_count"], 1);
  let result = v.call(page);
  let intro = &result["data"]["clips"][0];
  assert_eq!(intro["clip_id"], "intro");
  assert_eq!(intro["used_in"], json!(["past_edit"]));
  assert_eq!(intro["used"], false);
  assert_eq!(intro["project_uses"], json!([]));

  // Previewing an earlier cut is read-only, restoring it changes usage.
  v.change(used);
  let files = json!({"op":"files","action":"list"});
  let before = v.state["files"]["pool_usage_id"].clone();
  assert_eq!(v.call(files.clone())["data"]["files"][0]["shot_count"], 3);
  v.change(json!({"op":"history","action":"preview","sequence_id":"first","revision":1}));
  assert_eq!(v.state["visible_count"], 2);
  assert_eq!(v.state["files"]["pool_usage_id"], before);
  v.change(open);
  assert_eq!(v.timeline()["shots"].as_array().unwrap().len(), 3);
  assert_eq!(
    v.call(json!({"op":"clips"}))["data"]["clips"][0]["used"],
    false
  );
  // Match the shot that only exists in the history preview. Its range
  // must not be taken from the working cut or counted as a current use.
  v.change(json!({"op":"seek","shot_id":"cutaway","source_ms":480}));
  v.change(json!({"op":"files","action":"match"}));
  assert_eq!(v.state["source_ms"], 480);
  assert_eq!(v.state["files"]["origin"]["kind"], "preview");
  assert_eq!(v.state["files"]["pool_usage_id"], before);
  assert_eq!(v.state["files"]["shot_count"], 3);
  assert_eq!(v.state["files"]["origin"]["retained"], json!(200..800));
  assert_eq!(v.state["files"]["matches"], json!([]));
  v.change(json!({"op":"files","action":"mark_match"}));
  assert_eq!(v.state["range"], json!(200..800));
  v.change(library);
  assert_eq!(v.state["visible_count"], 2);
  let state = v.call(json!({"op":"project","action":"list"}));
  assert_eq!(state["data"]["sequences"][0]["shot_count"], 2);
  v.change(json!({"op":"history","action":"restore","sequence_id":"first","revision":1}));
  assert_eq!(v.state["visible_count"], 3);
  assert_ne!(v.state["files"]["pool_usage_id"], before);
  assert_eq!(v.call(files)["data"]["files"][0]["shot_count"], 4);
  assert_eq!(v.state["edit"]["mode"], "review");
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn history_survives_navigation_restart_and_a_standalone_relink() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  migrate(&root);
  let args = ["--project", "workspace/project.cutproj"];
  let mut viewer = Viewer::launch_with(&root, &args);
  let first = json!({"op":"project","action":"open","sequence_id":"first"});
  let second = json!({"op":"project","action":"open","sequence_id":"second"});
  let history = json!({"op":"history","action":"list","sequence_id":"first"});
  let save = json!({"op":"edit","action":"save","target_sequence":"first"});
  viewer.change(first.clone());
  assert_eq!(
    viewer.call(json!({"op":"capabilities"}))["data"]["timecode"]["fps"],
    30
  );
  viewer.change(json!({"op":"seek","timecode":"00:00:00:02"}));
  assert_eq!(viewer.state["tape_ms"], 66);
  assert_eq!(viewer.state["timecode"], "00:00:00:02");
  viewer.reject(json!({"op":"seek","timecode":"00:00:00:30"}));
  viewer.reject(json!({"op":"seek","timecode":"01:30:00:00"}));
  viewer.reject(json!({"op":"seek","timecode":"00:00:00:00","tape_ms":0}));
  viewer.reject(json!({"op":"seek","timecode":"00:00:00:00","source_ms":0}));
  viewer.change(json!({"op":"seek","tape_ms":0}));
  viewer.change(json!({"op":"history","action":"panel","sequence_id":"first","open":true}));
  viewer.change(json!({"op":"notes","action":"add","text":"Review this opening"}));
  viewer.change(save.clone());
  viewer.change(second.clone());
  let screen = viewer.timeline();
  let trim = json!({"op":"trim","target_sequence":"first","if_revision":2,"shots":[{"shot_id":"second-shot-id","start_ms":1520}]});
  viewer.change(trim.clone());
  viewer.reject(trim);
  let data = viewer.call(history.clone())["data"].take();
  assert_eq!(data["current"]["head"], 3, "{data}");
  assert_eq!(data["current"]["draft"], true);
  assert_eq!(data["revisions"][2]["actor"], "agent");
  assert_eq!(data["revisions"][2]["operation"], "trim");
  assert_eq!(data["annotations"][0]["revision"], 1);
  assert_eq!(viewer.timeline()["shots"], screen["shots"]);
  // Read the exact change in a parked document. The foreground timeline,
  // active session and action counter must all stay put.
  let diff =
    |revision| json!({"op":"history","action":"diff","sequence_id":"first","revision":revision});
  let r = viewer.call(diff(3));
  assert_eq!(r["state"]["revision"], viewer.state["revision"]);
  assert_eq!(r["state"]["sequence_id"], "second");
  assert_eq!(r["data"]["from_revision"], 2);
  assert_eq!(r["data"]["actor"], "agent");
  assert_eq!(r["data"]["same_edit"], false);
  let description = r["data"]["changes"][0].as_str().unwrap();
  assert!(
    description.contains("second-shot-id") && description.contains("01.520"),
    "{description}"
  );
  let group = &r["data"]["groups"][0];
  assert_eq!(group["kind"], "shot");
  assert_eq!(group["id"], "second-shot-id");
  assert_ne!(group["before_ms"], group["after_ms"]);
  assert_eq!(group["lines"]["start"], 0);
  let start = viewer.call(diff(1));
  assert!(start["data"]["from_revision"].is_null());
  assert!(start["data"]["same_edit"].is_null());
  let checkpoint = viewer.call(diff(2));
  assert_eq!(checkpoint["data"]["same_edit"], true);
  assert_eq!(checkpoint["data"]["changes"], json!([]));
  viewer.reject(diff(99));
  let mut reverse = diff(2);
  reverse["from_revision"] = json!(3);
  let r = viewer.call(reverse.clone());
  assert_eq!(r["data"]["parent"], 1);
  assert_eq!(r["data"]["from_revision"], 3);
  assert!(r["data"]["changes"][0].as_str().unwrap().contains("01.440"));
  reverse["from_revision"] = json!(99);
  viewer.reject(reverse);
  assert_eq!(viewer.timeline()["shots"], screen["shots"]);
  // An archived revision can be inspected without replacing the open edit.
  viewer.change(first.clone());
  viewer.change(json!({"op":"seek","tape_ms":240}));
  viewer.change(json!({"op":"view","zoom":"clip","inspector_section":"history"}));
  let viewport = viewer.state["view"]["viewport"].clone();
  assert_eq!(viewer.state["edit"]["can_undo"], true);
  #[cfg(feature = "visual-tests")]
  {
    let click = |v: &mut Viewer, key: &str| {
      v.change(json!({"op":"test_monitor","control":key}));
    };
    let group = viewer.call(diff(3))["data"]["groups"][0].clone();
    // Notes occupy the right panel after adding a note. The strip is
    // reachable there and opens the revision Inspector explicitly.
    assert_eq!(viewer.state["notes"]["panel"], true);
    click(&mut viewer, "strip-details");
    assert_eq!(viewer.state["notes"]["panel"], false);
    let end = Instant::now() + Duration::from_secs(5);
    while viewer.call(json!({"op":"state"}))["state"]["view"]["revision_details"]["pending"] == true
    {
      assert!(Instant::now() < end);
      thread::sleep(Duration::from_millis(20));
    }
    for (side, rev) in [("before", 2), ("after", 3), ("before", 2)] {
      click(&mut viewer, &format!("change-{side}"));
      assert_eq!(viewer.state["edit"]["preview_revision"], rev);
      assert_eq!(viewer.state["edit"]["history"]["head"], 3);
      assert_eq!(viewer.state["tape_ms"], group[format!("{side}_ms")]);
      assert_eq!(viewer.state["shot_id"], "second-shot-id");
      assert_eq!(viewer.state["view"]["revision_details"]["focused"], 0);
      assert_eq!(viewer.state["edit"]["history_panel"], false);
    }
    click(&mut viewer, "changes-resume");
    assert_eq!(viewer.state["edit"]["history_panel"], true);
    assert!(viewer.state["view"]["revision_details"].is_null());
    click(&mut viewer, "revision-details");
    click(&mut viewer, "revision-list-back");
    assert_eq!(viewer.state["tape_ms"], 240);
    assert_eq!(viewer.state["view"]["viewport"], viewport);
    assert_eq!(viewer.state["edit"]["can_undo"], true);
    assert_eq!(
      viewer.call(history.clone())["data"]["revisions"],
      data["revisions"]
    );
  }
  let preview = json!({"op":"history","action":"preview","sequence_id":"first","revision":1});
  let resume = json!({"op":"history","action":"resume","sequence_id":"first"});
  viewer.change(preview.clone());
  viewer.change(json!({"op":"seek","tape_ms":720}));
  viewer.reject(json!({"op":"history","action":"preview","sequence_id":"first","revision":99}));
  viewer.change(json!({"op":"history","action":"preview","sequence_id":"first","revision":2}));
  viewer.change(resume.clone());
  assert_eq!(viewer.state["tape_ms"], 240);
  assert_eq!(viewer.state["view"]["viewport"], viewport);
  assert_eq!(viewer.state["edit"]["can_undo"], true);
  assert_eq!(viewer.state["edit"]["history"]["head"], 3);
  viewer.change(second);
  viewer.change(preview);
  viewer.change(resume);
  assert_eq!(viewer.timeline()["shots"], screen["shots"]);
  viewer.change(first.clone());
  assert_eq!(viewer.state["tape_ms"], 240);
  assert_eq!(viewer.state["edit"]["can_undo"], true);
  viewer.change(json!({"op":"project","action":"snapshot","name":"Together"}));
  viewer.change(json!({"op":"history","action":"branch","name":"alternative","sequence_id":"first","revision":1}));
  viewer.change(json!({"op":"history","action":"checkout","name":"main","sequence_id":"first"}));
  viewer.change(first.clone());
  assert_eq!(viewer.timeline()["shots"][2]["start_ms"], 1520);
  drop(viewer);
  fs::remove_file(root.join("s")).unwrap();
  let mut viewer = Viewer::launch_with(&root, &args);
  viewer.change(first.clone());
  assert_eq!(viewer.timeline()["shots"][2]["start_ms"], 1520);
  assert_eq!(viewer.state["edit"]["current_version"], 1);
  viewer.change(save);
  assert_eq!(viewer.state["edit"]["current_version"], 2);
  viewer.change(json!({"op":"history","action":"preview","revision":2,"sequence_id":"first"}));
  assert_eq!(viewer.timeline()["shots"][2]["start_ms"], 1440);
  assert_eq!(viewer.state["edit"]["history"]["head"], 4);
  viewer.change(json!({"op":"history","action":"resume","sequence_id":"first"}));
  assert_eq!(viewer.timeline()["shots"][2]["start_ms"], 1520);
  viewer.change(json!({"op":"history","action":"restore","revision":2,"sequence_id":"first"}));
  assert_eq!(viewer.timeline()["shots"][2]["start_ms"], 1440);
  assert_eq!(viewer.state["edit"]["history"]["head"], 5);
  let restored = viewer.call(diff(5));
  assert_eq!(restored["data"]["operation"], "restore");
  assert_eq!(restored["data"]["from_revision"], 4);
  assert_eq!(restored["data"]["same_edit"], false);
  viewer.change(json!({"op":"history","action":"discard","sequence_id":"first"}));
  assert_eq!(viewer.timeline()["shots"][2]["start_ms"], 1520);
  viewer.change(
    json!({"op":"project","action":"preview_snapshot","name":"Together","sequence_id":"first"}),
  );
  assert_eq!(viewer.state["edit"]["preview_revision"], 3);
  viewer.change(json!({"op":"project","action":"library"}));
  viewer.change(json!({"op":"edit","action":"compare","a":1,"b":2}));
  assert_eq!(viewer.state["edit"]["mode"], "compare");
  drop(viewer);
  fs::remove_file(root.join("s")).unwrap();
  for (p, original) in originals {
    assert_eq!(fs::read(p).unwrap(), original);
  }
  assert!(!root.join("clips/.clip-review/edits").exists());
  let standalone = root.join("standalone");
  fs::create_dir(&standalone).unwrap();
  fs::copy(
    root.join("workspace/first.cut"),
    standalone.join("single.cut"),
  )
  .unwrap();
  fs::rename(
    root.join("media/sample.mp4"),
    root.join("media/renamed.mp4"),
  )
  .unwrap();
  fs::rename(root.join("clips"), root.join("unavailable")).unwrap();
  let mut viewer = Viewer::launch_with(
    &root,
    &[
      "--sequence",
      "standalone/single.cut",
      "--source-dir",
      "media",
    ],
  );
  assert_eq!(viewer.timeline()["shots"][2]["start_ms"], 1520);
  assert_eq!(viewer.state["clip_count"], 2);
  assert_eq!(viewer.state["edit"]["versions"], json!([1, 2]));
  assert_eq!(
    viewer.call(json!({"op":"notes","action":"list"}))["data"][0]["text"],
    "Review this opening"
  );
  viewer.change(json!({"op":"history","action":"verify","mode":"full","sequence_id":"first"}));
  let deadline = Instant::now() + Duration::from_secs(5);
  loop {
    let data = viewer.call(history.clone())["data"].take();
    if data["current"]["verification"]["status"] == "verified" {
      assert_eq!(data["current"]["verification"]["mode"], "full");
      break;
    }
    assert!(Instant::now() < deadline, "{data}");
    thread::sleep(Duration::from_millis(50));
  }
  viewer.change(json!({"op":"render","action":"frame","width":160,"output":"check.png"}));
  loop {
    let info = viewer.call(json!({"op":"render","action":"status"}));
    if info["data"]["status"] == "completed" {
      break;
    }
    assert!(Instant::now() < deadline, "{info}");
    thread::sleep(Duration::from_millis(50));
  }
  assert_eq!(viewer.call(history)["data"]["renders"][0]["revision"], 6);
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn merge_preserves_both_legacy_saves_and_an_exported_draft() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  let mut legacy = Viewer::launch_with(&root, &["--project", "project.json"]);
  for name in ["first", "second"] {
    legacy.change(json!({"op":"project","action":"open","sequence_id":name}));
    legacy.change(json!({"op":"edit","action":"save"}));
  }
  legacy.change(json!({"op":"trim","shots":[{"shot_id":"first-shot-id","start_ms":2240}]}));
  let mut draft = legacy.call(json!({"op":"edit","action":"export"}))["data"].take();
  let input = root.join("draft.json");
  fs::write(&input, serde_json::to_vec(&draft).unwrap()).unwrap();
  drop(legacy);
  fs::remove_file(root.join("s")).unwrap();
  let run = || {
    Command::new(APP)
      .current_dir(&root)
      .args([
        "migrate",
        "--project",
        "project.json",
        "--draft",
        "draft.json",
        "--merge",
        "second=first",
        "--output",
        "cuts",
      ])
      .output()
      .unwrap()
  };
  let result = run();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  assert!(!run().status.success());
  let mut v = Viewer::launch_with(&root, &["--project", "cuts/project.cutproj"]);
  assert_eq!(
    v.call(json!({"op":"project","action":"list"}))["data"]["sequences"]
      .as_array()
      .unwrap()
      .len(),
    1
  );
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  draft["sequence_id"] = json!("first");
  assert_eq!(
    v.call(json!({"op":"edit","action":"export"}))["data"],
    draft
  );
  assert_eq!(v.state["edit"]["history"]["draft"], true);
  assert_eq!(v.state["edit"]["history"]["branch"], "second");
  assert_eq!(v.state["edit"]["versions"], json!([1, 2]));
  v.change(json!({"op":"history","action":"checkout","sequence_id":"first","name":"main"}));
  assert_eq!(v.state["edit"]["current_version"], 1);
  assert_eq!(v.timeline()["shots"].as_array().unwrap().len(), 3);
  v.change(json!({"op":"history","action":"checkout","sequence_id":"first","name":"second"}));
  assert_eq!(v.state["edit"]["current_version"], 2);
  assert_eq!(v.timeline()["shots"][0]["start_ms"], 2240);
  v.change(json!({"op":"history","action":"preview","sequence_id":"first","revision":3}));
  v.change(json!({"op":"trim","shots":[{"shot_id":"first-shot-id","start_ms":1080}]}));
  assert_eq!(v.state["edit"]["history"]["branch"], "edit-6");
  let list = v.call(json!({"op":"history","action":"list","sequence_id":"first"}));
  assert_eq!(list["data"]["branches"]["second"]["head"], 5);
  assert_eq!(list["data"]["revisions"][5]["parent"], 3);
  let fork = v.call(json!({"op":"history","action":"diff","sequence_id":"first","revision":6}));
  assert_eq!(fork["data"]["from_revision"], 3);
  assert_eq!(fork["data"]["same_edit"], false);
  for (p, original) in originals {
    assert_eq!(fs::read(p).unwrap(), original);
  }
}
