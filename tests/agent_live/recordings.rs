use super::*;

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
  let viewport = &v.state["view"]["viewport"];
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
  assert!(v.state["files"]["waveform"].is_null());
}
