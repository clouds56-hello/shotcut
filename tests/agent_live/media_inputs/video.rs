use super::*;

fn open(root: &Path) -> Viewer {
  let mut v = Viewer::launch_with(
    root,
    &["--project", "workspace/project.cutproj", "--resume"],
  );
  v.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  v.change(json!({"op":"seek","tape_ms":120}));
  v
}

fn patch(id: &str, video: Value) -> Value {
  json!({"op":"shot","action":"patch","shot_id":id,"patch":{"video":video}})
}

fn sample(v: &Viewer, ms: u64) -> Value {
  v.call(json!({"op":"effects","action":"sample","time_ms":ms}))["data"].take()
}

#[test]
#[ignore = "uses a hidden native project viewer"]
fn video_fades_follow_output_time_history_and_inactive_sequences() {
  let (_folder, root) = project();
  let mut v = open(&root);
  let before = v.timeline();
  let original = v.state["music"].clone();
  let id = "first-shot-id";
  for bad in [
    json!({"opacity_pct":101}),
    json!({"opacity_pct":-1}),
    json!({"fade_in_ms":0.5}),
    json!({"fade_out_ms":321}),
    json!({"fade_in_ms":180,"fade_out_ms":141}),
    json!({"fade_in_ms":u64::MAX,"fade_out_ms":1}),
    json!({"opacity":0.5}),
  ] {
    v.reject(patch(id, bad));
  }
  v.reject(json!({"op":"shot","action":"patch","shot_id":id,"patch":{"speed":{"rate":2},"video":{"fade_in_ms":170}}}));
  let mut req = json!({"op":"shot","action":"fade_to_playhead","track":"v1","shot_id":id,"edge":"in",
    "if_effects":before["effects_id"], "dry_run":true});
  let plan = v.call(req.clone())["data"].take();
  assert_eq!(plan["applied"], false);
  assert_eq!(v.timeline(), before);
  req["dry_run"] = json!(false);
  assert_eq!(v.change(req.clone())["effects_id"], plan["effects_id"]);
  v.reject(req);
  v.change(patch(id, json!({"opacity_pct":80,"fade_out_ms":180})));
  let faded = v.timeline();
  assert_eq!(
    faded["shots"][0]["video"],
    json!({"fade_in_ms":120,"fade_out_ms":180,"opacity_pct":80})
  );
  assert_eq!(faded["shots"][0]["audio"], before["shots"][0]["audio"]);
  assert_eq!(faded["shots"][2], before["shots"][2]);
  assert_eq!(v.state["music"], original);
  for (t, level) in [(0, 0.), (60, 0.4), (120, 0.8), (220, 0.4), (300, 0.)] {
    assert_eq!(sample(&v, t)["first"]["video"]["opacity"], level);
  }
  v.change(json!({"op":"speed","action":"set_curve","shot_id":id,"speed":{"rate":2}}));
  let short = v.timeline();
  assert_eq!(short["shots"][0]["video"], faded["shots"][0]["video"]);
  assert_eq!(
    short["shots"][0]["video_fades"],
    json!({"start_ms":0,"end_ms":160,"fade_in_ms":64,"fade_out_ms":96})
  );
  assert_eq!(sample(&v, 32)["first"]["video"]["opacity"], 0.4);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), faded);
  v.change(json!({"op":"transition","action":"set","from":id,"to":"cutaway","kind":"dissolve","duration_ms":100}));
  v.change(patch("cutaway", json!({"fade_in_ms":200})));
  let joined = sample(&v, 270);
  assert_eq!(joined["first"]["video"]["opacity"], 0.15);
  assert_eq!(joined["second"]["video"]["opacity"], 37. / 187.);
  let edited = v.timeline();
  v.change(json!({"op":"project","action":"open","sequence_id":"second","background":true}));
  let mut request = patch(id, json!({"opacity_pct":45}));
  request["target_sequence"] = json!("second");
  v.change(request);
  assert_eq!(v.timeline(), edited);
  assert_eq!(v.state["sequence_id"], "first");
  let background = v.call(json!({"op":"timeline","target_sequence":"second"}));
  assert_eq!(background["data"]["shots"][0]["video"]["opacity_pct"], 45);
  v.change(json!({"op":"edit","action":"save","target_sequence":"first"}));
  drop(v);
  fs::remove_file(root.join("s")).unwrap();
  let v = open(&root);
  assert_eq!(v.timeline(), edited);
}

#[cfg(feature = "visual-tests")]
fn click(control: &str) -> Value {
  json!({"op":"test_monitor","control":control})
}

#[test]
#[cfg(feature = "visual-tests")]
#[ignore = "uses a hidden native project viewer"]
fn video_fades_handles_snap_cancel_and_commit_once_in_a_narrow_window() {
  let (_folder, root) = project();
  narrow_session(&root);
  let mut v = open(&root);
  v.change(json!({"op":"view","media_pool":false,"inspector":true,"inspector_width":250,"inspector_section":"video","video_height":32,"timeline_thumbnails":"none"}));
  let before = v.timeline();
  let head = v.state["edit"]["history"]["head"].as_u64().unwrap();
  let width = v.capture().width();
  let dx = (width - 132) * 120 / 1360 - 2;
  let grip = |dx, alt| json!({"op":"test_volume","shot_id":"first-shot-id","video_fade":"in","dx":dx,"alt":alt,"hold":true});
  v.change(grip(dx, false));
  let d = &v.state["effects"]["video_drag"];
  assert_eq!(d["fade"]["snapped_to_playhead"], true, "{width} {d}");
  assert_eq!(d["fade_in_ms"], 120);
  assert_eq!(v.state["effects"]["clip_video"]["fade_in_ms"], 0);
  v.reject(patch("first-shot-id", json!({"opacity_pct":50})));
  v.change(click("key-escape"));
  assert_eq!(v.timeline(), before);
  v.change(json!({"op":"view","snapping":false}));
  v.change(grip(dx, false));
  assert_eq!(
    v.state["effects"]["video_drag"]["fade"]["snapped_to_playhead"],
    false
  );
  v.change(click("key-escape"));
  v.change(json!({"op":"view","snapping":true}));
  v.change(grip(dx, true));
  assert_eq!(
    v.state["effects"]["video_drag"]["fade"]["snapped_to_playhead"],
    false
  );
  let proposed = v.state["effects"]["video_drag"]["fade_in_ms"].clone();
  assert_ne!(proposed, 120);
  v.change(json!({"op":"test_monitor","control":"video-fade-in","down":false}));
  assert_eq!(v.state["edit"]["history"]["head"], head + 1);
  assert_eq!(v.timeline()["shots"][0]["video"]["fade_in_ms"], proposed);
  v.change(json!({"op":"undo"}));
  assert_eq!(v.timeline(), before);
  v.change(click("video-fade-in-here"));
  assert_eq!(v.timeline()["shots"][0]["video"]["fade_in_ms"], 120);
  v.change(json!({"op":"test_volume","shot_id":"first-shot-id","video_fade":"in","double":true}));
  assert_eq!(v.timeline(), before);
  v.change(click("video-opacity-value"));
  v.change(click("video:101"));
  assert_eq!(v.state["view"]["video_input"]["valid"], false);
  v.change(click("key-enter"));
  assert_eq!(v.timeline(), before);
  v.change(click("key-escape"));
  v.change(json!({"op":"test_monitor","control":"video-opacity","drag_px":-50}));
  assert!(
    v.timeline()["shots"][0]["video"]["opacity_pct"]
      .as_u64()
      .unwrap()
      < 100
  );
  v.change(click("reset-video"));
  assert_eq!(v.timeline(), before);
  assert_eq!(v.state["tape_ms"], 120);
}

#[test]
#[ignore = "renders a local photo in a hidden native viewer"]
fn video_fades_on_a_still_match_the_monitor_and_exported_pixels() {
  let (_folder, root) = project();
  narrow_session(&root);
  photo(&root.join("media/title.png"), [220, 0, 0]);
  let mut v = open(&root);
  let asset =
    v.call(json!({"op":"assets","action":"list"}))["data"]["assets"][0]["asset_id"].take();
  prepare(&mut v, &asset);
  v.change(json!({"op":"assets","action":"insert_image","asset_id":asset,"before_shot_id":"first-shot-id","shot_id":"title","duration_ms":1000}));
  v.change(json!({"op":"view","media_pool":false,"inspector":true,"inspector_width":250,"inspector_section":"video"}));
  v.change(json!({"op":"seek","tape_ms":200}));
  v.change(patch("title", json!({"fade_in_ms":400,"fade_out_ms":400})));
  assert_eq!(v.state["effects"]["clip_video"]["opacity"], 0.5);
  assert!(sample(&v, 200)["first"]["audio"].is_null());
  #[cfg(feature = "visual-tests")]
  {
    let red = |v: &Viewer| {
      let frame = v.capture();
      let x = frame.width() * 285 / 820;
      let y = frame.height() * 150 / 540;
      frame.get_pixel(x, y)[0]
    };
    let normal = red(&v);
    assert!(normal.abs_diff(110) < 6, "{normal}");
    let before = v.timeline();
    for end in ["key-escape", "key-enter"] {
      v.change(click("video-opacity-value"));
      let cursor = v.watch_cursor();
      v.change(click("video:50"));
      assert_ne!(v.watch_cursor()["view"], cursor["view"]);
      let info =
        v.call(json!({"op":"effects","action":"inspect"}))["data"]["inspector"]["video"].take();
      assert_eq!(info["preview"], true);
      assert_eq!(info["opacity"], 0.25);
      assert_eq!(v.timeline(), before);
      let pending = red(&v);
      assert!(pending.abs_diff(55) < 6, "{pending}");
      v.change(click(end));
      if end == "key-enter" {
        assert_eq!(red(&v), pending);
        v.change(json!({"op":"undo"}));
      }
      assert_eq!(red(&v), normal);
      assert_eq!(v.timeline(), before);
    }
  }
  let job=v.change(json!({"op":"render","action":"range","start_ms":0,"end_ms":1000,"width":320,"output":"fade.mp4","hardware":false}));
  let done = completed_render(&v, &job);
  assert_eq!(done["is_current"], true);
  let output = Command::new(env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into()))
    .args(["-nostdin", "-v", "error", "-i"])
    .arg(root.join("clips/.clip-review/renders/fade.mp4"))
    .args([
      "-an",
      "-vf",
      "scale=in_color_matrix=bt709,format=rgb24,crop=2:2:160:90",
      "-pix_fmt",
      "rgb24",
      "-f",
      "rawvideo",
      "pipe:1",
    ])
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(output.stdout.len(), 30 * 12);
  let plateau = output.stdout[12 * 12];
  assert!(plateau.abs_diff(220) < 10, "{plateau}");
  for frame in 0..30 {
    let time = frame * 1000 / 30;
    let level = sample(&v, time as u64)["first"]["video"]["opacity"]
      .as_f64()
      .unwrap();
    let expected = (level * f64::from(plateau)).round() as u8;
    let red = output.stdout[frame * 12];
    assert!(
      red.abs_diff(expected) < 5,
      "Frame {frame} expected {expected} got {red}"
    );
    if frame == 0 || frame == 29 {
      assert!(red < 3);
    }
  }
  v.change(patch("title", json!({"opacity_pct":75})));
  assert_eq!(
    v.call(json!({"op":"render","action":"status","id":job["id"]}))["data"]["is_current"],
    false
  );
}
