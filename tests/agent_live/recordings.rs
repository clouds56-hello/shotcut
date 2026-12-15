use super::*;

#[test]
#[ignore = "browses original recordings and their saved ranges in an offscreen sequence"]
fn sequence_pool_separates_placements_clips_and_whole_files() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  fs::copy(
    root.join("media/sample.mp4"),
    root.join("media/untouched.MOV"),
  )
  .unwrap();
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  let files = json!({"op":"files","action":"list","pool":true});
  let clips = json!({"op":"clips","pool":true});
  v.reject(files.clone());
  let open = json!({"op":"project","action":"open","sequence_id":"first"});
  v.change(open.clone());
  v.change(json!({"op":"seek","tape_ms":120}));
  let initial = v.timeline();
  let source = v.state["source_ms"].clone();
  assert_eq!(source, 1120);
  v.reject(files.clone());
  v.change(json!({"op":"view","media_pool":true,"library_mode":"grid","library_scope":"files"}));
  let rows = v.call(files.clone());
  assert_eq!(rows["data"]["total"], 2);
  assert_eq!(rows["data"]["files"][0]["clip_count"], 3);
  assert_eq!(rows["data"]["files"][1]["clip_count"], 0);
  assert_eq!(rows["state"]["revision"], v.state["revision"]);
  v.reject(clips.clone());
  v.reject(json!({"op":"files","action":"list","pool":true,"visible":true}));
  let page = v.call(json!({"op":"files","action":"list","pool":true,"offset":1,"limit":1}));
  assert_eq!(page["data"]["files"][0]["source_file"], "untouched.MOV");
  v.change(json!({"op":"view","library_query":"untouched"}));
  assert_eq!(v.call(files.clone())["data"]["total"], 1);
  assert_eq!(
    v.call(json!({"op":"files","action":"list"}))["data"]["total"],
    2
  );
  v.change(json!({"op":"view","library_query":"SAMPLE middle"}));
  assert_eq!(
    v.call(files.clone())["data"]["files"][0]["source_file"],
    "sample.mp4"
  );
  v.reject(json!({"op":"view","library_source_file":"unknown.mp4"}));
  v.reject(json!({"op":"view","library_source_file":"sample.mp4","library_scope":"files"}));
  v.change(json!({"op":"view","library_source_file":"untouched.MOV"}));
  assert_eq!(v.state["view"]["library_scope"], "all");
  assert_eq!(v.state["view"]["library_query"], "");
  assert_eq!(v.call(clips.clone())["data"]["total"], 0);
  v.change(json!({"op":"view","library_source_file":"sample.mp4","library_query":"middle"}));
  assert_eq!(v.call(clips.clone())["data"]["total"], 1);
  v.change(json!({"op":"view","library_scope":"in_cut"}));
  assert!(v.state["view"]["library_source_file"].is_null());
  assert_eq!(v.call(clips.clone())["data"]["total"], 2);
  assert_eq!(v.timeline(), initial);
  assert_eq!(v.state["tape_ms"], 120);
  #[cfg(feature = "visual-tests")]
  {
    let tab = |control| json!({"op":"test_monitor","control":control});
    let click = |button| json!({"op":"files","action":"test_click","button":button,"row":1});
    for mode in ["grid", "list"] {
      v.change(tab("pool-files"));
      v.change(json!({"op":"view","library_mode":mode,"library_query":"sample"}));
      v.change(click("pool_clips"));
      assert_eq!(v.state["sequence_id"], "first");
      assert_eq!(v.state["tape_ms"], 120);
      assert_eq!(v.state["view"]["library_source_file"], "sample.mp4");
      assert_eq!(v.call(clips.clone())["data"]["total"], 3);
      v.change(tab("clear-pool-recording"));
      assert!(v.state["view"]["library_source_file"].is_null());
    }
    v.change(tab("pool-files"));
    v.change(json!({"op":"view","library_query":"untouched"}));
    v.reject(click("pool_clips"));
    v.change(click("pool_recording"));
    assert_eq!(v.state["files"]["source_file"], "untouched.MOV");
    v.change(open.clone());
    v.change(json!({"op":"view","library_scope":"files","library_query":"sample"}));
    v.change(click("pool_recording"));
    assert_eq!(v.state["files"]["source_file"], "sample.mp4");
    assert_eq!(v.state["source_ms"], source);
    v.change(open);
    assert_eq!(v.state["tape_ms"], 120);
    assert_eq!(v.timeline(), initial);
  }
  drop(v);
  for (file, bytes) in originals {
    assert_eq!(fs::read(file).unwrap(), bytes);
  }
}

fn read_waveform(v: &Viewer, columns: usize) -> Value {
  let deadline = Instant::now() + Duration::from_secs(8);
  loop {
    let mut reply = v.call(json!({"op":"files","action":"waveform","columns":columns}));
    assert_eq!(reply["state"]["revision"], v.state["revision"]);
    assert_eq!(reply["state"]["source_ms"], v.state["source_ms"]);
    let data = reply["data"].take();
    if data["status"] != "reading" {
      return data;
    }
    assert!(data.get("peak").is_none());
    assert!(Instant::now() < deadline, "Waveform did not finish: {data}");
    thread::sleep(Duration::from_millis(30));
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn waveform_tracks_source_time_through_zoom_silence_and_file_switches() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  fixtures(&root);
  let path = root.join("media/pulse.mov");
  // The first pulse crosses the 8192 ms reader boundary. The second
  // has the opposite sign. PCM makes the exact timing deterministic.
  let ffmpeg = env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
  assert!(
    Command::new(ffmpeg)
      .args([
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=s=160x90:r=25:d=20",
        "-f",
        "lavfi",
        "-i",
        "aevalsrc='0.5*between(t,8.180,8.209)-0.75*between(t,13.110,13.139)':s=48000:d=20",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-c:a",
        "pcm_s16le",
      ])
      .arg(&path)
      .status()
      .unwrap()
      .success()
  );
  let mut v = Viewer::launch(&root);
  let read = json!({"op":"files","action":"waveform"});
  v.reject(read.clone());
  let open = json!({"op":"files","action":"open","source_file":"pulse.mov","source_ms":8400});
  v.change(open.clone());
  v.change(json!({"op":"view","waveforms":true}));
  v.reject(json!({"op":"files","action":"waveform","columns":513}));
  v.reject(json!({"op":"files","action":"waveform","columns":0}));
  let data = read_waveform(&v, 200);
  assert_eq!(data["status"], "ready");
  assert_eq!(data["start_ms"], 0);
  assert_eq!(data["end_ms"], 20000);
  assert_eq!(data["ready_ms"], 20000);
  let peaks = data["peak"].as_array().unwrap();
  assert_eq!(peaks.len(), 200);
  let nonzero: Vec<_> = peaks
    .iter()
    .enumerate()
    .filter_map(|(i, p)| (p != 0).then_some(i))
    .collect();
  assert_eq!(nonzero, [81, 82, 131]);
  assert_eq!(peaks[81], 16384);
  assert_eq!(peaks[82], 16384);
  assert_eq!(peaks[131], 24576);
  assert!(data["rms"][131].as_u64().unwrap() < 24576);
  v.change(json!({"op":"view","zoom":"frames","waveform_scale":"quadruple"}));
  let detail = read_waveform(&v, 100);
  let viewport = v.state["view"]["viewport"].clone();
  assert_eq!(detail["start_ms"], viewport["start"]);
  assert_eq!(detail["end_ms"], viewport["end"]);
  let start = detail["start_ms"].as_u64().unwrap();
  assert_eq!(detail["peak"][((8180 - start) / 10) as usize], 16384);
  assert_eq!(detail["peak"][((8200 - start) / 10) as usize], 16384);
  assert_eq!(detail["peak"][((8210 - start) / 10) as usize], 0);
  v.change(json!({"op":"view","waveforms":false}));
  assert_eq!(v.state["files"]["waveform"]["status"], "hidden");
  v.reject(read);
  v.change(json!({"op":"view","waveforms":true,"waveform_scale":"normal"}));
  assert_eq!(read_waveform(&v, 100), detail);
  // Reading another interval must leave the saved frame and source marks
  // alone. The second pulse is now centered in a different time window.
  v.change(json!({"op":"marks","action":"set","start_ms":8160,"end_ms":8240}));
  let cursor = v.watch_cursor();
  v.change(json!({"op":"view","viewport_start_ms":12600,"viewport_span_ms":1000}));
  assert_eq!(v.state["source_ms"], 8400);
  assert_eq!(v.state["range"], json!(8160..8240));
  assert_ne!(cursor["view"], v.watch_cursor()["view"]);
  assert_eq!(v.state["view"]["viewport"], json!(12600..13600));
  let later = read_waveform(&v, 100);
  assert_eq!(later["start_ms"], 12600);
  assert_eq!(later["peak"][51], 24576);
  v.reject(json!({"op":"view","viewport_start_ms":20000,"waveforms":false}));
  v.reject(json!({"op":"view","viewport_start_ms":12000,"zoom":"in"}));
  v.reject(json!({"op":"view","viewport_start_ms":12000,"viewport_span_ms":0}));
  v.change(json!({"op":"view","viewport_start_ms":19999}));
  assert_eq!(v.state["view"]["viewport"], json!(19000..20000));
  v.change(json!({"op":"view","zoom":"center"}));
  assert_eq!(v.state["view"]["viewport"], viewport);
  v.change(json!({"op":"seek","source_ms":11200}));
  v.change(json!({"op":"view","zoom":"frames"}));
  let quiet = read_waveform(&v, 16);
  assert_eq!(quiet["status"], "silent");
  assert_eq!(quiet["peak"], json!(vec![0; 16]));
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4"}));
  let absent = read_waveform(&v, 16);
  assert_eq!(absent["status"], "absent");
  assert!(absent.get("peak").is_none());
  v.change(open);
  assert_eq!(read_waveform(&v, 200), data);
  v.change(json!({"op":"files","action":"clips"}));
  v.reject(json!({"op":"view","viewport_start_ms":0}));
  assert!(v.state["files"]["waveform"].is_null());
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn moving_one_source_edge_preserves_the_other_and_shows_the_included_frame() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = fixtures(&root);
  let mut v = Viewer::launch(&root);
  let adjust = |edge: &str, source_ms: u64| json!({"op":"marks","action":"adjust","edge":edge,"source_ms":source_ms});
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":800}));
  v.reject(adjust("in", 457));
  v.change(json!({"op":"marks","action":"set","start_ms":400,"end_ms":1600}));
  v.change(json!({"op":"files","action":"filter","scope":"marked"}));
  v.reject(adjust("out", 3000));
  v.reject(adjust("left", 100));
  v.change(adjust("in", 457));
  assert_eq!(v.state["range"], json!(440..1600));
  assert_eq!(v.state["source_ms"], 440);
  v.change(adjust("out", 1221));
  assert_eq!(v.state["range"], json!(440..1240));
  assert_eq!(v.state["source_ms"], 1200);
  v.change(adjust("in", 2000));
  assert_eq!(v.state["range"], json!(1200..1240));
  v.change(adjust("out", 0));
  assert_eq!(v.state["range"], json!(1200..1240));
  assert_eq!(v.state["files"]["visible_count"], 1);
  v.change(json!({"op":"files","action":"clips","clip_id":"middle"}));
  assert!(v.state["range"].is_null());
  v.change(json!({"op":"marks","action":"in"}));
  v.reject(adjust("out", 2000));
  v.change(adjust("out", 1655));
  assert_eq!(v.state["range"], json!(1200..1680));
  assert_eq!(v.state["source_ms"], 1640);
  v.change(json!({"op":"files","action":"match"}));
  assert_eq!(v.state["range"], json!(1200..1240));
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "dispatches a drag inside a hidden GPUI scene"]
fn drag_handles_in_zoomed_files_and_clips_cancel_without_rounding_existing_marks() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  fixtures(&root);
  let mut v = Viewer::launch(&root);
  let drag = |edge: &str, delta_px: i32, cancel: bool| json!({"op":"marks","action":"test_drag","edge":edge,"delta_px":delta_px,"cancel":cancel});
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":1480}));
  v.change(json!({"op":"view","zoom":"frames"}));
  let viewport = v.state["view"]["viewport"].clone();
  v.change(json!({"op":"marks","action":"set","start_ms":1207,"end_ms":1741}));
  v.change(drag("out", -120, true));
  assert!(v.state["mark_drag"].is_null());
  assert_eq!(v.state["range"], json!(1207..1741));
  assert_eq!(v.state["source_ms"], 1480);
  assert_eq!(v.state["view"]["viewport"], viewport);
  v.change(drag("in", 100, false));
  assert!(v.state["mark_drag"].is_null());
  let start = v.state["range"]["start"].as_u64().unwrap();
  assert!(start > 1207 && start < 1510, "{start}");
  assert_eq!(start % 40, 0);
  assert_eq!(v.state["source_ms"], start);
  assert_eq!(v.state["range"]["end"], 1741);
  v.change(drag("out", -2000, false));
  assert_eq!(v.state["range"], json!(start..start + 40));
  v.change(json!({"op":"files","action":"clips","clip_id":"middle"}));
  v.change(json!({"op":"marks","action":"set","start_ms":1000,"end_ms":2000}));
  v.change(drag("out", -140, false));
  assert!(v.state["mark_drag"].is_null());
  let end = v.state["range"]["end"].as_u64().unwrap();
  assert!(end < 2000 && end > 1400, "{end}");
  assert_eq!(v.state["source_ms"], end - 40);
  assert_eq!(v.state["range"]["start"], 1000);
  v.change(drag("in", 2000, false));
  assert_eq!(v.state["range"], json!(end - 40..end));
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "dispatches scroll and pinch events inside a hidden GPUI scene"]
fn source_ruler_gestures_zoom_around_the_pointer_and_pan_without_seeking() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  fixtures(&root);
  let mut v = Viewer::launch(&root);
  let pinch = json!({"op":"files","action":"test_ruler","anchor":0.25,"pinch":1.0});
  let wheel = |px: i32, alt: bool| json!({"op":"files","action":"test_ruler","anchor":0.25,"pixels":px,"alt":alt});
  v.reject(pinch.clone());
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":2680}));
  v.change(json!({"op":"marks","action":"set","start_ms":2440,"end_ms":2880}));
  v.reject(json!({"op":"files","action":"test_ruler","anchor":1.1,"pinch":0.1}));
  // A keyboard command immediately before pinching must not require a mouse move.
  v.change(json!({"op":"test_monitor","control":"key-enter"}));
  v.change(json!({"op":"test_monitor","control":"key-escape"}));
  v.change(pinch);
  assert_eq!(v.state["view"]["viewport"], json!(375..1875));
  assert_eq!(v.state["source_ms"], 2680);
  v.change(wheel(-120, true));
  assert_eq!(v.state["view"]["viewport"], json!(0..3000));
  v.change(wheel(120, true));
  assert_eq!(v.state["view"]["viewport"], json!(375..1875));
  assert_eq!(v.state["view"]["viewport_span_ms"], 1500);
  v.change(wheel(-100, false));
  let next = v.state["view"]["viewport"]["start"].as_u64().unwrap();
  assert!((376..850).contains(&next));
  v.change(wheel(100, false));
  assert_eq!(v.state["view"]["viewport"], json!(375..1875));
  assert_eq!(v.state["range"], json!(2440..2880));
  assert_eq!(v.state["source_ms"], 2680);
  v.change(json!({"op":"transport","action":"step_forward"}));
  assert_eq!(v.state["source_ms"], 2720);
  assert_eq!(v.state["view"]["viewport"], json!(1500..3000));
}
