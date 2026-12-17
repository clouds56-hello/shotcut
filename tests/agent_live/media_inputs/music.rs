use super::*;

#[path = "music/fades.rs"]
mod fades;
#[path = "music/volume.rs"]
mod volume;

fn cues() -> (tempfile::TempDir, Viewer, Value) {
  let (folder, root) = project();
  let status = Command::new(env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into()))
    .args([
      "-nostdin",
      "-v",
      "error",
      "-f",
      "lavfi",
      "-i",
      r"aevalsrc=0.5*sin(2*PI*880*t)*(between(t\,0.75\,0.85)+between(t\,1.75\,1.85)):s=48000:d=4",
    ])
    .arg(root.join("media/cues.wav"))
    .status()
    .unwrap();
  assert!(status.success());
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let id = v.call(json!({"op":"assets","action":"list"}))["data"]["assets"][0]["asset_id"].take();
  prepare(&mut v, &id);
  v.change(json!({"op":"seek","tape_ms":120}));
  (folder, v, id)
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "uses a hidden native project viewer"]
fn music_edges_preview_cancel_snap_and_commit_only_once() {
  let (_folder, mut v, id) = cues();
  let video = v.timeline();
  v.change(json!({"op":"assets","action":"set_music","asset_id":id,"start_ms":-70,"level":42}));
  let original = v.state["music"].clone();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  let pixels = f64::from(v.capture().width() - 132) / 1360.;
  // Aim just short of the playhead and two hard cuts to test snapping.
  let drag = |control, ms: i32| {
    json!({"op":"test_monitor","control":control,
    "drag_px":(f64::from(ms)*pixels).round() as i32 - 2*ms.signum()})
  };
  let mut trim = drag("music-trim-in", 120);
  trim["down"] = json!(true);
  v.change(trim.clone());
  let preview = &v.state["music"]["drag"];
  assert_eq!(preview["handle"], "trim_in");
  assert_eq!(preview["target"], "playhead");
  assert_eq!(preview["clip"]["in_ms"], 190);
  assert_eq!(preview["region"]["tape_in_ms"], 120);
  assert_eq!(v.state["assets"]["a2"]["preview"], true);
  assert_eq!(v.state["assets"]["a2"]["source_range_ms"]["start"], 190);
  assert_eq!(v.state["music"]["clip"], original["clip"]);
  assert_eq!(v.state["edit"]["history"]["head"], head);
  v.reject(json!({"op":"music","action":"clip","reset":true}));
  v.change(json!({"op":"test_monitor","control":"key-escape"}));
  assert_eq!(v.state["music"], original);
  v.change(trim);
  v.change(json!({"op":"test_monitor","control":"music-trim-in","down":false}));
  assert_eq!(v.state["music"]["clip"]["in_ms"], 190);
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  v.change(drag("music-trim-out", -440));
  assert_eq!(v.state["music"]["clip"]["out_ms"], 990);
  v.change(drag("music-fade-in", 200));
  assert_eq!(v.state["music"]["clip"]["fade_in_ms"], 200);
  v.change(drag("music-fade-out", -130));
  let edited = v.state["music"].clone();
  let tail = edited["clip"]["fade_out_ms"].as_u64().unwrap();
  assert!(tail.abs_diff(130) < 6);
  assert_eq!(v.state["edit"]["history"]["head"], head + 4);
  assert_eq!(edited["start_ms"], -70);
  assert_eq!(edited["level"], 42);
  assert_eq!(edited["region"]["tape_out_ms"], 920);
  v.change(json!({"op":"test_monitor","control":"reset-music-fade-in"}));
  assert_eq!(v.state["music"]["clip"]["fade_in_ms"], 0);
  assert_eq!(v.state["music"]["clip"]["fade_out_ms"], tail);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["music"], edited);
  v.change(json!({"op":"view","waveforms":false}));
  v.change(json!({"op":"test_monitor","control":"reset-music-trim-out"}));
  assert!(v.state["music"]["clip"]["out_ms"].is_null());
  assert_eq!(v.state["music"]["region"]["tape_out_ms"], 1360);
  v.change(json!({"op":"undo"}));
  v.change(json!({"op":"test_monitor","control":"music-clear-clip"}));
  assert_eq!(v.state["music"], original);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["music"], edited);
  v.change(json!({"op":"redo"}));
  assert_eq!(v.state["music"], original);
  assert_eq!(v.timeline(), video);
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.state["window_active"], false);
  assert_eq!(v.state["window_visible"], false);
}

#[test]
#[ignore = "uses a hidden native project viewer"]
fn music_clip_plans_sample_and_preserve_the_edit_after_reopening() {
  let (folder, mut v, id) = cues();
  let video = v.timeline();
  v.change(json!({"op":"assets","action":"set_music","asset_id":id,"start_ms":-70,"level":42}));
  let before = v.state["music"].clone();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  let cursor = v.watch_cursor();
  let mut request = json!({"op":"music","action":"clip","in_ms":270,"out_ms":1270,
    "fade_in_ms":200,"fade_out_ms":300,"dry_run":true,"if_revision":head,"if_timeline":video["timeline_id"]});
  let plan = v.call(request.clone())["data"].take();
  assert_eq!(plan["start_ms"], -70);
  assert_eq!(
    plan["region"],
    json!({"source_in_ms":270,"source_out_ms":1270,
    "tape_in_ms":200,"tape_out_ms":1200,"fade_in_ms":200,"fade_out_ms":300})
  );
  for mut invalid in [
    json!({}),
    json!({"in_ms":-1}),
    json!({"out_ms":null}),
    json!({"in_ms":4000}),
    json!({"out_ms":4001}),
    json!({"in_ms":900,"out_ms":900}),
    json!({"in_ms":400,"out_ms":900,"fade_in_ms":150,"fade_out_ms":351}),
    json!({"tape_ms":1360}),
    json!({"fade_out_ms":1400}),
    json!({"reset":true,"in_ms":0}),
    json!({"fade_ms":0}),
    json!({"out_ms":750,"if_timeline":"stale","dry_run":true}),
  ] {
    invalid["op"] = json!("music");
    invalid["action"] = json!("clip");
    v.reject(invalid);
  }
  assert_eq!(v.watch_cursor(), cursor);
  request["dry_run"] = json!(false);
  assert_eq!(v.change(request.clone()), plan);
  v.reject(request);
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  assert_eq!(v.state["music"]["clip"], plan["clip"]);
  assert_eq!(v.state["music"]["region"], plan["region"]);
  let cursor = v.watch_cursor();
  for (ms, source, gain) in [
    (199, None, 0.),
    (200, Some(270), 0.),
    (300, Some(370), 0.5),
    (600, Some(670), 1.),
    (1050, Some(1120), 0.5),
    (1200, None, 0.),
  ] {
    let data = v.call(json!({"op":"music","action":"sample","tape_ms":ms}))["data"].take();
    assert_eq!(
      data,
      json!({"source_ms":source,"tape_ms":ms,"gain":gain,"level_percent":42.*gain})
    );
  }
  let hits = v.call(json!({"op":"music","action":"hits"}));
  assert_eq!(hits["data"]["hits"][0]["tape_ms"], 680);
  assert_eq!(hits["data"]["hits"][1]["tape_ms"], Value::Null);
  v.reject(json!({"op":"music","action":"place","hit":2}));
  v.reject(json!({"op":"music","action":"sample","tape_ms":1360}));
  assert_eq!(cursor, v.watch_cursor());
  assert!(v.state["assets"]["aligned_start_ms"].is_null());
  let align = json!({"op":"assets","action":"set_music","asset_id":id,"reposition":true,"align_playheads":true});
  v.reject(align.clone());
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["music"], before);
  v.change(json!({"op":"redo"}));
  assert_eq!(v.state["music"]["region"], plan["region"]);
  v.change(json!({"op":"music","action":"place","source_ms":270,"tape_ms":0}));
  assert_eq!(v.state["music"]["start_ms"], -270);
  assert_eq!(v.state["music"]["clip"], plan["clip"]);
  v.change(json!({"op":"music","action":"clip","reset":true}));
  assert_eq!(v.state["music"]["clip"], before["clip"]);
  assert_eq!(v.state["music"]["start_ms"], -270);
  v.change(json!({"op":"undo"}));
  let export = v.call(json!({"op":"edit","action":"export"}));
  assert_eq!(export["data"]["music"]["clip"], plan["clip"]);
  v.change(json!({"op":"edit","action":"save"}));
  assert_eq!(v.timeline(), video);
  drop(v);
  let root = folder.path().canonicalize().unwrap();
  fs::remove_file(root.join("s")).unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(v.state["music"]["clip"], plan["clip"]);
  assert_eq!(v.state["music"]["start_ms"], -270);
  prepare(&mut v, &id);
  assert_eq!(
    v.state["assets"]["a2"]["source_range_ms"],
    json!({"start":270,"end":1270})
  );
  v.change(json!({"op":"seek","tape_ms":120}));
  v.change(json!({"op":"assets","action":"seek","position_ms":750}));
  v.change(align);
  assert_eq!(v.state["music"]["start_ms"], -630);
  assert_eq!(v.state["music"]["level"], 42);
  assert_eq!(v.state["music"]["clip"], plan["clip"]);
  assert_eq!(v.state["music"]["region"]["source_in_ms"], 630);
  assert_eq!(v.timeline(), video);
}

#[test]
#[ignore = "uses a hidden native project viewer"]
fn music_clip_can_be_spotted_and_undone_on_a_background_sequence() {
  let (_folder, mut v, id) = cues();
  let before = v.state["music"].clone();
  v.change(json!({"op":"project","action":"open","sequence_id":"second","background":true}));
  v.change(
    json!({"op":"assets","action":"set_music","asset_id":id,"target_sequence":"second","level":32}),
  );
  let other = |v: &Viewer| v.call(json!({"op":"music","target_sequence":"second"}))["data"].take();
  let original = other(&v);
  let mut request = json!({"op":"music","action":"clip","target_sequence":"second","in_ms":1500,
    "out_ms":2200,"tape_ms":20,"fade_in_ms":200,"fade_out_ms":100,"dry_run":true});
  let plan = v.call(request.clone())["data"].take();
  assert_eq!(original, other(&v));
  assert_eq!(plan["start_ms"], -1480);
  request["dry_run"] = json!(false);
  assert_eq!(v.change(request), plan);
  assert_eq!(other(&v)["region"], plan["region"]);
  let sample =
    v.call(json!({"op":"music","action":"sample","tape_ms":120,"target_sequence":"second"}));
  assert_eq!(sample["data"]["source_ms"], 1600);
  assert_eq!(sample["data"]["level_percent"], 16.);
  v.change(json!({"op":"undo","target_sequence":"second"}));
  assert_eq!(original, other(&v));
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.state["music"], before);
}

#[test]
#[ignore = "uses a hidden native project viewer"]
fn music_place_plans_are_read_only_and_follow_picture_edits_in_undo_order() {
  let (_folder, mut v, id) = cues();
  let original = v.state["music"].clone();
  let video = v.timeline();
  v.change(json!({"op":"music","action":"set","level":66}));
  v.change(json!({"op":"trim","shots":[{"shot_id":"second-shot-id","start_ms":1520}]}));
  let trimmed = v.timeline();
  assert_eq!(trimmed["duration_ms"], 1280);
  let score = v.state["music"].clone();
  assert_eq!(score["file_name"], "score.wav");
  v.change(json!({"op":"assets","action":"set_music","asset_id":id,"start_ms":-70,"level":42}));
  let head = v.state["edit"]["history"]["head"].clone();
  let cursor = v.watch_cursor();
  let mut request = json!({"op":"music","action":"place","hit":2,"shot_id":"cutaway",
    "if_revision":head,"if_timeline":trimmed["timeline_id"],"dry_run":true});
  let plan = v.call(request.clone())["data"].take();
  assert_eq!(
    plan,
    json!({"source_ms":1750,"hit":2,"target":"cut","tape_ms":320,"start_ms":-1430,"delta_ms":-1360})
  );
  assert_eq!(v.watch_cursor(), cursor);
  for invalid in [
    json!({"hit":0}),
    json!({"hit":3}),
    json!({"hit":1,"source_ms":750}),
    json!({"source_ms":4001}),
    json!({"tape_ms":100}),
    json!({"source_ms":0,"tape_ms":1280}),
    json!({"hit":1,"tape_ms":1281}),
    json!({"hit":1,"shot_id":"absent"}),
    json!({"hit":1,"tape_ms":120,"shot_id":"cutaway"}),
    json!({"hit":1,"if_timeline":"stale","dry_run":true}),
    json!({"hit":1,"level":5}),
  ] {
    let mut bad = invalid;
    bad["op"] = json!("music");
    bad["action"] = json!("place");
    v.reject(bad);
  }
  assert_eq!(v.watch_cursor(), cursor);
  request["dry_run"] = json!(false);
  assert_eq!(v.change(request.clone()), plan);
  v.reject(request);
  assert_ne!(v.watch_cursor()["music"], cursor["music"]);
  assert_eq!(v.timeline(), trimmed);
  assert_eq!(v.state["music"]["level"], 42);
  let after = v.state["edit"]["history"]["head"].clone();
  let same = v.change(json!({"op":"music","action":"place","source_ms":1750,"tape_ms":320}));
  assert_eq!(same["delta_ms"], 0);
  v.change(json!({"op":"music","action":"set","show_hits":false}));
  assert_eq!(v.state["edit"]["history"]["head"], after);
  v.change(json!({"op":"music","action":"set","level":30,"solo":true}));
  v.change(json!({"op":"music","action":"remove"}));
  assert_eq!(v.state["music"]["attached"], false);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["music"]["file_name"], "cues.wav");
  assert_eq!(v.state["music"]["solo"], true);
  assert_eq!(v.state["music"]["level"], 30);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["music"]["solo"], false);
  assert_eq!(v.state["music"]["level"], 42);
  assert_eq!(v.state["music"]["start_ms"], -1430);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["music"]["start_ms"], -70);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["music"]["file_name"], score["file_name"]);
  assert_eq!(v.state["music"]["level"], score["level"]);
  assert_eq!(v.timeline(), trimmed);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), video);
  assert_eq!(v.state["music"]["file_name"], original["file_name"]);
  assert_eq!(v.state["music"]["level"], 66);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["music"]["level"], original["level"]);
  v.change(json!({"op":"redo"}));
  v.change(json!({"op":"redo"}));
  assert_eq!(v.timeline(), trimmed);
  v.change(json!({"op":"redo"}));
  assert_eq!(v.state["music"]["file_name"], "cues.wav");
  v.change(json!({"op":"redo"}));
  assert_eq!(v.state["music"]["start_ms"], -1430);
  let position = v.state["tape_ms"].clone();
  let at = v.change(json!({"op":"music","action":"place","source_ms":120}));
  assert_eq!(at["target"], "playhead");
  assert_eq!(at["tape_ms"], position);
  assert_eq!(v.state["tape_ms"], position);
  v.reject(json!({"op":"redo"}));
}

#[test]
#[ignore = "uses a hidden native project viewer"]
fn music_place_and_undo_on_another_tab_preserve_the_monitor() {
  let (_folder, mut v, id) = cues();
  let before = v.state["music"].clone();
  let video = v.timeline();
  v.change(json!({"op":"project","action":"open","sequence_id":"second","background":true}));
  let other = |v: &Viewer| v.call(json!({"op":"music","target_sequence":"second"}))["data"].take();
  v.change(
    json!({"op":"assets","action":"set_music","asset_id":id,"target_sequence":"second","level":32}),
  );
  let mut request = json!({"op":"music","action":"place","target_sequence":"second","hit":1,
    "shot_id":"first-shot-id","dry_run":true});
  let plan = v.call(request.clone())["data"].take();
  assert_eq!(plan["target"], "start");
  assert_eq!(plan["start_ms"], -750);
  assert_eq!(other(&v)["start_ms"], 0);
  request["dry_run"] = json!(false);
  assert_eq!(v.change(request), plan);
  assert_eq!(other(&v)["start_ms"], -750);
  v.change(json!({"op":"undo","target_sequence":"second"}));
  assert_eq!(other(&v)["start_ms"], 0);
  v.change(json!({"op":"undo","target_sequence":"second"}));
  assert_eq!(other(&v)["attached"], false);
  v.change(json!({"op":"redo","target_sequence":"second"}));
  v.change(json!({"op":"redo","target_sequence":"second"}));
  assert_eq!(other(&v)["start_ms"], -750);
  assert_eq!(other(&v)["level"], 32);
  assert_eq!(v.state["music"], before);
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.state["sequence_id"], "first");
  assert_eq!(v.timeline(), video);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "uses a hidden native project viewer"]
fn music_move_previews_and_snaps_one_hit_without_seeking_or_changing_the_mix() {
  let (_folder, mut v, id) = cues();
  let video = v.timeline();
  v.change(json!({"op":"assets","action":"set_music","asset_id":id,"start_ms":-70,"level":42}));
  let original = v.state["music"].clone();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  let width = f64::from(v.capture().width() - 132);
  // The first transient at 750 ms is visible at 680 ms, the center of the
  // strip. Drop two pixels short of the cut to exercise the snap tolerance.
  let dx = (-360. * width / 1360.).round() as i32 + 2;
  let hold = json!({"op":"test_monitor","control":"music-move","drag_px":dx,"down":true});
  let release = json!({"op":"test_monitor","control":"music-move","down":false});
  let plan = v
    .call(json!({"op":"music","action":"place","hit":1,"shot_id":"cutaway","dry_run":true}))["data"]
    .take();
  let target =
    |v: &Viewer| v.call(json!({"op":"timeline_snap","tape_ms":682}))["data"]["snap_target"].clone();
  assert_eq!(target(&v), json!({"target":"hit","number":1,"tape_ms":680}));
  v.change(json!({"op":"music","action":"set","show_hits":false}));
  assert!(target(&v).is_null());
  v.change(json!({"op":"music","action":"set","show_hits":true}));
  v.change(json!({"op":"view","waveforms":false}));
  assert!(target(&v).is_null());
  v.change(json!({"op":"view","waveforms":true}));
  assert_eq!(target(&v)["target"], "hit");
  v.change(json!({"op":"view","snapping":false}));
  v.change(hold.clone());
  assert_eq!(v.state["music"]["drag"]["target"], "position");
  assert!(v.state["music"]["drag"]["hit"].is_null());
  assert_ne!(v.state["music"]["drag"]["tape_ms"], 320);
  v.change(json!({"op":"test_monitor","control":"key-escape"}));
  v.change(json!({"op":"view","snapping":true}));
  v.change(json!({"op":"timeline_marks","action":"set","start_ms":407,"end_ms":1234}));
  v.change(json!({"op":"test_monitor","control":"music-move","down":true,"drag_px":(-273. * width / 1360.).round() as i32 + 2}));
  assert_eq!(v.state["music"]["drag"]["target"], "in");
  assert_eq!(v.state["music"]["drag"]["tape_ms"], 407);
  v.change(json!({"op":"test_monitor","control":"key-escape"}));
  v.change(json!({"op":"timeline_marks","action":"clear"}));
  v.change(json!({"op":"test_monitor","control":"music-move","drag_px":2}));
  assert_eq!(v.state["music"], original);
  v.change(hold.clone());
  assert_eq!(v.state["music"]["drag"], plan);
  assert_eq!(v.state["music"]["start_ms"], -70);
  assert_eq!(
    v.state["assets"]["a2"],
    json!({
      "start_ms":-430,"source_range_ms":{"start":430,"end":1790},"level":42,"preview":true
    })
  );
  assert_eq!(v.state["edit"]["history"]["head"], head);
  v.reject(json!({"op":"music","action":"set","level":75}));
  v.change(json!({"op":"test_monitor","control":"key-escape"}));
  assert_eq!(v.state["music"], original);
  assert_eq!(v.state["assets"]["a2"]["source_range_ms"]["start"], 70);
  assert_eq!(v.state["assets"]["a2"]["preview"], false);
  v.change(json!({"op":"test_monitor","control":"music-move","drag_px":width as i32}));
  assert_eq!(v.state["music"], original);
  v.change(hold.clone());
  v.change(release);
  assert_eq!(v.state["music"]["start_ms"], -430);
  assert_eq!(v.state["music"]["level"], 42);
  assert_eq!(v.state["music"]["drag"], Value::Null);
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.timeline(), video);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["music"], original);
  v.change(json!({"op":"redo"}));
  assert_eq!(v.state["music"]["start_ms"], -430);
  assert_eq!(v.state["tape_ms"], 120);
  v.change(json!({"op":"undo"}));
  v.change(json!({"op":"view","waveforms":false}));
  v.change(hold);
  assert_eq!(v.state["music"]["drag"]["hit"], Value::Null);
  assert_eq!(v.state["music"]["drag"]["target"], "cut");
  v.change(json!({"op":"test_monitor","control":"key-escape"}));
  assert_eq!(v.state["music"], original);
  assert_eq!(v.state["window_active"], false);
  assert_eq!(v.state["window_visible"], false);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "uses a hidden native project viewer"]
fn music_source_shows_the_used_range_and_realignment_keeps_the_existing_mix() {
  let (_folder, mut v, id) = cues();
  let video = v.timeline();
  let align = json!({"op":"assets","action":"set_music","asset_id":id,"reposition":true,"align_playheads":true});
  v.change(json!({"op":"assets","action":"open","layout":"dock"}));
  assert!(v.state["assets"]["a2"].is_null());
  v.reject(align.clone());
  v.change(json!({"op":"assets","action":"set_music","asset_id":id,"level":42,"start_ms":340}));
  v.change(json!({"op":"music","action":"set","solo":true,"show_hits":false}));
  let original = v.state["music"].clone();
  assert_eq!(
    v.state["assets"]["a2"],
    json!({
      "start_ms":340,"source_range_ms":{"start":0,"end":1020},"level":42,"preview":false
    })
  );
  v.change(json!({"op":"assets","action":"seek","position_ms":750}));
  let mut invalid = align.clone();
  invalid["level"] = json!(25);
  v.reject(invalid);
  v.reject(
    json!({"op":"assets","action":"set_music","asset_id":id,"reposition":true,"start_ms":1360}),
  );
  v.change(json!({"op":"test_monitor","control":"asset-align"}));
  assert_eq!(
    v.state["assets"]["a2"]["source_range_ms"],
    json!({"start":630,"end":1990})
  );
  assert_eq!(v.state["music"]["start_ms"], -630);
  assert_eq!(v.state["music"]["level"], 42);
  assert_eq!(v.state["music"]["solo"], true);
  assert_eq!(v.state["music"]["show_hits"], false);
  assert_eq!(v.state["tape_ms"], 120);
  assert_eq!(v.state["assets"]["position_ms"], 750);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["music"], original);
  let result = v.change(align);
  assert_eq!(result["start_ms"], -630);
  assert_eq!(result["level"], 42);
  v.change(json!({"op":"test_monitor","control":"asset-music"}));
  assert_eq!(v.state["music"]["start_ms"], 0);
  assert_eq!(v.state["music"]["level"], 42);
  assert_eq!(v.state["music"]["solo"], true);
  assert_eq!(v.state["music"]["show_hits"], false);
  assert_eq!(v.timeline(), video);
}

#[test]
#[ignore = "uses a hidden native project viewer and local codecs"]
fn render_status_follows_the_target_mix_through_edits_tab_changes_and_undo() {
  let (_folder, mut v, id) = cues();
  assert_eq!(v.state["render"]["status"], "idle");
  assert_eq!(v.state["render"]["is_current"], Value::Null);
  v.change(json!({"op":"assets","action":"set_music","asset_id":id,"start_ms":-70,"level":42}));
  let job = v.change(json!({
    "op":"render","action":"range","start_ms":90,"end_ms":930,"width":320,
    "output":"cue.mp4","hardware":false
  }));
  assert_eq!(job["is_current"], true);
  assert_eq!(job["changed_inputs"], json!([]));
  assert_eq!(job["kind"], "range");
  assert_eq!(job["view"], "program");
  assert_eq!(job["width"], 320);
  assert_eq!(job["height"], 180);
  assert_eq!(job["range"], json!({"start_ms":90,"end_ms":930}));
  let done = completed_render(&v, &job);
  v.change(json!({"op":"seek","tape_ms":1040}));
  assert_eq!(v.state["render"], done);
  let cursor = v.watch_cursor();
  v.change(json!({"op":"music","action":"clip","fade_in_ms":700,"fade_in_midpoint_pct":77}));
  assert_eq!(v.timeline()["timeline_id"], job["timeline_id"]);
  let changed = v.call(json!({"op":"watch","since":cursor,"timeout_ms":0}));
  assert!(
    changed["data"]["changed"]
      .as_array()
      .unwrap()
      .contains(&json!("render"))
  );
  let mut earlier = done.clone();
  earlier["is_current"] = json!(false);
  earlier["changed_inputs"] = json!(["music"]);
  assert_eq!(v.state["render"], earlier);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["render"], done);
  v.change(json!({"op":"redo"}));
  assert_eq!(v.state["render"], earlier);

  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  assert_eq!(v.state["render"], earlier);
  v.change(json!({"op":"undo","target_sequence":"first"}));
  assert_eq!(v.state["render"], done);
  v.change(
    json!({"op":"shot","action":"patch","target_sequence":"first","shot_id":"cutaway",
    "patch":{"audio":{"fade_out_ms":80}}}),
  );
  earlier["changed_inputs"] = json!(["timeline"]);
  assert_eq!(v.state["render"], earlier);
  assert_eq!(v.state["sequence_id"], "second");
  v.change(json!({"op":"music","action":"set","target_sequence":"first","level":35}));
  assert_eq!(
    v.state["render"]["changed_inputs"],
    json!(["timeline", "music"])
  );
  v.change(json!({"op":"undo","target_sequence":"first"}));
  assert_eq!(v.state["render"], earlier);
  v.change(json!({"op":"undo","target_sequence":"first"}));
  assert_eq!(v.state["render"], done);
}

#[test]
#[ignore = "uses a hidden native project viewer and local codecs"]
fn render_frame_tracks_picture_changes_and_ignores_audio() {
  let (_folder, mut v, id) = cues();
  v.change(json!({"op":"assets","action":"set_music","asset_id":id,"level":42}));
  let job = v.change(json!({
    "op":"render","action":"frame","time_ms":400,"width":160,"output":"still.png","view":"framing"
  }));
  let done = completed_render(&v, &job);
  assert_eq!(done["kind"], "frame");
  assert_eq!(done["view"], "framing");
  assert_eq!(done["range"], json!({"start_ms":400,"end_ms":401}));
  assert_eq!(done["is_current"], true);
  v.change(json!({"op":"music","action":"set","level":20}));
  v.change(json!({"op":"shot","action":"patch","shot_id":"cutaway",
    "patch":{"audio":{"balance":30}}}));
  assert_ne!(v.timeline()["timeline_id"], job["timeline_id"]);
  assert_eq!(v.state["render"], done);
  v.change(json!({"op":"speed","action":"set_curve","shot_id":"cutaway","speed":{"rate":2}}));
  assert_eq!(v.state["render"]["is_current"], false);
  assert_eq!(v.state["render"]["changed_inputs"], json!(["timeline"]));
  v.change(json!({"op":"undo"}));
  assert_eq!(v.state["render"], done);
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "checks full-song export, the export button and history in a hidden editor"]
fn original_song_export_preserves_packets_without_bypassing_a_mix() {
  let (_folder, root) = project();
  let song = root.join("media/song.m4a");
  let ffmpeg = env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
  assert!(
    Command::new(&ffmpeg)
      .args([
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=723:sample_rate=48000:duration=1.369",
        "-ac",
        "2",
        "-c:a",
        "aac"
      ])
      .arg(&song)
      .status()
      .unwrap()
      .success()
  );
  let mut v = Viewer::launch_with(&root, &["--project", "workspace/project.cutproj"]);
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  let id = v.call(json!({"op":"assets","action":"list"}))["data"]["assets"][0]["asset_id"].take();
  prepare(&mut v, &id);
  v.change(json!({"op":"assets","action":"set_music","asset_id":id,"start_ms":0,"level":100}));
  v.change(json!({"op":"music","action":"set","solo":true,"enabled":true}));
  let request = json!({"op":"render","action":"export","audio":"copy_music","width":192});
  for change in [
    json!({"op":"music","action":"set","solo":false}),
    json!({"op":"music","action":"set","enabled":false}),
    json!({"op":"music","action":"set","level":78}),
    json!({"op":"music","action":"set","start_ms":20}),
    json!({"op":"music","action":"volume","set":{"source_ms":500,"gain_percent":80}}),
    json!({"op":"music","action":"clip","out_ms":1360}),
    json!({"op":"music","action":"clip","fade_in_ms":15}),
    json!({"op":"effects","action":"patch","patch":{"mixer":{"main":{"muted":true}}}}),
    json!({"op":"effects","action":"patch","patch":{"mixer":{"main":{"gain_db":-3}}}}),
  ] {
    v.change(change);
    v.reject(request.clone());
    v.change(json!({"op":"undo"}));
  }
  v.reject(json!({"op":"render","action":"range","start_ms":0,"end_ms":1360,"audio":"copy_music"}));
  v.reject(json!({"op":"render","action":"export","audio":"other"}));
  v.change(json!({"op":"view","media_pool":false,"inspector":true,"inspector_section":"overview"}));
  let rev = v.state["edit"]["history"]["head"].clone();
  let packets = |path: &Path| {
    let data = Command::new(&ffmpeg)
      .args(["-nostdin", "-v", "error", "-i"])
      .arg(path)
      .args(["-map", "0:a:0", "-c", "copy", "-f", "data", "pipe:1"])
      .output()
      .unwrap();
    assert!(data.status.success() && !data.stdout.is_empty());
    data.stdout
  };
  let original = packets(&song);
  for (control, mode) in [("option-render-all", "copy_music"), ("render-all", "mix")] {
    v.change(json!({"op":"test_monitor","control":control}));
    let job = completed_render(&v, &v.state["render"]);
    assert_eq!(job["audio"], mode);
    assert_eq!(job["revision"], rev);
    let file = root
      .join("clips/.clip-review/renders")
      .join(job["output"].as_str().unwrap());
    assert_eq!(packets(&file) == original, mode == "copy_music");
    let row = v.call(
      json!({"op":"history","action":"outputs","sequence_id":"first","output_id":job["output_id"]}),
    )["data"]["outputs"][0]
      .clone();
    assert_eq!(row["audio"], mode);
    assert_eq!(row["file_status"], "quick_match");
    assert_eq!(v.state["edit"]["history"]["head"], rev);
    v.change(json!({"op":"view","inspector":true}));
  }
  v.change(json!({"op":"project","action":"open","sequence_id":"second"}));
  let mut parked = request;
  parked["target_sequence"] = json!("first");
  let job = v.change(parked);
  assert_eq!(completed_render(&v, &job)["audio"], "copy_music");
  assert_eq!(v.state["sequence_id"], "second");
}
