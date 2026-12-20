#![cfg(target_os = "macos")]

use serde_json::{Value, json};
use std::{
  env, fs,
  os::unix::fs::PermissionsExt,
  path::{Path, PathBuf},
  process::{Child, Command},
  thread,
  time::{Duration, Instant},
};

const APP: &str = env!("CARGO_BIN_EXE_clip-review");

fn fixtures(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
  let clips = root.join("clips");
  let media = root.join("media");
  fs::create_dir(&clips).unwrap();
  fs::create_dir(&media).unwrap();
  // Silent, all-intra video with exact 40 ms frame boundaries.
  let ffmpeg = env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
  let status = Command::new(ffmpeg)
    .args([
      "-nostdin",
      "-v",
      "error",
      "-f",
      "lavfi",
      "-i",
      "testsrc2=s=160x90:r=25:d=3",
    ])
    .args(["-an", "-c:v", "libx264", "-preset", "ultrafast", "-g", "1"])
    .arg(media.join("sample.mp4"))
    .status()
    .expect("Set CLIP_REVIEW_FFMPEG to an ffmpeg executable with libx264");
  assert!(status.success(), "Could not generate the test video");

  ["intro", "middle", "outro"]
    .into_iter()
    .enumerate()
    .map(|(i, id)| {
      let path = clips.join(format!("{id}.json"));
      let bytes = serde_json::to_vec(&json!({
        "schema_version":1, "source_collection":"synthetic", "source_file":"sample.mp4",
        "segment_id":id, "start_ms":i*1000, "end_ms":(i+1)*1000,
        "description":"Test pattern", "image_quality":{"score":4,"reason":"Clear"},
        "used_in": if i == 0 { vec!["past_edit"] } else { Vec::new() }
      }))
      .unwrap();
      fs::write(&path, &bytes).unwrap();
      (path, bytes)
    })
    .collect()
}

struct Viewer {
  child: Child,
  socket: PathBuf,
  state: Value,
}

impl Drop for Viewer {
  fn drop(&mut self) {
    let _ = self.child.kill();
    let _ = self.child.wait();
  }
}

impl Viewer {
  fn launch(root: &Path) -> Self {
    Self::launch_with(root, &["--clips-dir", "clips", "--source-dir", "media"])
  }

  fn launch_with(root: &Path, args: &[&str]) -> Self {
    let mut viewer = Self::connect(root, args);
    viewer.wait_for(0);
    viewer
  }

  // Some startup checks expect a recovery notice instead of a clean load.
  fn connect(root: &Path, args: &[&str]) -> Self {
    let socket = root.join("s");
    let child = Command::new(APP)
      .current_dir(root)
      .args(args)
      .arg("--offscreen")
      .arg("--agent-socket")
      .arg(&socket)
      .spawn()
      .unwrap();
    let mut viewer = Self {
      child,
      socket,
      state: Value::Null,
    };
    let deadline = Instant::now() + Duration::from_secs(15);
    while !viewer
      .socket
      .metadata()
      .is_ok_and(|m| m.permissions().mode() & 0o777 == 0o600)
    {
      assert!(
        viewer.child.try_wait().unwrap().is_none(),
        "Viewer exited during launch"
      );
      assert!(Instant::now() < deadline, "Viewer socket did not appear");
      thread::sleep(Duration::from_millis(25));
    }
    let initial = viewer.call(json!({"op":"state"}));
    assert_eq!(initial["state"]["revision"], 0);
    viewer
  }

  fn request(socket: &Path, command: &Value) -> Value {
    let output = Command::new(APP)
      .args(["agent", "--socket"])
      .arg(socket)
      .arg(command.to_string())
      .output()
      .unwrap();
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
      panic!(
        "{command} returned invalid JSON ({error}): {}",
        String::from_utf8_lossy(&output.stderr)
      )
    });
    assert_eq!(reply["ok"], output.status.success(), "{command}: {reply}");
    if let Some(state) = reply.get("state") {
      assert_eq!(state["offscreen"], true, "{command}");
      assert_eq!(state["window_visible"], false, "{command}");
      assert_eq!(state["window_active"], false, "{command}");
    }
    reply
  }

  fn call(&self, command: Value) -> Value {
    let reply = Self::request(&self.socket, &command);
    assert_eq!(reply["ok"], true, "{command}: {reply}");
    reply
  }

  fn timeline(&self) -> Value {
    self.call(json!({"op":"timeline"}))["data"].take()
  }

  #[cfg(feature = "visual-tests")]
  fn capture(&self) -> image::RgbImage {
    let reply = self.call(json!({"op":"window_frame"}));
    let path = self
      .socket
      .parent()
      .unwrap()
      .join("clips/.clip-review/ui-checks")
      .join(reply["data"]["file"].as_str().unwrap());
    image::open(path).unwrap().into_rgb8()
  }

  fn watch_cursor(&self) -> Value {
    let reply = self.call(json!({"op":"watch"}));
    assert_eq!(reply["state"]["revision"], self.state["revision"]);
    let cursor = &reply["data"]["cursor"];
    let changed = reply["data"]["changed"].as_array().unwrap();
    let domains = [
      "effects",
      "render",
      "timeline",
      "notes",
      "edit",
      "cut",
      "decisions",
      "view",
      "playback",
      "music",
    ];
    assert_eq!(cursor.as_object().unwrap().len(), domains.len());
    assert_eq!(changed.len(), domains.len());
    for domain in domains {
      assert!(!cursor[domain].is_null(), "{reply}");
      assert!(changed.contains(&json!(domain)), "{reply}");
    }
    assert_eq!(cursor["timeline"], self.timeline()["timeline_id"]);
    cursor.clone()
  }

  fn wait_for(&mut self, revision: u64) {
    // The viewer bounds each wait. Only retry this read, never the mutation.
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
      let reply = Self::request(&self.socket, &json!({"op":"wait"}));
      if reply["ok"] == false && reply["state"]["settled"] == false && Instant::now() < deadline {
        continue;
      }
      assert_eq!(reply["ok"], true, "wait: {reply}");
      self.state = reply["state"].clone();
      assert_eq!(self.state["settled"], true, "{reply}");
      assert_eq!(self.state["handoff_pending"], false, "{reply}");
      assert_eq!(self.state["revision"], revision, "{reply}");
      assert_eq!(self.state["rendered_revision"], revision, "{reply}");
      assert_eq!(self.state["media"], "ready", "{reply}");
      assert_eq!(self.state["playing"], false, "{reply}");
      assert_eq!(self.state["flag_error"], false, "{reply}");
      assert!(self.state["edit"]["error"].is_null(), "{reply}");
      assert!(self.state["notes"]["error"].is_null(), "{reply}");
      break;
    }
  }

  fn change(&mut self, command: Value) -> Value {
    let revision = self.state["revision"].as_u64().unwrap() + 1;
    let mut reply = self.call(command);
    assert_eq!(reply["state"]["revision"], revision, "{reply}");
    self.wait_for(revision);
    reply["data"].take()
  }

  fn reject(&self, command: Value) {
    let reply = Self::request(&self.socket, &command);
    assert_eq!(reply["ok"], false, "{command}: {reply}");
    assert!(reply["error"].is_string());
    assert_eq!(reply["state"]["revision"], self.state["revision"]);
    assert_eq!(reply["state"]["edit"], self.state["edit"]);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn source_files_and_clips_have_independent_selections_and_playback_ranges() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = fixtures(&root);
  let media = root.join("media");
  fs::copy(media.join("sample.mp4"), media.join("unclipped.MOV")).unwrap();
  fs::write(media.join("sample.LRF"), b"camera proxy").unwrap();
  let mut viewer = Viewer::launch(&root);
  let list = viewer.call(json!({"op":"files","action":"list"}));
  assert_eq!(list["data"]["total"], 2);
  assert_eq!(
    list["data"]["files"][0]["clips"][1],
    json!({"clip_id":"middle","start_ms":1000,"end_ms":2000})
  );
  assert_eq!(list["data"]["files"][1]["clip_count"], 0);
  assert_eq!(viewer.state["files"]["unclipped_count"], 1);
  // A folder can report saved usage labels but has no working timelines.
  assert_eq!(list["data"]["files"][0]["used"], true);
  assert_eq!(list["data"]["files"][1]["used"], false);
  assert!(list["data"]["files"][0]["shot_count"].is_null());
  viewer.change(json!({"op":"files","action":"filter","usage":"used"}));
  assert_eq!(viewer.state["files"]["visible_count"], 1);
  assert_eq!(
    viewer.state["files"]["usage_counts"],
    json!({"all":2,"used":1,"unused":1})
  );
  viewer.change(json!({"op":"files","action":"filter","usage":"all"}));
  viewer.reject(json!({"op":"files","action":"open","source_file":"../media/sample.mp4"}));
  viewer.change(json!({"op":"seek","segment_id":"middle","source_ms":1200}));
  viewer.change(json!({"op":"files","action":"match"}));
  assert_eq!(viewer.state["files"]["source_file"], "sample.mp4");
  assert_eq!(viewer.state["files"]["dimensions"], json!([160, 90]));
  assert_eq!(viewer.state["files"]["end_ms"], 3000);
  assert_eq!(viewer.state["duration_ms"], 3000);
  assert_eq!(viewer.state["source_ms"], 1200);
  assert!(viewer.state["clip_id"].is_null());
  viewer.reject(json!({"op":"seek","tape_ms":200}));
  viewer.reject(json!({"op":"seek","source_ms":3100}));
  viewer.reject(json!({"op":"flag","segment_id":"middle","decision":"pick"}));
  viewer.change(json!({"op":"seek","source_ms":2640}));
  viewer.change(json!({"op":"transport","action":"step_forward"}));
  assert_eq!(viewer.state["source_ms"], 2680);
  viewer.change(json!({"op":"files","action":"filter","query":"CLIP","unclipped":true}));
  let visible = viewer.call(json!({"op":"files","action":"list","visible":true}));
  assert_eq!(visible["data"]["total"], 1);
  assert_eq!(visible["data"]["files"][0]["source_file"], "unclipped.MOV");
  viewer
    .change(json!({"op":"files","action":"open","source_file":"unclipped.MOV","source_ms":600}));
  assert_eq!(viewer.state["files"]["clip_count"], 0);
  assert_eq!(viewer.state["source_ms"], 600);
  viewer.reject(json!({"op":"files","action":"clips","clip_id":"middle"}));
  fs::copy(media.join("sample.mp4"), media.join("added.mp4")).unwrap();
  viewer.change(json!({"op":"files","action":"refresh"}));
  assert_eq!(viewer.state["files"]["count"], 3);
  assert_eq!(viewer.state["files"]["unclipped_count"], 2);
  assert_eq!(viewer.state["files"]["source_file"], "unclipped.MOV");
  assert_eq!(viewer.state["source_ms"], 600);
  viewer.change(json!({"op":"files","action":"clips"}));
  assert_eq!(viewer.state["clip_id"], "middle");
  assert_eq!(viewer.state["source_ms"], 1200);
  assert_eq!(viewer.state["view"]["query"], "");
  viewer.change(json!({"op":"files","action":"open"}));
  assert_eq!(viewer.state["files"]["source_file"], "unclipped.MOV");
  assert_eq!(viewer.state["source_ms"], 600);
  viewer.change(json!({"op":"files","action":"open","source_file":"sample.mp4","source_ms":2640}));
  assert_eq!(viewer.state["files"]["visible_count"], 3);
  viewer.change(json!({"op":"files","action":"clips","clip_id":"outro"}));
  assert_eq!(viewer.state["clip_id"], "outro");
  assert_eq!(viewer.state["source_ms"], 2640);
  viewer.change(json!({"op":"files","action":"match"}));
  viewer.change(json!({"op":"files","action":"clips","clip_id":"intro"}));
  assert_eq!(viewer.state["source_ms"], 0);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes)
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn file_previews_preserve_the_loaded_recording_playhead_and_marks() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = fixtures(&root);
  let media = root.join("media");
  fs::copy(media.join("sample.mp4"), media.join("take.mp4")).unwrap();
  let mut v = Viewer::launch(&root);
  let grid =
    json!({"op":"view","media_pool":true,"media_pool_width":302,"file_mode":"grid","skim":true});
  let preview = json!({"op":"files","action":"skim","source_file":"take.mp4","source_ms":2440});
  let close = json!({"op":"files","action":"skim"});
  v.reject(grid.clone());
  v.reject(preview.clone());
  v.change(json!({"op":"files","action":"match"}));
  v.reject(json!({"op":"files","action":"skim","source_file":"../take.mp4","source_ms":0}));
  v.reject(json!({"op":"files","action":"skim","source_file":"take.mp4"}));
  v.reject(json!({"op":"files","action":"skim","source_ms":0}));
  v.change(grid.clone());
  assert_eq!(v.state["view"]["file_mode"], "grid");
  assert_eq!(v.state["view"]["file_columns"], 2);
  v.change(json!({"op":"view","inspector":false,"media_pool_width":460}));
  assert_eq!(v.state["view"]["file_columns"], 3);
  v.change(json!({"op":"marks","action":"set","start_ms":200,"end_ms":800}));
  let before = v.state.clone();
  let reference = v.call(json!({"op":"reference"}))["data"].clone();
  let cursor = v.call(json!({"op":"watch"}))["data"]["cursor"].clone();
  v.change(preview.clone());
  assert_eq!(
    v.state["files"]["skim"],
    json!({"source_file":"take.mp4","source_ms":2440,"requested_ms":2440,
    "ready":true,"pinned":true,"pending":false,"error":false})
  );
  assert_eq!(v.state["files"]["source_file"], "sample.mp4");
  assert_eq!(v.state["source_ms"], before["source_ms"]);
  assert_eq!(v.state["range"], before["range"]);
  assert_eq!(v.call(json!({"op":"reference"}))["data"], reference);
  let changes = v.call(json!({"op":"watch","since":cursor}));
  assert!(
    changes["data"]["changed"]
      .as_array()
      .unwrap()
      .contains(&json!("playback"))
  );
  let list = v.call(json!({"op":"files","action":"list"}));
  let item = &list["data"]["files"][1];
  assert_eq!(item["duration_ms"], 3000);
  assert_eq!(item["dimensions"], json!([160, 90]));
  assert_eq!(item["clip_count"], 0);
  assert!(item["range"].is_null());
  v.change(close);
  assert!(v.state["files"]["skim"].is_null());
  v.change(preview.clone());
  v.change(json!({"op":"view","skim":false}));
  assert!(v.state["files"]["skim"].is_null());
  v.reject(preview.clone());
  v.change(grid);
  v.change(preview.clone());
  v.change(json!({"op":"seek","source_ms":400}));
  assert!(v.state["files"]["skim"].is_null());
  v.change(preview.clone());
  v.change(json!({"op":"files","action":"open","source_file":"take.mp4","source_ms":2440}));
  assert_eq!(v.state["source_ms"], 2440);
  assert_eq!(v.state["files"]["source_file"], "take.mp4");
  assert!(v.state["files"]["skim"].is_null());
  assert!(v.state["range"].is_null());
  v.change(preview);
  v.change(json!({"op":"files","action":"clips"}));
  assert!(v.state["files"]["skim"].is_null());
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn marked_recordings_follow_live_range_changes_without_creating_clips() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = fixtures(&root);
  let media = root.join("media");
  fs::copy(media.join("sample.mp4"), media.join("take.mp4")).unwrap();
  let mut v = Viewer::launch(&root);
  let filter = |scope: &str| json!({"op":"files","action":"filter","scope":scope});
  let list = json!({"op":"files","action":"list","visible":true});
  let mark =
    |start_ms: u64| json!({"op":"marks","action":"set","start_ms":start_ms,"end_ms":start_ms+440});
  let take = json!({"op":"files","action":"open","source_file":"take.mp4"});
  v.change(take.clone());
  v.change(filter("marked"));
  assert_eq!(v.state["files"]["scope"], "marked");
  assert_eq!(v.state["view"]["file_scope"], "marked");
  assert_eq!(v.call(list.clone())["data"]["total"], 0);
  v.reject(json!({"op":"files","action":"filter","scope":"all","unclipped":true,"query":"take"}));
  assert_eq!(v.call(json!({"op":"state"}))["state"]["files"]["query"], "");
  v.change(mark(760));
  v.change(mark(840));
  let result = v.call(list.clone());
  assert_eq!(result["data"]["total"], 1);
  let file = &result["data"]["files"][0];
  assert_eq!(file["source_file"], "take.mp4");
  assert_eq!(file["range"], json!({"start":840,"end":1280}));
  assert_eq!(file["clip_count"], 0);
  v.change(take.clone());
  assert_eq!(v.state["source_ms"], 840);
  assert_eq!(v.state["duration_ms"], 3000);
  v.change(json!({"op":"seek","source_ms":2400}));
  v.change(json!({"op":"marks","action":"clear"}));
  assert_eq!(v.state["files"]["visible_count"], 0);
  assert_eq!(v.state["source_ms"], 2400);
  assert_eq!(v.state["view"]["file_marked_count"], 0);
  v.change(mark(240));
  v.change(json!({"op":"files","action":"open","source_file":"sample.mp4"}));
  assert_eq!(v.state["files"]["scope"], "all");
  v.change(mark(120));
  v.change(filter("marked"));
  assert_eq!(v.state["files"]["visible_count"], 2);
  v.change(json!({"op":"transport","action":"next"}));
  assert_eq!(v.state["source_ms"], 240);
  v.change(json!({"op":"files","action":"filter","query":"SAMPLE"}));
  assert_eq!(v.call(list.clone())["data"]["total"], 1);
  assert_eq!(v.state["files"]["source_file"], "take.mp4");
  v.change(json!({"op":"files","action":"filter","query":"","unclipped":true}));
  assert_eq!(v.state["files"]["scope"], "unclipped");
  v.change(take);
  assert_eq!(v.state["source_ms"], 0);
  assert_eq!(v.state["range"], json!({"start":240,"end":680}));
  assert_eq!(v.call(list)["data"]["files"][0]["clip_count"], 0);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn file_marks_include_the_last_sample_and_stay_with_their_recording() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = fixtures(&root);
  let media = root.join("media");
  fs::copy(media.join("sample.mp4"), media.join("take.mp4")).unwrap();
  let mut v = Viewer::launch(&root);
  let mark = |action: &str| json!({"op":"marks","action":action});
  let seek = |t: u64| json!({"op":"seek","source_ms":t});
  let open = |name: &str| json!({"op":"files","action":"open","source_file":name});
  v.change(json!({"op":"seek","clip_id":"intro","source_ms":200}));
  v.change(json!({"op":"marks","action":"set","start_ms":200,"end_ms":280}));
  v.change(open("take.mp4"));
  assert!(v.state["range"].is_null());
  v.reject(mark("go_in"));
  v.reject(mark("previous"));
  v.reject(json!({"op":"marks","action":"set","start_ms":120,"end_ms":3001}));
  v.change(seek(161));
  v.change(mark("in"));
  assert_eq!(v.state["range"], json!({"start":160,"end":3000}));
  v.change(seek(2542));
  v.change(mark("out"));
  let marked = json!({"start":160,"end":2560});
  assert_eq!(v.state["range"], marked);
  v.change(mark("go_in"));
  assert_eq!(v.state["source_ms"], 160);
  v.change(mark("go_out"));
  assert_eq!(v.state["source_ms"], 2520);
  v.change(json!({"op":"transport","action":"step_forward"}));
  assert_eq!(v.state["source_ms"], 2560);
  let reference = v.call(json!({"op":"reference"}));
  assert_eq!(
    reference["data"],
    json!({"source_file":"take.mp4","start_ms":160,"end_ms":2560})
  );
  v.change(open("sample.mp4"));
  assert!(v.state["range"].is_null());
  v.change(json!({"op":"marks","action":"set","start_ms":888,"end_ms":1400}));
  let list = v.call(json!({"op":"files","action":"list"}));
  assert_eq!(
    list["data"]["files"][0]["range"],
    json!({"start":888,"end":1400})
  );
  assert_eq!(list["data"]["files"][1]["range"], marked);
  assert_eq!(v.state["files"]["marked_count"], 2);
  v.change(json!({"op":"files","action":"clips"}));
  assert_eq!(v.state["range"], json!({"start":200,"end":280}));
  v.change(mark("go_out"));
  assert_eq!(v.state["source_ms"], 240);
  v.change(mark("go_in"));
  assert_eq!(v.state["source_ms"], 200);
  v.change(json!({"op":"files","action":"match"}));
  assert_eq!(v.state["range"], json!({"start":888,"end":1400}));
  let zoom = |mode: &str| json!({"op":"view","zoom":mode});
  v.change(zoom("clip"));
  assert_eq!(v.state["source_ms"], 200);
  assert_eq!(v.state["view"]["viewport_span_ms"], 1000);
  assert_eq!(v.state["view"]["viewport"], json!({"start":644,"end":1644}));
  v.change(mark("go_in"));
  assert_eq!(v.state["source_ms"], 888);
  v.change(seek(2600));
  assert_eq!(
    v.state["view"]["viewport"],
    json!({"start":2000,"end":3000})
  );
  v.change(json!({"op":"view","viewport_span_ms":1600}));
  assert_eq!(v.state["view"]["viewport_span_ms"], 1600);
  v.change(zoom("fit"));
  assert_eq!(v.state["view"]["viewport"], json!({"start":0,"end":3000}));
  assert_eq!(v.state["source_ms"], 2600);
  v.change(mark("clear"));
  v.change(zoom("clip"));
  assert_eq!(
    v.state["view"]["viewport"],
    json!({"start":1750,"end":3000})
  );
  v.change(zoom("out"));
  assert_eq!(v.state["view"]["viewport_span_ms"], 2500);
  v.change(zoom("in"));
  assert_eq!(v.state["view"]["viewport_span_ms"], 1250);
  v.change(zoom("frames"));
  assert_eq!(v.state["view"]["viewport_span_ms"], 1000);
  fs::copy(media.join("sample.mp4"), media.join("another.mp4")).unwrap();
  v.change(json!({"op":"files","action":"refresh"}));
  v.change(open("take.mp4"));
  assert_eq!(v.state["range"], marked);
  assert_eq!(v.state["view"]["viewport_span_ms"], 3000);
  assert_eq!(v.state["files"]["marked_count"], 1);
  v.change(open("sample.mp4"));
  fs::rename(media.join("take.mp4"), media.join("new.mp4")).unwrap();
  v.change(json!({"op":"files","action":"refresh"}));
  assert_eq!(v.state["files"]["marked_count"], 0);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes)
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn a_card_can_be_reviewed_before_any_clip_is_written() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  fixtures(&root);
  fs::create_dir(root.join("empty")).unwrap();
  let mut viewer = Viewer::launch_with(&root, &["--clips-dir", "empty", "--source-dir", "media"]);
  assert_eq!(viewer.state["clip_count"], 0);
  assert_eq!(viewer.state["files"]["active"], true);
  assert_eq!(viewer.state["files"]["source_file"], "sample.mp4");
  assert_eq!(viewer.state["files"]["unclipped_count"], 1);
  viewer.change(json!({"op":"seek","source_ms":1440}));
  assert_eq!(viewer.state["source_ms"], 1440);
  assert_eq!(viewer.call(json!({"op":"clips"}))["data"]["total"], 0);
  assert!(fs::read_dir(root.join("empty")).unwrap().all(|e| {
    e.unwrap()
      .path()
      .extension()
      .is_none_or(|ext| ext != "json")
  }));
}

#[test]
fn offscreen_requires_a_control_socket() {
  let output = Command::new(APP).arg("--offscreen").output().unwrap();
  assert!(!output.status.success());
  assert!(String::from_utf8_lossy(&output.stderr).contains("requires --agent-socket"));
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "renders a local offscreen Metal scene"]
fn offscreen_renders_without_activation_or_writing_a_session() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  fixtures(&root);
  let mut viewer = Viewer::launch_with(
    &root,
    &["--clips-dir", "clips", "--source-dir", "media", "--resume"],
  );
  let capture = |v: &Viewer| {
    let result = v.call(json!({"op":"window_frame"}));
    let info = &result["data"];
    let file = root
      .join("clips/.clip-review/ui-checks")
      .join(info["file"].as_str().unwrap());
    let image = image::open(file).unwrap().into_rgba8();
    assert_eq!(info["width"], image.width());
    assert_eq!(info["height"], image.height());
    assert_eq!(info["previews_pending"], false);
    assert!(image.width() >= 820 && image.height() >= 540);
    image
  };
  viewer.change(json!({"op":"effects","action":"view","view":"framing"}));
  let partial = viewer.call(json!({"op":"window_frame","wait_previews":false}));
  assert!(partial["data"]["previews_pending"].is_boolean());
  let fit = capture(&viewer);
  assert_eq!(partial["data"]["width"], fit.width());
  viewer.change(json!({"op":"view","viewer_zoom":3.}));
  let detail = capture(&viewer);
  assert_eq!(fit.dimensions(), detail.dimensions());
  let center = |image: &image::RgbaImage| {
    image::imageops::crop_imm(
      image,
      image.width() / 2 - 60,
      image.height() / 3 - 50,
      120,
      100,
    )
    .to_image()
  };
  assert_ne!(
    center(&fit),
    center(&detail),
    "A rendered wait must update the hidden picture"
  );
  viewer.change(json!({"op":"files","action":"match"}));
  viewer.change(json!({"op":"view","viewer_zoom":1.0,"media_pool":true,"inspector":true}));
  assert_eq!(viewer.state["view"]["visible_panels"]["inspector"], true);
  let original = capture(&viewer);
  viewer.change(json!({"op":"files","action":"skim","source_file":"sample.mp4","source_ms":2400}));
  let skim = capture(&viewer);
  assert_ne!(
    center(&original),
    center(&skim),
    "The preview frame must replace the paused image"
  );
  viewer.change(json!({"op":"files","action":"skim"}));
  assert_eq!(
    center(&original),
    center(&capture(&viewer)),
    "Dismissing the preview must restore the same frame"
  );
  viewer.change(json!({"op":"seek","source_ms":2400}));
  let later = capture(&viewer);
  assert_ne!(
    center(&original),
    center(&later),
    "The paused recording must be in the offscreen picture"
  );
  assert!(!root.join("clips/.clip-review/session.json").exists());
}

fn trim_intro() -> Value {
  json!({"op":"trim","shots":[{"segment_id":"intro","end_ms":700}]})
}

fn filter_and_flag(viewer: &mut Viewer) {
  let caps = viewer.call(json!({"op":"capabilities"}));
  assert_eq!(
    caps["data"]["flag_filters"],
    json!(["any", "new", "pick", "maybe", "reject"])
  );
  let clips = viewer.call(json!({"op":"clips"}));
  assert_eq!(clips["data"]["clips"].as_array().unwrap().len(), 3);
  assert_eq!(clips["data"]["clips"][0]["segment_id"], "intro");
  assert_eq!(clips["data"]["clips"][0]["used"], true);
  assert_eq!(clips["data"]["clips"][1]["used"], false);
  assert!(clips["data"]["clips"][0].get("project_uses").is_none());
  viewer.change(json!({"op":"filter","usage":"used"}));
  assert_eq!(viewer.state["visible_count"], 1);
  assert_eq!(viewer.state["clip_id"], "intro");
  assert_eq!(viewer.state["view"]["flag_counts"]["any"], 1);
  viewer.change(json!({"op":"filter","query":"MiDdLe"}));
  assert_eq!(viewer.state["visible_count"], 1);
  assert_eq!(viewer.state["segment_id"], "middle");
  assert_eq!(viewer.state["view"]["flag_counts"]["new"], 1);
  viewer.change(json!({"op":"flag","segment_id":"middle","decision":"pick"}));
  assert_eq!(
    viewer.state["view"]["flag_counts"],
    json!({"any":1,"new":0,"pick":1,"maybe":0,"reject":0})
  );
  for new in ["new", "clear"] {
    viewer.change(json!({"op":"filter","decision":new}));
    assert_eq!(viewer.state["view"]["decision"], "new");
    assert_eq!(viewer.state["visible_count"], 2);
  }
  viewer.change(json!({"op":"filter","decision":"pick"}));
  assert_eq!(
    viewer.state["view"]["flag_counts"],
    json!({"any":3,"new":2,"pick":1,"maybe":0,"reject":0})
  );
  let picks = viewer.call(json!({"op":"clips","visible":true}));
  assert_eq!(picks["data"]["total"], 1);
  assert_eq!(picks["data"]["clips"][0]["decision"], "pick");
  let reference = viewer.call(json!({"op":"picks"}));
  assert_eq!(reference["data"]["picks"][0]["segment_id"], "middle");

  // The picks preview includes clips hidden by the current search.
  viewer.change(json!({"op":"filter","query":"intro"}));
  viewer.change(json!({"op":"edit","action":"picks"}));
  assert!(viewer.state["view"]["flag_counts"].is_null());
  assert_eq!(viewer.state["segment_id"], "middle");
  viewer.change(json!({"op":"edit","action":"return"}));
  assert_eq!(viewer.state["segment_id"], "intro");
  assert_eq!(viewer.state["view"]["query"], "intro");
  viewer.change(json!({"op":"filter"}));
  assert_eq!(viewer.state["visible_count"], 3);
  viewer.change(json!({"op":"undo"}));
  assert_eq!(viewer.state["segment_id"], "middle");
  assert!(viewer.state["flag"].is_null());
  assert_eq!(viewer.state["view"]["flag_counts"]["new"], 3);
  viewer.change(json!({"op":"filter","decision":"any"}));
  assert_eq!(viewer.state["visible_count"], 3);
}

fn mark_source_frames(viewer: &mut Viewer) {
  viewer.change(json!({"op":"transport","action":"mute","muted":true}));
  assert_eq!(viewer.state["muted"], true);
  viewer.change(json!({"op":"seek","segment_id":"intro","source_ms":200}));
  viewer.change(json!({"op":"marks","action":"in"}));
  viewer.change(json!({"op":"transport","action":"step_forward"}));
  assert_eq!(viewer.state["source_ms"], 240);
  viewer.change(json!({"op":"marks","action":"out"}));
  // Both marked frames are included. The exclusive out point is at 280.
  let reference = viewer.call(json!({"op":"reference"}));
  assert_eq!(reference["data"]["segment_id"], "intro");
  assert_eq!(reference["data"]["start_ms"], 200);
  assert_eq!(reference["data"]["end_ms"], 280);
  viewer.change(json!({"op":"marks","action":"clear"}));
  assert!(viewer.state["range"].is_null());
  viewer.change(json!({"op":"transport","action":"step_back"}));
  assert_eq!(viewer.state["source_ms"], 200);
  viewer.change(json!({"op":"reload"}));
  assert_eq!(viewer.state["source_ms"], 200);
  viewer.reject(json!({"op":"seek", "tape_ms":200, "source_ms":100}));
  viewer.reject(json!({"op":"edit_index"}));
  viewer.reject(json!({"op":"view","index_filter":"all"}));
  viewer.reject(json!({"op":"seek","event":1}));
  viewer.reject(json!({"op":"sequence", "shots":[]}));
  viewer.reject(trim_intro());
  viewer.reject(json!({"op":"filter", "score":6}));
  viewer.reject(json!({"op":"notes","action":"add","text":"  "}));
}

fn save_and_reopen_sequence(viewer: &mut Viewer) {
  viewer.reject(json!({"op":"sequence","shots":[{"segment_id":"intro","end_ms":1040}]}));
  let sequence = viewer.change(json!({"op":"sequence","shots":[
    {"segment_id":"outro","start_ms":2200,"end_ms":2800},
    {"segment_id":"middle"},
    {"segment_id":"intro","start_ms":200,"end_ms":800}
  ]}));
  assert_eq!(sequence["duration_ms"], 2200);
  assert_eq!(sequence["shots"][1]["timeline_start_ms"], 600);
  viewer.reject(json!({"op":"edit","action":"return"}));
  viewer.change(json!({"op":"move","segment_id":"intro","to_shot":1}));
  let moved = viewer.timeline();
  assert_eq!(moved["shots"][0]["segment_id"], "intro");
  assert_ne!(moved["timeline_id"], sequence["timeline_id"]);
  viewer.change(json!({"op":"undo"}));
  assert_eq!(viewer.timeline(), sequence);
  viewer.change(json!({"op":"remove","segment_id":"middle"}));
  assert_eq!(viewer.state["duration_ms"], 1200);
  assert_eq!(viewer.state["edit"]["exit_pending"], false);
  viewer.reject(json!({"op":"edit","action":"keep_editing"}));

  viewer.change(json!({"op":"edit","action":"save"}));
  assert_eq!(viewer.state["edit"]["current_version"], 1);
  assert_eq!(viewer.state["edit"]["order_changed"], false);
  let export = json!({"op":"edit","action":"export"});
  let saved = viewer.call(export.clone());
  assert_eq!(saved["data"]["total_duration_ms"], 1200);
  assert_eq!(saved["data"]["shots"].as_array().unwrap().len(), 2);
  assert_eq!(saved["data"]["shots"][0]["start_ms"], 2200);
  assert_eq!(saved["data"]["shots"][1]["end_ms"], 800);
  viewer.change(json!({"op":"edit","action":"return"}));
  assert_eq!(viewer.state["edit"]["mode"], "review");
  viewer.change(json!({"op":"edit","action":"open","version":1}));
  assert_eq!(viewer.call(export)["data"], saved["data"]);
}

fn watch_note_update(viewer: &mut Viewer, update: Value) -> Value {
  let cursor = viewer.watch_cursor();
  for timeout_ms in [0, 75] {
    let start = Instant::now();
    let reply = viewer.call(json!({"op":"watch","since":cursor,"timeout_ms":timeout_ms}));
    assert!(start.elapsed() >= Duration::from_millis(timeout_ms));
    assert_eq!(reply["state"]["revision"], viewer.state["revision"]);
    assert_eq!(reply["data"]["changed"], json!([]));
    assert_eq!(reply["data"]["cursor"], cursor);
  }
  viewer.reject(json!({"op":"watch","since":cursor,"timeout_ms":2501}));
  viewer.reject(json!({"op":"watch","since":cursor,"extra":true}));
  viewer.reject(json!({"op":"watch","since":"invalid"}));
  viewer.reject(json!({"op":"watch","since":{}}));
  let mut invalid = cursor.clone();
  invalid["extra"] = json!(true);
  viewer.reject(json!({"op":"watch","since":invalid}));
  let mut invalid = cursor.clone();
  invalid["timeline"] = json!(42);
  viewer.reject(json!({"op":"watch","since":invalid}));

  // Leave one client waiting while a second edits the same note in place.
  let socket = viewer.socket.clone();
  let watch = json!({"op":"watch","since":cursor});
  let watcher = thread::spawn(move || Viewer::request(&socket, &watch));
  thread::sleep(Duration::from_millis(75));
  assert!(!watcher.is_finished());
  let count = viewer.state["notes"]["open_count"].clone();
  let revised = viewer.change(update);
  let reply = watcher.join().unwrap();
  assert_eq!(reply["ok"], true, "{reply}");
  assert_eq!(viewer.state["notes"]["open_count"], count);
  // The first watch can wake as the write starts. The change must still
  // be visible when the write finishes and both note counts are unchanged.
  let settled = viewer.call(json!({"op":"watch","since":cursor,"timeout_ms":0}));
  for response in [reply, settled] {
    assert_eq!(response["state"]["revision"], viewer.state["revision"]);
    let changed = response["data"]["changed"].as_array().unwrap();
    assert!(changed.contains(&json!("notes")), "{response}");
    assert!(!changed.contains(&json!("timeline")), "{response}");
    assert_ne!(response["data"]["cursor"]["notes"], cursor["notes"]);
    assert_eq!(response["data"]["cursor"]["timeline"], cursor["timeline"]);
  }
  revised
}

fn revisit_and_resolve_note(viewer: &mut Viewer) {
  viewer.change(json!({"op":"seek","tape_ms":200}));
  let note = viewer.change(json!({"op":"notes","action":"add","text":"Hold this frame"}));
  let notes = viewer.call(json!({"op":"notes","action":"list"}));
  assert_eq!(notes["data"].as_array().unwrap().len(), 1);
  let frame = &notes["data"][0];
  assert_eq!(frame["id"], note["id"]);
  assert!(frame["note_revision"].is_string());
  assert_eq!(frame["note_revision"], note["note_revision"]);
  assert_eq!(frame["text"], "Hold this frame");
  assert_eq!(frame["original_scope"], json!({"kind":"edit","version":1}));
  assert_eq!(frame["source_ms"], 2400);
  viewer.change(json!({"op":"seek","tape_ms":800}));
  assert_eq!(viewer.state["segment_id"], "intro");
  let previous = json!({"op":"notes","action":"previous"});
  let next = json!({"op":"notes","action":"next"});
  viewer.reject(next.clone());
  assert_eq!(viewer.change(previous.clone())["id"], note["id"]);
  assert_eq!(viewer.state["notes"]["selected_id"], note["id"]);
  assert_eq!(viewer.state["tape_ms"], 200);
  viewer.reject(previous.clone());
  viewer.reject(next.clone());
  viewer.change(json!({"op":"seek","tape_ms":100}));
  assert_eq!(viewer.change(next.clone())["id"], note["id"]);
  viewer.change(json!({"op":"seek","tape_ms":800}));
  viewer.change(json!({"op":"notes","action":"jump","id":note["id"]}));
  assert_eq!(viewer.state["segment_id"], "outro");
  assert_eq!(viewer.state["source_ms"], frame["source_ms"]);
  assert_eq!(viewer.state["tape_ms"], 200);

  let id = note["id"].as_str().unwrap();
  let original = &note["note_revision"];
  let revised = watch_note_update(
    viewer,
    json!({"op":"notes","action":"update","id":id,
    "text":"Hold two frames","if_note":original}),
  );
  assert_ne!(revised["note_revision"], *original);
  viewer.reject(json!({"op":"notes","action":"update","id":id,"text":"Stale","if_note":original}));
  viewer
    .reject(json!({"op":"notes","action":"resolve","id":id,"resolved":true,"if_note":original}));
  viewer.reject(json!({"op":"notes","action":"resolve","id":id,"resolved":true,"if_note":null}));
  let resolved = viewer.change(json!({"op":"notes","action":"resolve","id":id,
    "resolved":true,"if_note":revised["note_revision"]}));
  assert_ne!(resolved["note_revision"], revised["note_revision"]);
  assert_eq!(viewer.state["notes"]["done_count"], 1);
  assert_eq!(viewer.state["notes"]["open_count"], 0);
  viewer.reject(json!({"op":"notes","action":"export"}));
  viewer.change(json!({"op":"seek","tape_ms":100}));
  viewer.reject(next.clone());
  viewer.change(json!({"op":"notes","action":"panel","open":true,"resolved":true}));
  assert_eq!(viewer.change(next)["id"], note["id"]);
  viewer.change(json!({"op":"notes","action":"panel","open":true,"resolved":false}));
  viewer.change(json!({"op":"notes","action":"resolve","id":id,"resolved":false}));
  assert_eq!(viewer.state["notes"]["open_count"], 1);
  let shared = viewer.call(json!({"op":"notes","action":"export"}));
  let reopened = &shared["data"]["notes"][0];
  assert_eq!(reopened["id"], id);
  assert_eq!(reopened["text"], "Hold two frames");
  assert_eq!(reopened["source_ms"], 2400);
  assert_eq!(reopened["timeline_ms"], 200);
}

fn trim_batch_and_undo(viewer: &mut Viewer) {
  let original = viewer.timeline();
  let id = original["timeline_id"].as_str().unwrap();
  assert!(!id.is_empty());
  for shots in [
    json!([]),
    json!([{"segment_id":"intro"}]),
    json!([{"end_ms":680}]),
    json!([{"segment_id":"missing","start_ms":1200}]),
    json!([{"segment_id":"middle","start_ms":1200}]),
    json!([{"segment_id":"intro","start_ms":600,"end_ms":600}]),
    json!([{"segment_id":"intro","start_ms":240},{"segment_id":"intro","end_ms":680}]),
    json!([{"segment_id":"intro","end_ms":680},{"segment_id":"outro","start_ms":1999}]),
  ] {
    viewer.reject(json!({"op":"trim","shots":shots}));
  }
  // Seeking changes the cursor but keeps the timeline fingerprint valid.
  viewer.change(json!({"op":"seek","tape_ms":800}));
  assert_eq!(viewer.state["source_ms"], 400);
  assert_eq!(viewer.timeline(), original);
  let mut batch = json!({
    "op":"trim", "if_timeline":id, "dry_run":true,
    "shots":[{"segment_id":"intro","end_ms":680},{"segment_id":"outro","start_ms":2440}]
  });
  let preview = viewer.call(batch.clone());
  assert_eq!(preview["state"]["revision"], viewer.state["revision"]);
  assert_eq!(preview["state"]["tape_ms"], 800);
  assert_eq!(preview["state"]["notes"]["open_count"], 1);
  assert_eq!(viewer.timeline(), original);
  let proposed = &preview["data"];
  assert_eq!(proposed["changes"].as_array().unwrap().len(), 2);
  assert_ne!(proposed["timeline_id"], id);
  assert_eq!(proposed["duration_ms"], 840);
  assert_eq!(proposed["shots"][0]["end_ms"], 2800);
  assert_eq!(proposed["shots"][1]["start_ms"], 200);

  batch["dry_run"] = json!(false);
  let cursor = viewer.watch_cursor();
  let applied = viewer.change(batch);
  assert_eq!(applied["changes"], proposed["changes"]);
  let trimmed = viewer.timeline();
  let watch = viewer.call(json!({"op":"watch","since":cursor,"timeout_ms":0}));
  assert_eq!(watch["state"]["revision"], viewer.state["revision"]);
  assert!(
    watch["data"]["changed"]
      .as_array()
      .unwrap()
      .contains(&json!("timeline"))
  );
  assert_eq!(watch["data"]["cursor"]["timeline"], trimmed["timeline_id"]);
  assert_eq!(applied["timeline_id"], trimmed["timeline_id"]);
  assert_eq!(trimmed["timeline_id"], proposed["timeline_id"]);
  assert_eq!(trimmed["shots"], proposed["shots"]);
  assert_eq!(viewer.state["segment_id"], "intro");
  assert_eq!(viewer.state["source_ms"], 400);
  assert_eq!(viewer.state["tape_ms"], 560);
  assert_eq!(viewer.state["notes"]["open_count"], 0);
  let notes = viewer.call(json!({"op":"notes","action":"list"}));
  assert_eq!(notes["data"][0]["on_tape"], false);
  let mut stale = trim_intro();
  stale["if_timeline"] = json!(id);
  viewer.reject(stale);
  viewer.reject(json!({"op":"edit","action":"return"}));

  // Restoring the removed shot first must bring back its trimmed bounds.
  viewer.change(json!({"op":"remove","segment_id":"outro"}));
  assert_eq!(viewer.state["duration_ms"], 480);
  viewer.change(json!({"op":"undo"}));
  assert_eq!(viewer.timeline(), trimmed);
  viewer.change(json!({"op":"undo"}));
  assert_eq!(viewer.timeline(), original);
  assert_eq!(viewer.state["notes"]["open_count"], 1);
  viewer.change(json!({"op":"redo"}));
  assert_eq!(viewer.timeline(), trimmed);
  viewer.change(json!({"op":"undo"}));
  assert_eq!(viewer.timeline(), original);
}

fn inspect_cut(viewer: &mut Viewer) {
  let original = viewer.timeline();
  viewer.change(json!({"op":"cut","action":"compare","incoming_shot":2}));
  let cut = &viewer.state["cut"];
  assert_eq!(cut["incoming_shot"], 2);
  assert_eq!(cut["outgoing"]["bounds"]["end"], 2800);
  assert_eq!(cut["incoming"]["bounds"]["start"], 200);
  viewer.change(json!({"op":"cut","action":"step","side":"incoming","forward":true}));
  assert_eq!(viewer.state["cut"]["adjusted"], true);
  assert_eq!(viewer.state["cut"]["incoming"]["bounds"]["start"], 240);
  let proposal = viewer.call(json!({"op":"edit","action":"export"}));
  assert_eq!(proposal["data"]["total_duration_ms"], 1160);
  let pair = viewer.call(json!({"op":"cut_reference"}));
  assert_eq!(pair["data"]["incoming"]["start_ms"], 240);
  viewer.reject(trim_intro());
  viewer.reject(json!({"op":"cut","action":"single"}));
  viewer.change(json!({"op":"cut","action":"reset"}));
  assert_eq!(viewer.state["cut"]["adjusted"], false);
  assert_eq!(viewer.state["cut"]["incoming"]["bounds"]["start"], 200);
  viewer.change(json!({"op":"cut","action":"step","side":"incoming","forward":true}));
  viewer.change(json!({"op":"cut","action":"apply"}));
  assert_eq!(viewer.state["cut"]["incoming_shot"], 2);
  assert_eq!(viewer.state["cut"]["adjusted"], false);
  assert_eq!(viewer.state["cut"]["incoming"]["bounds"]["start"], 240);
  assert_eq!(viewer.state["edit"]["versions"], json!([1]));
  assert_eq!(viewer.timeline()["shots"][1]["start_ms"], 240);
  viewer.change(json!({"op":"undo"}));
  assert_eq!(viewer.timeline(), original);
  if !viewer.state["cut"].is_null() {
    viewer.change(json!({"op":"cut","action":"single"}));
  }
  assert!(viewer.state["cut"].is_null());
}

fn compare_reordered_versions(viewer: &mut Viewer) {
  // Version 1 is outro, intro. Version 2 reverses the two 600 ms shots.
  viewer.change(json!({"op":"move","segment_id":"intro","to_shot":1}));
  viewer.change(json!({"op":"edit","action":"save"}));
  assert_eq!(viewer.state["edit"]["current_version"], 2);
  viewer.change(json!({"op":"edit","action":"return"}));
  viewer.change(json!({"op":"edit","action":"compare","a":1,"b":2}));
  assert_eq!(viewer.state["edit"]["comparison"]["side"], "b");
  assert_eq!(viewer.state["notes"]["open_count"], 0);
  viewer.reject(json!({"op":"edit","action":"save"}));
  viewer.reject(trim_intro());
  viewer.change(json!({"op":"seek","tape_ms":200}));
  assert_eq!(viewer.state["source_ms"], 400);
  viewer.change(json!({"op":"edit","action":"switch","side":"a","matching":"source"}));
  assert_eq!(viewer.state["edit"]["current_version"], 1);
  assert_eq!(viewer.state["segment_id"], "intro");
  assert_eq!(viewer.state["source_ms"], 400);
  assert_eq!(viewer.state["tape_ms"], 800);
  assert_eq!(viewer.state["notes"]["open_count"], 1);
  viewer.change(json!({"op":"edit","action":"switch","side":"b","matching":"time"}));
  assert_eq!(viewer.state["edit"]["current_version"], 2);
  assert_eq!(viewer.state["segment_id"], "outro");
  assert_eq!(viewer.state["source_ms"], 2400);
  assert_eq!(viewer.state["tape_ms"], 800);
  viewer.change(json!({"op":"notes","action":"panel","open":true,"all_versions":true}));
  let shared = viewer.call(json!({"op":"notes","action":"export"}));
  let moved_note = &shared["data"]["notes"][0];
  assert_eq!(moved_note["original_timeline_ms"], 200);
  assert_eq!(moved_note["timeline_ms"], 800);
  viewer.change(json!({"op":"edit","action":"return"}));
  assert_eq!(viewer.state["edit"]["mode"], "review");
  assert_eq!(viewer.state["source_ms"], 200);
}

fn reopen_trimmed_version(viewer: &mut Viewer) {
  viewer.change(json!({"op":"edit","action":"open","version":1}));
  viewer.change(trim_intro());
  // The full clip still has handles on both sides of the saved shot.
  viewer.change(json!({"op":"trim","shots":[
    {"segment_id":"outro","start_ms":2120,"end_ms":2920}
  ]}));
  let trimmed = viewer.timeline();
  assert_eq!(trimmed["shots"][0]["start_ms"], 2120);
  assert_eq!(trimmed["shots"][0]["end_ms"], 2920);
  assert_eq!(trimmed["shots"][1]["start_ms"], 200);
  assert_eq!(trimmed["shots"][1]["end_ms"], 700);
  viewer.change(json!({"op":"edit","action":"save"}));
  assert_eq!(viewer.state["edit"]["current_version"], 3);
  assert_eq!(viewer.timeline(), trimmed);
  viewer.change(json!({"op":"edit","action":"return"}));
  viewer.change(json!({"op":"edit","action":"open","version":3}));
  assert_eq!(viewer.timeline(), trimmed);
  assert_eq!(viewer.state["edit"]["order_changed"], false);
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn edit_and_revisit_a_frame_through_the_live_agent() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = fixtures(&root);
  let mut viewer = Viewer::launch(&root);
  filter_and_flag(&mut viewer);
  mark_source_frames(&mut viewer);
  save_and_reopen_sequence(&mut viewer);
  revisit_and_resolve_note(&mut viewer);
  trim_batch_and_undo(&mut viewer);
  inspect_cut(&mut viewer);
  compare_reordered_versions(&mut viewer);
  reopen_trimmed_version(&mut viewer);
  drop(viewer);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

fn play_effects_monitor(viewer: &mut Viewer) {
  let start = viewer.state["tape_ms"].as_u64().unwrap();
  let revision = viewer.state["revision"].as_u64().unwrap();
  let play = viewer.call(json!({"op":"transport","action":"play"}));
  assert_eq!(play["state"]["revision"], revision + 1);
  assert_eq!(play["state"]["playing"], true, "{play}");
  // A playing monitor can still be preparing its first composited frame.
  // Check the output clock, since a held source image may stay stationary.
  let deadline = Instant::now() + Duration::from_secs(20);
  loop {
    let reply = viewer.call(json!({"op":"state"}));
    let state = &reply["state"];
    assert_eq!(state["effects"]["monitor"], true, "{reply}");
    assert!(state["effects"]["error"].is_null(), "{reply}");
    if state["tape_ms"].as_u64().unwrap() >= start + 66 {
      break;
    }
    assert!(Instant::now() < deadline, "Monitor never advanced. {reply}");
    thread::sleep(Duration::from_millis(40));
  }
  let pause = viewer.call(json!({"op":"transport","action":"pause"}));
  assert_eq!(pause["state"]["revision"], revision + 2);
  viewer.wait_for(revision + 2);
  assert!(viewer.state["tape_ms"].as_u64().unwrap() >= start + 66);
}

fn inspect_edit_index(viewer: &mut Viewer, timeline: &Value) {
  viewer.change(json!({"op":"view","media_pool":true,"library_mode":"index"}));
  let read = json!({"op":"edit_index"});
  let data = viewer.call(read.clone())["data"].take();
  assert_eq!(data["timeline_id"], timeline["timeline_id"]);
  assert_eq!(data["event_count"], 4);
  let rows = data["events"].as_array().unwrap();
  assert_eq!(rows[0]["shot_id"], "intro");
  assert_eq!(rows[0]["retimed"], true);
  assert_eq!(rows[0]["duration_ms"], 800);
  assert_eq!(
    rows[1],
    json!({
      "event":2,"type":"transition","kind":"dissolve",
      "alignment":"overlap","cut_ms":700,
      "from_shot_id":"intro","to_shot_id":"middle",
      "timeline_start_ms":600,"timeline_end_ms":800,"duration_ms":200,"seek_ms":700
    })
  );
  assert_eq!(rows[2]["timeline_start_ms"], 600);
  assert_eq!(rows[2]["seek_ms"], 800);
  assert_eq!(rows[2]["start_ms"], 1000);
  assert_eq!(rows[2]["end_ms"], 2000);
  assert_eq!(rows[3]["event"], 4);
  assert_eq!(rows[3]["shot"], 3);
  assert_eq!(rows[3]["timeline_end_ms"], 2600);
  let page = viewer.call(json!({"op":"edit_index","offset":1,"limit":1}));
  assert_eq!(page["data"]["events"], json!([rows[1]]));
  viewer.reject(json!({"op":"edit_index","limit":501}));
  viewer.reject(json!({"op":"seek","event":0}));
  viewer.reject(json!({"op":"seek","event":5}));
  viewer.reject(json!({"op":"seek","event":1,"tape_ms":0}));
  viewer.reject(json!({"op":"seek","event":1,"shot_id":"intro"}));
  viewer.reject(json!({"op":"seek","inspect":true,"tape_ms":100}));
  viewer.reject(json!({"op":"seek","event":2,"if_timeline":"stale"}));
  viewer.change(
    json!({"op":"view","index_filter":"transitions","library_query":"Intro MIDDLE dissolve"}),
  );
  let matches = viewer.call(json!({"op":"edit_index","pool":true}));
  assert_eq!(matches["data"]["events"], json!([rows[1]]));
  assert_eq!(matches["data"]["total"], 1);
  assert_eq!(matches["data"]["event_count"], 4);
  assert_eq!(matches["state"]["view"]["index_filter"], "transitions");
  viewer.change(json!({"op":"seek","event":2,"inspect":true}));
  assert_eq!(viewer.state["view"]["inspector_section"], "transition");
  assert_eq!(viewer.state["view"]["visible_panels"]["inspector"], true);
  let inspection = viewer.call(json!({"op":"effects","action":"inspect"}));
  assert_eq!(
    inspection["data"]["inspector"]["modules"][5]["keys_ms"],
    json!([600, 700, 800])
  );
  viewer.change(json!({"op":"seek","event":1,"inspect":true}));
  assert_eq!(viewer.state["view"]["inspector_section"], "overview");
  for (event, time) in [(2, 700), (3, 800), (4, 1600)] {
    viewer.change(json!({"op":"seek","event":event,"if_timeline":data["timeline_id"]}));
    assert_eq!(viewer.state["tape_ms"], time);
    assert_eq!(viewer.call(read.clone())["data"]["active_event"], event);
  }
  assert_eq!(viewer.timeline(), *timeline);
  viewer.change(json!({"op":"view","library_mode":"grid","index_filter":"all","library_query":""}));
}

fn render_transition_frame(viewer: &mut Viewer, root: &Path) {
  let timeline = viewer.timeline();
  let frame = json!({
    "op":"render", "action":"frame", "view":"program", "time_ms":700,
    "width":160, "output":"transition.png", "if_timeline":timeline["timeline_id"]
  });
  let job = viewer.change(frame.clone());
  let id = job["id"].as_u64().unwrap();
  assert_eq!(job["timeline_id"], timeline["timeline_id"]);
  let deadline = Instant::now() + Duration::from_secs(20);
  loop {
    let reply = viewer.call(json!({"op":"render","action":"status","id":id}));
    assert_eq!(reply["state"]["revision"], viewer.state["revision"]);
    let status = &reply["data"];
    assert_eq!(status["id"], id);
    if status["status"] == "completed" {
      assert_eq!(status["progress"], 1.);
      assert_eq!(status["output"], "transition.png");
      assert!(status["error"].is_null());
      break;
    }
    assert_eq!(status["status"], "running", "{reply}");
    assert!(Instant::now() < deadline, "Render did not finish. {reply}");
    thread::sleep(Duration::from_millis(40));
  }
  let output = root.join("clips/.clip-review/renders/transition.png");
  let png = fs::read(&output).unwrap();
  assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
  assert_eq!(&png[12..16], b"IHDR");
  assert_eq!(&png[16..20], &160u32.to_be_bytes());
  assert_eq!(&png[20..24], &90u32.to_be_bytes());
  viewer.reject(frame);
  assert_eq!(fs::read(output).unwrap(), png);
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn frame_retime_and_render_an_edit_through_the_live_agent() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let mut originals = fixtures(&root);
  let media = root.join("media/sample.mp4");
  originals.push((media.clone(), fs::read(media).unwrap()));
  let mut viewer = Viewer::launch(&root);
  let original = viewer.change(json!({"op":"sequence","shots":[
    {"segment_id":"intro"}, {"segment_id":"middle"}, {"segment_id":"outro"}
  ]}));
  assert_eq!(original["duration_ms"], 3000);
  let mut patch = json!({
    "op":"shot", "action":"patch", "shot_id":"intro", "dry_run":true,
    "if_effects":original["effects_id"],
    "patch":{
      "camera":{"keyframes":[{"time_ms":0,"center_x":0.5,"center_y":0.5,"zoom":2}]},
      "color":{"exposure":0.25}, "filters":{"vignette":0.1}
    }
  });
  let proposal = viewer.call(patch.clone());
  assert_eq!(proposal["state"]["revision"], viewer.state["revision"]);
  assert_eq!(proposal["data"]["changed"], true);
  assert_eq!(proposal["data"]["applied"], false);
  assert_eq!(viewer.timeline(), original);
  patch["dry_run"] = json!(false);
  let applied = viewer.change(patch.clone());
  assert_eq!(applied["applied"], true);
  assert_eq!(applied["effects_id"], proposal["data"]["effects_id"]);
  viewer.reject(patch); // The first write invalidated the original effects ID.
  viewer.reject(json!({"op":"speed","action":"set_curve","shot_id":"intro","speed":{"rate":0}}));

  // 1,000 ms at double speed plus 300 ms frozen, then two normal seconds.
  let retimed = viewer.change(json!({
    "op":"speed","action":"set_curve","shot_id":"intro",
    "speed":{"rate":2,"keyframes":[{"source_ms":400,"hold_ms":300}]}
  }));
  assert_eq!(retimed["duration_ms"], 2800);
  let before_join = viewer.timeline();
  assert_eq!(before_join["shots"][0]["timeline_end_ms"], 800);
  let join = json!({
    "op":"transition","action":"set","from":"intro","to":"middle",
    "kind":"dissolve","duration_ms":200
  });
  let mut invalid = join.clone();
  invalid["duration_ms"] = json!(800);
  viewer.reject(invalid);
  assert_eq!(viewer.timeline(), before_join);
  viewer.change(join);
  let edited = viewer.timeline();
  assert_eq!(edited["duration_ms"], 2600);
  assert_eq!(edited["shots"][1]["timeline_start_ms"], 600);
  inspect_edit_index(&mut viewer, &edited);
  viewer.change(json!({"op":"undo"}));
  assert_eq!(viewer.timeline(), before_join);
  assert_eq!(
    viewer.call(json!({"op":"edit_index"}))["data"]["event_count"],
    3
  );
  viewer.change(json!({"op":"redo"}));
  assert_eq!(
    viewer.call(json!({"op":"edit_index"}))["data"]["event_count"],
    4
  );
  assert_eq!(viewer.timeline(), edited);

  viewer.change(json!({"op":"seek","tape_ms":300}));
  assert_eq!(viewer.state["tape_ms"], 300);
  assert_eq!(viewer.state["source_ms"], 400);
  let held = viewer.call(json!({"op":"effects","action":"sample"}));
  assert_eq!(held["data"]["first"]["frozen"], true);
  assert!(held["data"]["second"].is_null());
  let hold_note = viewer.change(json!({"op":"notes","action":"add","text":"Check the held frame"}));
  viewer.change(json!({"op":"seek","tape_ms":50}));
  viewer.change(json!({"op":"notes","action":"jump","id":hold_note["id"]}));
  assert_eq!(viewer.state["source_ms"], 400);
  assert_eq!(viewer.state["tape_ms"], 300);
  viewer.change(json!({"op":"notes","action":"panel","open":false}));
  let inspect = json!({"op":"effects","action":"inspect"});
  let readout = viewer.call(inspect.clone());
  assert_eq!(readout["state"]["revision"], viewer.state["revision"]);
  let modules = &readout["data"]["inspector"]["modules"];
  assert_eq!(modules[0]["keys_ms"], json!([0]));
  assert_eq!(modules[1]["summary"], "Freeze");
  assert_eq!(modules[1]["keys_ms"], json!([200]));
  assert_eq!(modules[2]["status"], "active");
  assert_eq!(modules[3]["status"], "active");
  assert_eq!(modules[4]["status"], "off");
  assert_eq!(modules[5]["status"], "ready");
  assert_eq!(readout["data"]["history"].as_array().unwrap().len(), 3);
  viewer
    .change(json!({"op":"view","inspector_section":"speed","key_index":1,"library_scope":"all"}));
  assert_eq!(viewer.state["tape_ms"], 300);
  assert_eq!(viewer.state["view"]["inspector_section"], "speed");
  assert_eq!(viewer.state["view"]["first_visible_key"], 1);
  let back = json!({"op":"transport","action":"previous_key"});
  let next = json!({"op":"transport","action":"next_key"});
  let navigation = viewer.call(inspect.clone())["data"]["key_navigation"].clone();
  assert_eq!(
    navigation,
    json!({"current_index":1,"exact_index":null,"previous_ms":200,"next_ms":null,"seek_ms":[200]})
  );
  viewer.reject(next.clone());
  viewer.change(back.clone());
  assert_eq!(viewer.state["tape_ms"], 200);
  viewer.reject(back);
  viewer.change(json!({"op":"seek","tape_ms":100}));
  viewer.change(next);
  assert_eq!(viewer.state["tape_ms"], 200);
  viewer.change(json!({"op":"seek","tape_ms":300}));
  assert_eq!(viewer.timeline(), edited);
  assert_eq!(viewer.state["view"]["library_scope"], "all");
  assert_eq!(viewer.state["view"]["curves"], true);
  viewer.change(json!({"op":"view","curves":false}));
  assert_eq!(viewer.state["view"]["curves"], false);
  assert_eq!(viewer.state["tape_ms"], 300);
  assert_eq!(viewer.timeline(), edited);
  let cursor = viewer.watch_cursor();
  viewer.change(json!({
    "op":"view","curves":true,"timeline_options":true,
    "timeline_thumbnails":"head_tail","video_height":62,"audio_height":24
  }));
  let view = &viewer.state["view"];
  assert_eq!(view["timeline_options"], true);
  assert_eq!(view["timeline_thumbnails"], "head_tail");
  assert_eq!(view["track_heights"]["video"], 62.0);
  assert_eq!(view["track_heights"]["source_audio"], 24.0);
  assert_eq!(view["track_heights"]["music"], 24.0);
  let watch = viewer.call(json!({"op":"watch","since":cursor,"timeout_ms":0}));
  let changed = watch["data"]["changed"].as_array().unwrap();
  assert!(changed.contains(&json!("view")));
  assert!(!changed.contains(&json!("timeline")));
  for command in [
    json!({"op":"view","timeline_thumbnails":"invalid"}),
    json!({"op":"view","video_height":31,"curves":false}),
    json!({"op":"view","audio_height":73,"timeline_options":false}),
  ] {
    viewer.reject(command);
  }
  assert_eq!(viewer.call(json!({"op":"state"}))["state"]["view"], *view);
  viewer
    .change(json!({"op":"view","timeline_thumbnails":"none","video_height":0,"audio_height":0}));
  assert_eq!(viewer.state["view"]["track_heights"]["video"], 32.0);
  assert_eq!(viewer.state["tape_ms"], 300);
  assert_eq!(viewer.timeline(), edited);
  viewer.change(json!({"op":"view","timeline_thumbnails":"filmstrip","timeline_options":false}));
  viewer.reject(json!({"op":"view","key_index":2}));
  viewer.change(json!({"op":"view","media_pool":false,"inspector":false}));
  assert_eq!(
    viewer.state["view"]["visible_panels"],
    json!({"media_pool":false,"inspector":false})
  );
  viewer.change(json!({"op":"view","media_pool":true,"inspector":true,"library_scope":"in_cut"}));
  assert_eq!(viewer.timeline(), edited);
  play_effects_monitor(&mut viewer);

  let sample = json!({"op":"effects","action":"sample","time_ms":700});
  let midpoint = viewer.call(sample.clone())["data"].take();
  assert_eq!(midpoint["transition"], "dissolve");
  assert_eq!(midpoint["progress"], 0.5);
  let first = &midpoint["first"];
  assert_eq!(first["shot_id"], "intro");
  assert_eq!(first["source_ms"], 800.);
  assert_eq!(first["corners"][0], json!([0.25, 0.25]));
  assert_eq!(first["layer"]["grade"]["color"]["exposure"], 0.25);
  assert_eq!(first["layer"]["grade"]["filters"]["vignette"], 0.1);
  assert_eq!(midpoint["second"]["shot_id"], "middle");
  assert_eq!(midpoint["second"]["source_ms"], 1100.);
  viewer.change(json!({"op":"seek","tape_ms":700}));
  let mut sides = Vec::new();
  for (view, id, source) in [
    ("framing", "intro", 800),
    ("framing_incoming", "middle", 1100),
  ] {
    viewer.change(json!({"op":"effects","action":"view","view":view}));
    assert_eq!(viewer.state["effects"]["view"], view);
    assert_eq!(viewer.state["effects"]["monitor"], true);
    assert_eq!(viewer.state["shot_id"], id);
    assert_eq!(viewer.state["source_ms"], source);
    assert_eq!(viewer.state["tape_ms"], 700);
    let readout = viewer.call(inspect.clone());
    assert_eq!(readout["data"]["inspector"]["shot_id"], id);
    let inspector = &readout["data"]["inspector"];
    assert_eq!(inspector["source_ms"], source);
    assert!(inspector["retained"]["start"].as_u64().unwrap() <= source as u64);
    assert!((source as u64) < inspector["retained"]["end"].as_u64().unwrap());
    assert!(inspector["output"]["start"].as_u64().unwrap() <= 700);
    assert!(inspector["output"]["end"].as_u64().unwrap() > 700);
    assert_eq!(
      readout["data"]["inspector"]["modules"][5]["status"],
      "active"
    );
    let note = viewer.change(json!({"op":"notes","action":"add","text":view}));
    sides.push(note["id"].clone());
  }
  let list = viewer.call(json!({"op":"notes","action":"list"}));
  let entries = list["data"].as_array().unwrap();
  for (index, source) in [800, 1100].into_iter().enumerate() {
    let note = entries.iter().find(|n| n["id"] == sides[index]).unwrap();
    assert_eq!(note["source_ms"], source);
    assert_eq!(note["current_tape_ms"], 700);
  }
  // Both notes share a timeline time, but belong to opposite source pictures.
  for (action, view, index) in [("previous", "framing", 0), ("next", "framing_incoming", 1)] {
    let note = viewer.change(json!({"op":"notes","action":action}));
    assert_eq!(note["id"], sides[index]);
    assert_eq!(viewer.state["tape_ms"], 700);
    assert_eq!(viewer.state["effects"]["view"], view);
  }
  viewer.change(json!({"op":"notes","action":"panel","open":false}));
  assert_eq!(viewer.timeline(), edited);
  render_transition_frame(&mut viewer, &root);
  viewer.change(json!({"op":"effects","action":"view","view":"program"}));
  let list = json!({"op":"effects","action":"list"});
  let effects = viewer.call(list.clone())["data"].take();
  viewer.change(json!({"op":"edit","action":"save"}));
  assert_eq!(viewer.state["edit"]["current_version"], 1);
  viewer.change(json!({"op":"edit","action":"return"}));
  assert_eq!(viewer.state["effects"]["applied"], false);
  viewer.change(json!({"op":"edit","action":"open","version":1}));
  assert_eq!(viewer.timeline(), edited);
  assert_eq!(viewer.call(list)["data"], effects);
  assert_eq!(viewer.call(sample)["data"], midpoint);
  drop(viewer);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[cfg(feature = "visual-tests")]
fn play_button_y(v: &Viewer, picture: &image::RgbImage) -> u32 {
  let widths = &v.state["view"]["panel_widths"];
  let width = widths["viewer"].as_u64().unwrap() as u32;
  let center = widths["media_pool"].as_u64().unwrap() as u32 + width / 2;
  let page = v.state["view"]["page"].as_str().unwrap();
  let timeline = matches!(page, "sequence" | "preview");
  let play = match (timeline, width) {
    (false, _) => center,
    (true, ..500) => center + 28,
    _ => center + 32,
  };
  // Check the solid part of the play triangle over four scanlines.
  // In a paused timeline the disabled Stop square shares those rows.
  let matches = |x, y, rgb: [u8; 3]| {
    picture
      .get_pixel(x, y)
      .0
      .into_iter()
      .zip(rgb)
      .all(|(a, b)| a.abs_diff(b) < 8)
  };
  (0..picture.height() - 4)
    .find(|&y| {
      (y..y + 4).all(|row| {
        (play - 4..=play + 2).all(|x| matches(x, row, [0x73, 0xd6, 0xce]))
          && (!timeline || (center - 4..=center + 3).all(|x| matches(x, row, [0x67, 0x6d, 0x74])))
      })
    })
    .unwrap_or_else(|| panic!("Transport moved on {page} at center={center}, play={play}"))
}

fn narrow_session(root: &Path) -> PathBuf {
  let session = root.join("clips/.clip-review");
  fs::create_dir_all(&session).unwrap();
  let placement = json!({"window":{
    "display_index":0,"titlebar_height":28,
    "frame":{"origin":{"x":40,"y":30},"size":{"width":820,"height":568}}
  }});
  fs::write(session.join("session.json"), placement.to_string()).unwrap();
  session
}

fn project_fixtures(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
  let mut originals = fixtures(root);
  let media = root.join("media/sample.mp4");
  originals.push((media.clone(), fs::read(media).unwrap()));
  // Distinct paths let us check which audio is active without playing it.
  let ffmpeg = env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
  let score = root.join("score.wav");
  let mix = root.join("mix.wav");
  let status = Command::new(ffmpeg)
    .args([
      "-nostdin",
      "-v",
      "error",
      "-f",
      "lavfi",
      "-i",
      "sine=duration=3",
    ])
    .arg(&score)
    .status()
    .unwrap();
  assert!(status.success());
  fs::copy(&score, &mix).unwrap();
  for track in [score, mix] {
    originals.push((track.clone(), fs::read(track).unwrap()));
  }
  let manifest = json!({
    "schema_version":1,"name":"Test project","clips_dir":"clips","source_dir":"media",
    "sequences":[
      {"sequence_id":"first","name":"First edit","file":"first.json","export":"first.mp4","mix":"mix.wav","music":"score.wav"},
      {"sequence_id":"second","name":"Second edit","file":"second.json"}
    ]
  });
  let first = json!({"schema_version":1,"shots":[
    {"shot_id":"first-shot-id","clip_id":"middle","start_ms":1000,"end_ms":1320},
    {"shot_id":"cutaway","clip_id":"intro","start_ms":200,"end_ms":800},
    {"shot_id":"second-shot-id","clip_id":"middle","start_ms":1440,"end_ms":1880}
  ]});
  let second = json!({"schema_version":1,"shots":[
    {"shot_id":"first-shot-id","clip_id":"outro","start_ms":2120,"end_ms":2960}
  ]});
  for (name, document) in [
    ("project.json", manifest),
    ("first.json", first),
    ("second.json", second),
  ] {
    let bytes = serde_json::to_vec(&document).unwrap();
    let path = root.join(name);
    fs::write(&path, &bytes).unwrap();
    originals.push((path, bytes));
  }
  originals
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn project_reuses_clips_across_shots_and_reopens_saved_sequences() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  let mut viewer = Viewer::launch_with(&root, &["--project", "project.json"]);
  let first = json!({"op":"project","action":"open","sequence_id":"first"});
  let second = json!({"op":"project","action":"open","sequence_id":"second"});
  let library = json!({"op":"project","action":"library"});
  let source = json!({"op":"project","action":"source","shot_id":"second-shot-id"});
  let project = viewer.call(json!({"op":"project","action":"list"}));
  let sequences = &project["data"]["sequences"];
  assert_eq!(project["data"]["clip_count"], 3);
  assert_eq!(sequences.as_array().unwrap().len(), 2);
  assert_eq!(sequences[0]["sequence_id"], "first");
  assert_eq!(sequences[0]["shot_count"], 3);
  assert_eq!(sequences[1]["sequence_id"], "second");
  assert_eq!(sequences[1]["shot_count"], 1);

  let page = viewer.call(json!({"op":"clips"}));
  let middle = &page["data"]["clips"][1];
  assert_eq!(middle["used"], true);
  assert_eq!(middle["used_in"], json!([]));
  assert_eq!(
    middle["project_uses"],
    json!([
      {"sequence_id":"first","shot_id":"first-shot-id","shot":1,"retained":{"start":1000,"end":1320}},
      {"sequence_id":"first","shot_id":"second-shot-id","shot":3,"retained":{"start":1440,"end":1880}}
    ])
  );
  assert_eq!(
    page["data"]["clips"][2]["project_uses"][0]["sequence_id"],
    "second"
  );
  viewer.change(json!({"op":"project","action":"focus"}));
  viewer.change(first.clone());
  assert_eq!(viewer.state["sequence_id"], "first");
  assert_eq!(viewer.state["shot_id"], "first-shot-id");
  let original = viewer.timeline();
  let pool = json!({"op":"clips","pool":true});
  viewer.change(json!({"op":"view","library_mode":"list","library_query":"SECOND middle"}));
  let page = viewer.call(pool.clone())["data"].take();
  assert_eq!(page["total"], 1);
  assert_eq!(page["clips"][0]["shot_id"], "second-shot-id");
  assert_eq!(page["clips"][0]["shot"], 3);
  assert_eq!(
    page["clips"][0]["retained"],
    json!({"start":1440,"end":1880})
  );
  assert_eq!(viewer.state["view"]["library_mode"], "list");
  assert_eq!(viewer.state["view"]["query"], "");
  assert_eq!(viewer.state["view"]["library_query"], "SECOND middle");
  assert_eq!(viewer.state["shot_id"], "first-shot-id");
  assert_eq!(
    viewer.call(json!({"op":"clips","visible":true}))["data"]["total"],
    3
  );
  viewer.reject(json!({"op":"clips","visible":true,"pool":true}));
  viewer.reject(json!({"op":"view","library_query":"a\nb"}));
  viewer.change(
    json!({"op":"view","library_scope":"all","library_mode":"grid","library_query":"middle"}),
  );
  let page = viewer.call(pool.clone())["data"].take();
  assert_eq!(page["total"], 1);
  assert!(page["clips"][0]["shot_id"].is_null());
  viewer.change(json!({"op":"view","library_scope":"in_cut"}));
  assert_eq!(viewer.call(pool.clone())["data"]["total"], 2);
  let page = viewer.call(json!({"op":"clips","pool":true,"offset":1,"limit":1}))["data"].take();
  assert_eq!(page["clips"][0]["shot_id"], "second-shot-id");
  viewer.change(json!({"op":"view","library_query":"no such source"}));
  assert_eq!(viewer.call(pool.clone())["data"]["total"], 0);
  viewer.change(json!({"op":"view","library_query":""}));
  assert_eq!(viewer.timeline(), original);
  viewer.change(json!({"op":"project","action":"source","segment_id":"outro"}));
  viewer.reject(pool);
  viewer.reject(json!({"op":"view","library_mode":"grid"}));
  assert_eq!(viewer.state["segment_id"], "outro");
  assert_eq!(viewer.state["edit"]["mode"], "review");
  viewer.reject(json!({"op":"view","inspector_section":"camera"}));
  viewer.reject(json!({"op":"view","timeline_options":true}));
  viewer.reject(json!({"op":"view","video_height":80}));
  viewer.change(first.clone());
  assert_eq!(viewer.timeline(), original);
  assert_eq!(original["duration_ms"], 1360);
  let shots = &original["shots"];
  assert_eq!(shots[0]["shot_id"], "first-shot-id");
  assert_eq!(shots[2]["shot_id"], "second-shot-id");
  for row in [0usize, 2] {
    assert_eq!(shots[row]["clip_id"], "middle");
    assert_eq!(shots[row]["segment_id"], "middle");
  }
  assert_eq!(viewer.state["music"]["solo"], true);
  viewer.change(json!({"op":"transport","action":"mute","muted":false}));
  assert_eq!(viewer.state["music"]["source_muted"], true);
  assert_eq!(viewer.state["music"]["output_level"], 100);
  viewer.change(json!({"op":"transport","action":"mute","muted":true}));
  assert_eq!(viewer.state["music"]["output_level"], 0);
  viewer.change(json!({"op":"transport","action":"mute","muted":false}));
  viewer.change(json!({"op":"music","action":"set","enabled":false}));
  assert_eq!(viewer.state["music"]["solo"], true);
  assert_eq!(viewer.state["music"]["source_muted"], false);
  assert_eq!(viewer.state["music"]["output_level"], 0);
  viewer.change(json!({"op":"music","action":"set","solo":true,"level":82}));
  assert_eq!(viewer.state["music"]["source_muted"], true);
  assert_eq!(viewer.state["music"]["output_level"], 82);
  assert_eq!(viewer.state["edit"]["music_changed"], true);
  assert_eq!(viewer.state["edit"]["order_changed"], false);
  viewer.change(second.clone());
  assert_eq!(viewer.state["edit"]["draft_sequences"], json!(["first"]));
  viewer.change(first.clone());
  assert_eq!(viewer.state["music"]["level"], 82);
  viewer.reject(json!({"op":"edit","action":"return"}));
  viewer.change(json!({"op":"music","action":"set","level":100}));
  assert_eq!(viewer.state["edit"]["music_changed"], false);
  viewer.change(json!({"op":"cut","action":"compare","incoming_shot":2}));
  let outgoing = viewer.state["cut"]["outgoing"]["bounds"]["start"].clone();
  assert_eq!(outgoing, 1280);
  viewer.change(json!({"op":"project","action":"source"}));
  assert_eq!(viewer.state["segment_id"], "middle");
  assert_eq!(viewer.state["source_ms"], outgoing);
  viewer.change(first.clone());

  // Jump to an occurrence other than the selected one in the same player.
  viewer.change(source.clone());
  assert!(viewer.state["sequence_id"].is_null());
  assert_eq!(viewer.state["segment_id"], "middle");
  assert!((1440..1880).contains(&viewer.state["source_ms"].as_u64().unwrap()));
  viewer.change(first.clone());
  for request in [
    json!({"op":"seek","segment_id":"middle"}),
    json!({"op":"move","segment_id":"middle","to_shot":2}),
    json!({"op":"remove","segment_id":"middle"}),
    json!({"op":"trim","shots":[{"segment_id":"middle","end_ms":1720}]}),
  ] {
    viewer.reject(request);
  }
  assert_eq!(viewer.timeline(), original);

  viewer.change(json!({"op":"seek","shot_id":"second-shot-id","source_ms":1600}));
  assert_eq!(viewer.state["shot_id"], "second-shot-id");
  assert_eq!(viewer.state["tape_ms"], 1080);
  viewer.change(json!({"op":"trim","shots":[
    {"shot_id":"second-shot-id","start_ms":1520,"end_ms":1840}
  ]}));
  let trimmed = viewer.timeline();
  assert_eq!(trimmed["shots"][0], shots[0]);
  assert_eq!(trimmed["shots"][2]["start_ms"], 1520);
  assert_eq!(trimmed["shots"][2]["end_ms"], 1840);
  viewer.change(json!({"op":"move","shot_id":"second-shot-id","to_shot":1}));
  let moved = viewer.timeline();
  assert_eq!(moved["shots"][0]["shot_id"], "second-shot-id");
  assert_eq!(moved["shots"][0]["start_ms"], 1520);
  assert_eq!(moved["shots"][1]["shot_id"], "first-shot-id");
  viewer.change(json!({"op":"remove","shot_id":"second-shot-id"}));
  assert_eq!(viewer.timeline()["shots"][0]["shot_id"], "first-shot-id");
  let page = viewer.call(json!({"op":"clips","visible":true}));
  assert_eq!(
    page["data"]["clips"][0]["project_uses"],
    json!([
      {"sequence_id":"first", "shot_id":"first-shot-id", "shot":1,"retained":{"start":1000,"end":1320}}
    ])
  );
  assert_eq!(viewer.state["duration_ms"], 920);
  viewer.change(json!({"op":"undo"}));
  let paused = viewer.state["tape_ms"].clone();
  viewer.change(second.clone());
  viewer.change(library.clone());
  viewer.reject(json!({"op":"project","action":"reload"}));
  viewer.reject(json!({"op":"project","action":"open","base":true,"sequence_id":"first"}));
  viewer.change(first.clone());
  assert_eq!(viewer.state["tape_ms"], paused);
  viewer.change(source);
  assert_eq!(viewer.state["edit"]["mode"], "review");
  viewer.change(first.clone());
  assert_eq!(viewer.timeline(), moved);
  viewer.change(json!({"op":"redo"}));
  assert_eq!(viewer.state["duration_ms"], 920);
  viewer.change(json!({"op":"undo"}));
  assert_eq!(viewer.timeline(), moved);

  // Switching sequences and reloading the saved order reassigns the internal
  // playback keys. The two placements must retain their own IDs and bounds.
  viewer.change(json!({"op":"edit","action":"save"}));
  viewer.change(second);
  assert_eq!(viewer.state["sequence_id"], "second");
  assert_eq!(viewer.state["segment_id"], "outro");
  assert_eq!(viewer.state["duration_ms"], 840);
  viewer.change(first.clone());
  assert_eq!(viewer.timeline(), moved);
  viewer.change(json!({"op":"project","action":"reload"}));
  assert_eq!(viewer.timeline(), moved);
  viewer.change(json!({"op":"project","action":"open","base":true,"sequence_id":"first"}));
  assert_eq!(viewer.timeline(), original);
  viewer.reject(
    json!({"op":"project","action":"replace","sequence_id":"first","shots":[
      {"shot_id":"bad","clip_id":"unknown","start_ms":0,"end_ms":200}
    ]}),
  );
  assert_eq!(viewer.timeline(), original);
  viewer.change(
    json!({"op":"project","action":"replace","sequence_id":"first","shots":[
      {"shot_id":"repeat-1","clip_id":"intro","start_ms":80,"end_ms":320},
      {"shot_id":"repeat-2","clip_id":"intro","start_ms":80,"end_ms":320}
    ]}),
  );
  assert_eq!(viewer.state["duration_ms"], 480);
  assert_eq!(viewer.state["edit"]["order_changed"], true);
  viewer.change(json!({"op":"seek","shot_id":"repeat-2","source_ms":160}));
  assert_eq!(viewer.state["tape_ms"], 320);
  viewer.change(json!({"op":"project","action":"focus"}));
  assert_eq!(viewer.state["shot_id"], "repeat-2");
  viewer.change(json!({"op":"edit","action":"discard"}));
  viewer.change(first);
  assert_eq!(viewer.timeline(), moved);
  // Save a proposed edge directly, without a separate Apply. The committed
  // version and the reopened sequence must agree on both timing and music.
  viewer.change(json!({"op":"project","action":"open","base":true,"sequence_id":"first"}));
  viewer.change(json!({"op":"cut","action":"compare","incoming_shot":2}));
  viewer.change(json!({"op":"cut","action":"step","side":"incoming","forward":true}));
  let proposed = viewer.call(json!({"op":"edit","action":"export"}));
  let panes = viewer.state["cut"].clone();
  viewer.change(library.clone());
  viewer.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(viewer.state["cut"], panes);
  assert_eq!(
    viewer.call(json!({"op":"edit","action":"export"}))["data"],
    proposed["data"]
  );
  assert_eq!(proposed["data"]["music"]["file_name"], "score.wav");
  viewer.change(json!({"op":"edit","action":"save"}));
  assert_eq!(viewer.state["edit"]["music_changed"], false);
  assert_eq!(viewer.state["music"]["solo"], false);
  viewer.change(library.clone());
  viewer.change(json!({"op":"project","action":"open","sequence_id":"first"}));
  assert_eq!(viewer.timeline()["shots"][1]["start_ms"], 240);
  assert_eq!(viewer.state["music"]["level"], 70);
  assert_eq!(viewer.state["music"]["solo"], false);
  viewer.change(library);
  assert_eq!(viewer.state["edit"]["mode"], "review");
  assert_eq!(viewer.call(json!({"op":"clips"}))["data"]["total"], 3);
  drop(viewer);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn project_background_edits_follow_the_sequence_while_the_viewer_browses() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  let first = json!({"op":"project","action":"open","sequence_id":"first"});
  let second = json!({"op":"project","action":"open","sequence_id":"second"});
  let library = json!({"op":"project","action":"library"});
  let timeline = json!({"op":"timeline","target_sequence":"first"});
  v.change(second.clone());
  v.change(json!({"op":"seek","tape_ms":360}));
  v.change(json!({"op":"trim","shots":[{"shot_id":"first-shot-id","end_ms":2840}]}));
  let foreground = v.timeline();
  let paused = v.state["tape_ms"].clone();
  let mut background = first.clone();
  background["background"] = json!(true);
  v.change(background);
  assert_eq!(v.timeline(), foreground);
  assert_eq!(v.state["tape_ms"], paused);
  assert_eq!(v.state["music"]["attached"], false);
  assert_eq!(v.state["edit"]["draft_sequences"], json!(["second"]));
  let initial = v.call(timeline.clone())["data"].take();
  assert_eq!(initial["sequence_id"], "first");
  let parked = v.call(json!({"op":"edit_index","target_sequence":"first"}));
  assert_eq!(parked["state"]["sequence_id"], "second");
  assert_eq!(parked["state"]["tape_ms"], paused);
  assert_eq!(parked["data"]["timeline_id"], initial["timeline_id"]);
  let items = &parked["data"]["events"];
  assert_eq!(items[0]["clip_id"], items[2]["clip_id"]);
  assert_eq!(items[0]["shot_id"], "first-shot-id");
  assert_eq!(items[2]["shot_id"], "second-shot-id");
  assert_eq!(items[2]["start_ms"], 1440);
  // The same shot ID exists on both sequences. Never use the visible one
  // as a fallback when a legacy client or stale client tries to write.
  let patch = json!({"op":"shot","action":"patch","shot_id":"first-shot-id","patch":{
    "color":{"exposure":0.25},
    "camera":{"keyframes":[
      {"time_ms":1000,"center_x":0.5,"center_y":0.5,"zoom":1.2},
      {"time_ms":1320,"center_x":0.5,"center_y":0.5,"zoom":1.5}
    ]}
  }});
  v.reject(patch.clone());
  let mut patch = patch;
  patch["target_sequence"] = json!("missing");
  v.reject(patch.clone());
  patch["target_sequence"] = json!("first");
  patch["if_timeline"] = foreground["timeline_id"].clone();
  v.reject(patch.clone());
  patch["if_timeline"] = initial["timeline_id"].clone();
  let at = v.state["source_ms"].clone();
  v.change(json!({"op":"files","action":"match"}));
  assert_eq!(v.state["files"]["source_file"], "sample.mp4");
  assert_eq!(v.state["source_ms"], at);
  v.change(json!({"op":"seek","source_ms":120}));
  v.change(patch.clone());
  v.reject(patch);
  assert_eq!(v.state["files"]["active"], true);
  assert_eq!(v.state["source_ms"], 120);
  let keys = json!({"op":"effects","action":"keys","target_sequence":"first",
    "shot_id":"first-shot-id","inspector_section":"camera"});
  let cursor = v.watch_cursor();
  let parked = v.call(keys);
  assert_eq!(parked["state"]["revision"], v.state["revision"]);
  assert_eq!(parked["state"]["files"]["active"], true);
  assert_eq!(parked["state"]["source_ms"], 120);
  assert_eq!(parked["data"]["sequence_id"], "first");
  assert_eq!(
    parked["data"]["timeline_id"],
    v.call(timeline.clone())["data"]["timeline_id"]
  );
  assert_eq!(parked["data"]["keys_ms"], json!([0, 320]));
  assert_eq!(parked["data"]["key_navigation"]["seek_ms"], json!([0, 319]));
  assert_eq!(cursor, v.watch_cursor());
  v.change(second.clone());
  assert_eq!(v.state["tape_ms"], paused);
  assert_eq!(v.timeline(), foreground);
  v.reject(json!({"op":"seek","target_sequence":"first","tape_ms":0}));
  v.reject(json!({"op":"edit","action":"discard","target_sequence":"first"}));
  assert_eq!(
    v.state["edit"]["draft_sequences"],
    json!(["first", "second"])
  );
  let sample =
    v.call(json!({"op":"effects","action":"sample","target_sequence":"first","time_ms":100}));
  assert_eq!(
    sample["data"]["first"]["layer"]["grade"]["color"]["exposure"],
    0.25
  );
  let audio = json!({"op":"music","action":"state","target_sequence":"first"});
  assert_eq!(v.call(audio.clone())["data"]["solo"], true);
  let trim = json!({"op":"trim","target_sequence":"first","shots":[{"shot_id":"second-shot-id","start_ms":1520}]});
  let mut dry = trim.clone();
  dry["dry_run"] = json!(true);
  let proposal = v.call(dry)["data"].take();
  assert_eq!(proposal["applied"], false);
  let before = v.watch_cursor();
  let applied = v.change(trim);
  let update = v.call(json!({"op":"watch","since":before,"timeout_ms":0}));
  assert!(
    update["data"]["changed"]
      .as_array()
      .unwrap()
      .contains(&json!("edit"))
  );
  assert_eq!(
    update["data"]["cursor"]["timeline"],
    foreground["timeline_id"]
  );
  assert_eq!(applied["timeline_id"], proposal["timeline_id"]);
  assert_eq!(v.call(audio.clone())["data"]["solo"], false);
  v.change(json!({"op":"music","action":"set","target_sequence":"first","level":47}));
  v.change(json!({"op":"move","target_sequence":"first","shot_id":"second-shot-id","to_shot":1}));
  let moved = v.call(timeline.clone())["data"].take();
  assert_eq!(moved["shots"][0]["shot_id"], "second-shot-id");
  v.change(json!({"op":"remove","target_sequence":"first","shot_id":"cutaway"}));
  v.change(json!({"op":"undo","target_sequence":"first"}));
  assert_eq!(v.call(timeline.clone())["data"], moved);
  assert_eq!(v.state["sequence_id"], "second");
  assert_eq!(v.state["tape_ms"], paused);
  assert_eq!(v.timeline(), foreground);
  v.change(library.clone());
  let source = v.state["clip_id"].clone();
  v.change(json!({"op":"redo","target_sequence":"first"}));
  v.change(json!({"op":"undo","target_sequence":"first"}));
  let edit = v.call(json!({"op":"edit","action":"export","target_sequence":"first"}));
  assert_eq!(edit["data"]["music"]["level_percent"], 47);
  assert_eq!(edit["data"]["shots"][0]["start_ms"], 1520);
  let job=v.change(json!({"op":"render","action":"frame","target_sequence":"first","output":"other.png","width":160,"time_ms":100}));
  assert_eq!(job["sequence_id"], "first");
  assert_eq!(job["timeline_id"], moved["timeline_id"]);
  v.change(json!({"op":"edit","action":"save","target_sequence":"first","if_timeline":moved["timeline_id"]}));
  assert_eq!(v.state["edit"]["draft_sequences"], json!(["second"]));
  assert_eq!(v.state["clip_id"], source);
  assert_eq!(v.state["edit"]["mode"], "review");
  v.change(second.clone());
  assert_eq!(v.timeline(), foreground);
  assert!(v.state["edit"]["current_version"].is_null());
  v.change(first.clone());
  assert_eq!(v.timeline(), moved);
  assert_eq!(v.state["edit"]["current_version"], 1);
  assert_eq!(v.state["music"]["level"], 47);
  v.change(json!({"op":"undo"}));
  v.change(second.clone());
  v.change(first.clone());
  v.change(json!({"op":"redo"}));
  assert_eq!(v.timeline(), moved);
  v.change(second);
  v.change(json!({"op":"edit","action":"discard"}));
  v.change(json!({"op":"project","action":"reload"}));
  v.change(first);
  assert_eq!(v.timeline(), moved);
  assert_eq!(v.state["music"]["level"], 47);
  assert_eq!(
    v.call(json!({"op":"render","action":"status","id":job["id"]}))["data"]["status"],
    "completed"
  );
  drop(v);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[test]
#[ignore = "runs an offscreen native viewer with local media"]
fn project_background_replacement_and_playback_use_independent_cursors() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  let mut v = Viewer::launch_with(&root, &["--project", "project.json"]);
  let first = json!({"op":"project","action":"open","sequence_id":"first"});
  let second = json!({"op":"project","action":"open","sequence_id":"second"});
  v.change(second.clone());
  v.change(
    json!({"op":"speed","action":"set_curve","shot_id":"first-shot-id","speed":{"rate":0.4}}),
  );
  let foreground = v.timeline();
  let replace = json!({"op":"project","action":"replace","sequence_id":"first","background":true,
    "shots":[{"shot_id":"app","clip_id":"intro","start_ms":120,"end_ms":920}]});
  v.change(replace.clone());
  v.reject(replace);
  assert_eq!(v.timeline(), foreground);
  assert_eq!(
    v.state["edit"]["draft_sequences"],
    json!(["first", "second"])
  );
  let revision = v.state["revision"].as_u64().unwrap();
  v.call(json!({"op":"transport","action":"play"}));
  let deadline = Instant::now() + Duration::from_secs(5);
  loop {
    if v.call(json!({"op":"state"}))["state"]["playing"] == true {
      break;
    }
    assert!(Instant::now() < deadline, "Playback never started");
    thread::sleep(Duration::from_millis(16));
  }
  let edit =
    v.call(json!({"op":"trim","target_sequence":"first","shots":[{"shot_id":"app","end_ms":840}]}));
  assert_eq!(edit["state"]["sequence_id"], "second");
  assert_eq!(edit["state"]["playing"], true);
  let playing = v.call(json!({"op":"music","action":"load","target_sequence":"first","number":2}));
  assert_eq!(playing["state"]["playing"], true);
  assert_eq!(playing["state"]["music"]["attached"], false);
  v.call(first.clone());
  v.wait_for(revision + 4);
  assert_eq!(v.state["music"]["number"], 2);
  assert_eq!(v.state["duration_ms"], 720);
  v.change(json!({"op":"music","action":"set","solo":true,"level":94}));
  v.change(second.clone());
  assert_eq!(v.timeline(), foreground);
  v.change(
    json!({"op":"shot","action":"patch","target_sequence":"first","shot_id":"app",
    "patch":{"color":{"exposure":0.4}}}),
  );
  let music = v.call(json!({"op":"music","action":"state","target_sequence":"first"}));
  assert_eq!(music["data"]["level"], 94);
  assert_eq!(music["data"]["solo"], true);
  assert_eq!(music["data"]["number"], 2);
  v.change(first);
  assert_eq!(v.state["music"]["number"], 2);
  v.change(json!({"op":"edit","action":"discard"}));
  assert_eq!(v.state["edit"]["draft_sequences"], json!(["second"]));
  v.reject(json!({"op":"timeline","target_sequence":"first"}));
  v.change(second);
  assert_eq!(v.timeline(), foreground);
  drop(v);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[track_caller]
fn until(v: &Viewer, predicate: impl Fn(&Value) -> bool) -> Value {
  let deadline = Instant::now() + Duration::from_secs(12);
  loop {
    let state = v.call(json!({"op":"state"}))["state"].take();
    if predicate(&state) {
      return state;
    }
    assert!(
      Instant::now() < deadline,
      "playback timed out at source {:?}, tape {:?}, media {:?}, playing {:?}, preview {:?}, error {:?}",
      state["source_ms"],
      state["tape_ms"],
      state["media"],
      state["playing"],
      state["play_around"],
      state["effects"]["error"]
    );
    thread::sleep(Duration::from_millis(20));
  }
}

fn finished(v: &mut Viewer) {
  let state = until(v, |s| {
    s["playing"] == false && s["play_around"].is_null() && s["settled"] == true
  });
  v.wait_for(state["revision"].as_u64().unwrap());
  assert!(v.state["play_around"].is_null());
}

#[path = "agent_live/authoring.rs"]
mod authoring;
#[path = "agent_live/clip_markers.rs"]
mod clip_markers;
#[path = "agent_live/clock.rs"]
mod clock;
#[path = "agent_live/documents.rs"]
mod documents;
#[path = "agent_live/edit_navigation.rs"]
mod edit_navigation;
#[path = "agent_live/jog.rs"]
mod jog;
#[path = "agent_live/media_inputs.rs"]
mod media_inputs;
#[path = "agent_live/media_pool.rs"]
mod media_pool;
#[path = "agent_live/monitor.rs"]
mod monitor;
#[path = "agent_live/note_origins.rs"]
mod note_origins;
#[path = "agent_live/outputs.rs"]
mod outputs;
#[path = "agent_live/play_around.rs"]
mod play_around;
#[path = "agent_live/preview_marks.rs"]
mod preview_marks;
#[path = "agent_live/recordings.rs"]
mod recordings;
#[path = "agent_live/resume.rs"]
mod resume;
#[path = "agent_live/reuse.rs"]
mod reuse;
#[path = "agent_live/scene.rs"]
mod scene;
#[path = "agent_live/sequence_tabs.rs"]
mod sequence_tabs;
#[path = "agent_live/snapping.rs"]
mod snapping;
#[path = "agent_live/timeline_marks.rs"]
mod timeline_marks;
#[path = "agent_live/transitions.rs"]
mod transitions;
#[path = "agent_live/versions.rs"]
mod versions;
#[path = "agent_live/zoom.rs"]
mod zoom;

#[cfg(feature = "visual-tests")]
#[path = "agent_live/motion.rs"]
mod motion;

#[cfg(feature = "visual-tests")]
fn write_motion_study(root: &Path, reference: &str) {
  let media = root.join("media");
  image::RgbaImage::from_pixel(72, 50, image::Rgba([240, 85, 30, 255]))
    .save(media.join("paper.png"))
    .unwrap();
  let keys: Vec<_> = (0..75)
    .map(|i| {
      json!({
        "frame": i, "x": 22, "y": 18, "degrees": 0, "scale": 1, "opacity": 1
      })
    })
    .collect();
  let scene = json!({
    "schema_version": 1, "id": "page", "frames": 75, "start_frame": 150,
    "rate": 25, "size": [160, 90], "order": "back_to_front", "layers": [{
      "id": "paper", "label": "Sheet", "file": "paper.png", "anchor": [0, 0],
      "bounds": {"width": 72, "height": 50}, "keys": keys
    }]
  });
  let manifest = json!({
    "schema_version": 1, "shots": [{
      "id": "page", "label": "Page", "scene": "scene.json",
      "reference": reference, "reference_size": [160, 90],
      "parameters": [{"id": "curl", "label": "Curl", "samples": vec![1; 75]}],
      "meshes": [{"layer": "paper", "grid": [1, 1], "targets": [
        {"parameter": "curl", "offsets": [[0,0], [0,0], [0,0], [-21,-12]]}
      ]}]
    }]
  });
  fs::write(media.join("scene.json"), scene.to_string()).unwrap();
  fs::write(media.join("mesh.json"), manifest.to_string()).unwrap();
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "browses a large motion study in a narrow hidden window"]
fn mesh_review_finds_sources_and_keeps_per_shot_controls() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  narrow_session(&root);
  write_motion_study(&root, "sample.mp4");
  let media = root.join("media");
  let read =
    |name: &str| serde_json::from_slice::<Value>(&fs::read(media.join(name)).unwrap()).unwrap();
  let mut manifest = read("mesh.json");
  let mut scene = read("scene.json");
  let mut shot = manifest["shots"][0].clone();
  for i in 2..=77 {
    let name = format!("page-{i}.json");
    scene["id"] = json!(format!("page-{i}"));
    shot["id"] = scene["id"].clone();
    shot["label"] = json!(format!("{} · 星光 {i}", "Turning pages ".repeat(7)));
    shot["scene"] = json!(&name);
    fs::write(media.join(name), scene.to_string()).unwrap();
    manifest["shots"].as_array_mut().unwrap().push(shot.clone());
  }
  fs::write(media.join("mesh.json"), manifest.to_string()).unwrap();
  let viewer = Viewer::launch_with(
    &root,
    &[
      "--project",
      "project.json",
      "--mesh",
      "media/mesh.json",
      "--resume",
    ],
  );
  let edit = || viewer.call(json!({"op":"timeline"}))["data"].clone();
  let before = edit();
  let wait = || {
    let reply = viewer.call(json!({"op":"wait","rendered":true}));
    let state = &reply["state"];
    assert_eq!(state["offscreen"], true);
    assert_eq!(state["window_visible"], false);
    assert_eq!(state["window_active"], false);
    assert!(state["mesh"]["error"].is_null());
    state["mesh"].clone()
  };
  let click = |control: &str| {
    viewer.call(json!({"op":"test_monitor","control":control}));
    wait()
  };
  assert_eq!(wait()["shot_count"], 77);
  viewer.call(json!({"op":"project","action":"focus"}));
  viewer.call(json!({"op":"mesh","action":"seek","frame":17}));
  viewer.call(json!({"op":"mesh","action":"parameter","id":"curl","strength":0.5}));
  viewer.call(json!({"op":"mesh","action":"solo","id":"paper"}));
  let first = wait();
  assert_eq!(first["shot_index"], 0);
  let picture = viewer.capture();
  click("mesh-sources");
  assert_ne!(viewer.capture(), picture);
  click("mesh-search:星光 PAGE-77");
  let last = click("mesh-source-choice");
  assert_eq!(last["shot_index"], 76);
  assert!(last["solo"].is_null());
  assert_eq!(last["strengths"]["curl"], 1.0);
  assert_eq!(click("mesh-key-next")["shot"], "page-77");
  click("mesh-find");
  assert_eq!(click("mesh-key-up")["shot"], "page-77");
  assert_eq!(click("mesh-key-enter")["shot"], "page-76");
  assert_eq!(click("mesh-source-next")["shot"], "page-77");
  click("mesh-sources");
  click("mesh-search:unknown");
  assert_eq!(click("mesh-key-enter")["shot"], "page-77");
  assert_eq!(click("mesh-escape")["shot"], "page-77");
  click("mesh-find");
  let before_rejection = viewer.call(json!({"op":"session"}));
  let rejected = Viewer::request(
    &viewer.socket,
    &json!({"op":"mesh","action":"shot","id":"missing"}),
  );
  assert_eq!(rejected["ok"], false);
  for field in ["revision", "edit", "mesh"] {
    assert_eq!(rejected["state"][field], before_rejection["state"][field]);
  }
  click("mesh-search:page-2");
  viewer.call(json!({"op":"mesh","action":"shot","id":"page"}));
  assert_eq!(wait(), first);
  assert_eq!(click("mesh-escape")["open"], false);
  assert_eq!(edit(), before);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "inspects transparent motion artwork on a hidden native surface"]
fn mesh_review_frames_visible_pixels_without_applying_monitor_settings() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  write_motion_study(&root, "sample.mp4");
  let viewer = Viewer::launch_with(
    &root,
    &["--project", "project.json", "--mesh", "media/mesh.json"],
  );
  let wait = || {
    let reply = viewer.call(json!({"op":"wait","rendered":true}));
    let state = &reply["state"];
    assert_eq!(state["offscreen"], true);
    assert_eq!(state["window_visible"], false);
    assert_eq!(state["window_active"], false);
    assert_eq!(state["mesh"]["pending"], false);
    assert!(state["mesh"]["error"].is_null());
    state["mesh"].clone()
  };
  let click = |control: &str| {
    viewer.call(json!({"op":"test_monitor","control":control}));
    wait()
  };
  let original = viewer.call(json!({"op":"timeline"}))["data"].clone();
  viewer.call(json!({"op":"project","action":"focus"}));
  viewer.call(json!({"op":"mesh","action":"mode","mode":"animated"}));
  let start = wait();
  assert_eq!(start["artwork_size"], json!([160, 90]));
  assert_eq!(start["backdrop"], "dark");
  let dark = viewer.capture();
  let check = |level: u8| {
    viewer
      .capture()
      .pixels()
      .filter(|p| p.0.iter().all(|v| v.abs_diff(level) < 4))
      .count()
  };
  assert_eq!(click("mesh-backdrop")["backdrop"], "light");
  assert!(check(215) > 10000);
  assert_eq!(click("mesh-backdrop")["backdrop"], "checkerboard");
  assert!(check(126) > 10000 && check(174) > 10000);
  assert_eq!(click("mesh-backdrop")["backdrop"], "alpha");
  assert!(check(255) > 10000 && check(0) > 10000);
  assert_ne!(viewer.capture(), dark);
  let framed = click("mesh-frame-artwork");
  assert_eq!(framed["artwork_bounds"], start["artwork_bounds"]);
  assert!(framed["zoom"].as_f64().unwrap() > 1.5);
  assert!(framed["center"][0].as_f64().unwrap() < 0.4);
  viewer.call(json!({"op":"mesh","action":"seek","frame":1}));
  assert_eq!(wait()["center"], framed["center"]);
  assert_eq!(click("mesh-fit")["zoom"], 1.0);
  viewer.call(json!({"op":"mesh","action":"layer","id":"paper","visible":false}));
  assert!(wait()["artwork_bounds"].is_null());
  let frame = json!({"op":"mesh","action":"frame_artwork"});
  assert_eq!(Viewer::request(&viewer.socket, &frame)["ok"], false);
  viewer.call(json!({"op":"mesh","action":"solo","id":"paper"}));
  assert_eq!(wait()["artwork_bounds"], start["artwork_bounds"]);
  viewer.call(frame);
  assert_eq!(wait()["zoom"], framed["zoom"]);
  viewer.call(json!({"op":"mesh","action":"fit"}));
  viewer.call(json!({"op":"mesh","action":"backdrop","value":"dark"}));
  assert_eq!(wait()["center"], json!([0.5, 0.5]));
  viewer.call(json!({"op":"mesh","action":"close"}));
  assert_eq!(viewer.call(json!({"op":"timeline"}))["data"], original);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "runs an inactive motion viewer with a replaceable original movie"]
fn mesh_review_survives_bad_comparisons_and_retries_without_a_new_edit() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  let media = root.join("media");
  write_motion_study(&root, "comparison.mp4");
  let viewer = Viewer::launch_with(
    &root,
    &["--project", "project.json", "--mesh", "media/mesh.json"],
  );
  let wait = || {
    let reply = viewer.call(json!({"op":"wait","rendered":true}));
    let state = &reply["state"];
    assert_eq!(state["offscreen"], true);
    assert_eq!(state["window_active"], false);
    assert_eq!(state["window_visible"], false);
    assert_eq!(state["mesh"]["pending"], false);
    assert!(state["mesh"]["error"].is_null());
    state["mesh"].clone()
  };
  let retry = || {
    viewer.call(json!({"op":"test_monitor","control":"mesh-retry"}));
    wait()
  };
  let original = viewer.call(json!({"op":"timeline"}))["data"].clone();
  let missing = wait();
  assert!(
    missing["reference_error"]
      .as_str()
      .unwrap()
      .contains("Restore")
  );
  assert!(
    viewer
      .capture()
      .pixels()
      .filter(|p| p[0] > 215 && p[1] < 120 && p[2] < 60)
      .count()
      > 1000
  );
  let prepare = |args: &[&str]| {
    let ffmpeg = env::var_os("CLIP_REVIEW_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
    let status = Command::new(ffmpeg)
      .args(["-nostdin", "-v", "error", "-y", "-i"])
      .arg(media.join("sample.mp4"))
      .args(args)
      .arg(media.join("comparison.mp4"))
      .status()
      .unwrap();
    assert!(status.success());
  };
  prepare(&["-frames:v", "74", "-c:v", "copy"]);
  viewer.call(json!({"op":"mesh","action":"seek","frame":74}));
  assert_eq!(wait()["reference_error"], missing["reference_error"]);
  let short = retry();
  assert!(
    short["reference_error"]
      .as_str()
      .unwrap()
      .contains("75 frames"),
    "{short}"
  );
  assert_eq!(short["frame"], 74);
  viewer.call(json!({"op":"mesh","action":"parameter","id":"curl","strength":0.5}));
  viewer.call(json!({"op":"mesh","action":"mode","mode":"rigid"}));
  let rigid = wait();
  assert!(rigid["reference_error"].is_null());
  assert_eq!(rigid["strengths"]["curl"], 0.5);
  prepare(&["-vf", "scale=128:72", "-c:v", "libx264"]);
  viewer.call(json!({"op":"mesh","action":"mode","mode":"source"}));
  assert!(
    wait()["reference_error"]
      .as_str()
      .unwrap()
      .contains("160 × 90")
  );
  prepare(&["-vf", "fps=20", "-c:v", "libx264"]);
  assert!(
    retry()["reference_error"]
      .as_str()
      .unwrap()
      .contains("25 fps")
  );
  // MP4 edit lists may introduce an empty lead-in. It has no artwork frame.
  prepare(&["-output_ts_offset", "0.04", "-c:v", "copy"]);
  let repaired = retry();
  assert!(repaired["reference_error"].is_null(), "{repaired}");
  assert_eq!(repaired["frame"], 74);
  assert_eq!(repaired["strengths"], rigid["strengths"]);
  assert_eq!(repaired["mode"], "source");
  viewer.call(json!({"op":"mesh","action":"close"}));
  assert_eq!(viewer.call(json!({"op":"timeline"}))["data"], original);
  for (path, bytes) in originals {
    assert_eq!(fs::read(path).unwrap(), bytes);
  }
}

#[cfg(feature = "visual-tests")]
#[test]
#[ignore = "runs a hidden native viewer and Metal renderer with generated media"]
fn mesh_review_keeps_the_clip_and_compares_the_same_frame() {
  let folder = tempfile::tempdir().unwrap();
  let root = folder.path().canonicalize().unwrap();
  fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
  let originals = project_fixtures(&root);
  write_motion_study(&root, "sample.mp4");
  let viewer = Viewer::launch_with(
    &root,
    &["--project", "project.json", "--mesh", "media/mesh.json"],
  );
  let wait = || {
    let reply = viewer.call(json!({"op":"wait", "rendered":true}));
    let mesh = &reply["state"]["mesh"];
    assert!(mesh["error"].is_null(), "{mesh}");
    mesh.clone()
  };
  assert_eq!(wait()["mode"], "source");
  viewer.call(json!({"op":"project", "action":"focus"}));
  viewer.call(json!({"op":"mesh", "action":"seek", "frame":74}));
  assert_eq!(wait()["source_frame"], 224);
  let original = viewer.capture();
  viewer.call(json!({"op":"mesh", "action":"mode", "mode":"rigid"}));
  wait();
  let pair = viewer.capture();
  let orange = |frame: &image::RgbImage| {
    frame
      .pixels()
      .filter(|p| p[0] > 215 && p[1] < 120 && p[2] < 60)
      .count()
  };
  assert!(orange(&pair) > 1000);
  assert!(original != pair);
  viewer.call(json!({"op":"test_monitor","control":"mesh-gain","drag_px":30}));
  assert!(wait()["strengths"]["curl"].as_f64().unwrap() > 1.1);
  viewer.call(json!({"op":"test_monitor","control":"reset-mesh-gain"}));
  assert_eq!(wait()["strengths"]["curl"], 1.0);
  viewer.call(json!({"op":"test_monitor","control":"mesh-position","drag_px":-90}));
  let frame = wait()["frame"].as_u64().unwrap();
  assert!((1..37).contains(&frame));
  viewer.call(json!({"op":"test_monitor","control":"mesh-wire"}));
  assert_eq!(wait()["wire"], true);
  viewer.call(json!({"op":"mesh","action":"reset"}));
  viewer.call(json!({"op":"mesh","action":"parameter","id":"curl","strength":0}));
  wait();
  let still = viewer.capture();
  assert!(orange(&still) > orange(&pair) + 100);
  viewer.call(json!({"op":"mesh","action":"layer","id":"paper","visible":false}));
  wait();
  assert!(orange(&viewer.capture()) < 500);
  viewer.call(json!({"op":"mesh","action":"solo","id":"paper"}));
  wait();
  assert!(orange(&viewer.capture()) > 1000);
  for cmd in [
    json!({"op":"mesh","action":"parameter","id":"curl","strength":2.1}),
    json!({"op":"mesh","action":"seek","frame":75}),
    json!({"op":"mesh","action":"mode","mode":"timeline"}),
  ] {
    assert_eq!(Viewer::request(&viewer.socket, &cmd)["ok"], false);
  }
  viewer.call(json!({"op":"test_monitor","control":"mesh-back"}));
  assert_eq!(wait()["open"], false);
  let before = viewer.call(json!({"op":"session"}))["data"].clone();
  viewer.call(json!({"op":"test_monitor","control":"mesh-open"}));
  assert_eq!(wait()["strengths"]["curl"], 1.0);
  viewer.call(json!({"op":"test_monitor","control":"mesh-escape"}));
  assert_eq!(wait()["open"], false);
  viewer.call(json!({"op":"test_monitor","control":"mesh-shortcut"}));
  let start = wait()["frame"].as_u64().unwrap();
  viewer.call(json!({"op":"test_monitor","control":"mesh-next-key"}));
  assert_eq!(wait()["frame"], start + 1);
  viewer.call(json!({"op":"mesh","action":"close"}));
  wait();
  let after = viewer.call(json!({"op":"session"}))["data"].clone();
  assert_eq!(before["workspace"], after["workspace"]);
  viewer.call(json!({"op":"project","action":"open","sequence_id":"first"}));
  wait();
  viewer.call(json!({"op":"mesh","action":"open"}));
  wait();
  viewer.call(json!({"op":"mesh","action":"parameter","id":"curl","strength":1.75}));
  wait();
  let pin = viewer.call(json!({"op":"scene","action":"pin","motion_id":"page","use_preview":true}));
  viewer.call(json!({"op":"test_monitor","control":"mesh-place"}));
  assert_eq!(wait()["open"], false);
  let placed = viewer.call(json!({"op":"scene","action":"list"}));
  let item = &placed["data"]["scene"]["tracks"][0]["placements"][0];
  assert_eq!(item["source"], pin["data"]["source"]);
  assert_eq!(item["source"]["animation"]["strengths"]["curl"], 1.75);
  assert_eq!(placed["state"]["view"]["scene_inspector"], item["id"]);
  assert_eq!(item["end_ms"], placed["data"]["duration_ms"]);
  let id = &item["id"];
  let inspect = json!({"op":"mesh","action":"inspect","placement_id":id});
  let apply = json!({"op":"mesh","action":"apply","placement_id":id});
  let tweak = json!({"op":"mesh","action":"parameter","id":"curl","strength":0.5});
  viewer.call(json!({"op":"seek","tape_ms":120}));
  wait();
  let frame=viewer.call(json!({"op":"scene","action":"sample"}))["data"]["layers"][0]["source"]["frame_index"].clone();
  viewer.call(json!({"op":"test_monitor","control":"scene-animation"}));
  let current = wait();
  assert_eq!(current["placement"]["id"], *id);
  assert_eq!(current["frame"], frame);
  assert_eq!(current["strengths"]["curl"], 1.75);
  viewer.call(json!({"op":"mesh","action":"backdrop","value":"alpha"}));
  wait();
  viewer.call(json!({"op":"mesh","action":"frame_artwork"}));
  assert_eq!(wait()["placement"]["changed"], false);
  viewer.call(tweak.clone());
  assert_eq!(wait()["placement"]["changed"], true);
  viewer.call(json!({"op":"mesh","action":"reset"}));
  assert_eq!(wait()["strengths"]["curl"], 1.75);
  viewer.call(tweak.clone());
  wait();
  viewer.call(json!({"op":"mesh","action":"close"}));
  wait();
  let scene = json!({"op":"scene","action":"list"});
  let kept = viewer.call(scene.clone());
  assert_eq!(kept["data"], placed["data"]);
  assert_eq!(kept["state"]["tape_ms"], 120);
  let click = |control: &str| {
    viewer.call(json!({"op":"test_monitor","control":control}));
    wait()
  };
  viewer.call(inspect.clone());
  assert_eq!(wait()["placement"]["entry_frame"], frame);
  let seek = json!({"op":"mesh","action":"seek","frame":1});
  viewer.call(seek.clone());
  wait();
  assert_eq!(click("mesh-entry")["frame"], frame);
  viewer.call(seek);
  let at = wait()["placement"]["frame_ms"].clone();
  assert!(at.is_number());
  assert_eq!(click("mesh-locate")["open"], false);
  let located = viewer.call(json!({"op":"scene","action":"sample"}));
  assert_eq!(located["state"]["tape_ms"], at);
  assert_eq!(located["data"]["layers"][0]["source"]["frame_index"], 1);
  assert_eq!(viewer.call(scene.clone())["data"], placed["data"]);
  viewer.call(json!({"op":"seek","tape_ms":120}));
  wait();
  viewer.call(inspect.clone());
  wait();
  viewer.call(tweak.clone());
  wait();
  let locate = json!({"op":"mesh","action":"locate","placement_id":id});
  assert_eq!(Viewer::request(&viewer.socket, &locate)["ok"], false);
  assert_eq!(wait()["placement"]["changed"], true);
  viewer.call(apply.clone());
  assert_eq!(wait()["open"], false);
  let updated = viewer.call(scene.clone());
  let tracks = &updated["data"]["scene"]["tracks"];
  assert_eq!(tracks.as_array().unwrap().len(), 1);
  assert_eq!(
    tracks[0]["placements"][0]["source"]["animation"]["strengths"]["curl"],
    0.5
  );
  viewer.call(json!({"op":"undo"}));
  wait();
  assert_eq!(viewer.call(scene.clone())["data"], placed["data"]);

  // An agent may edit the same sequence while a reviewer tests the rig.
  // Retain the independent viewer and reject a conflicting write-back.
  viewer.call(inspect);
  wait();
  viewer.call(tweak);
  wait();
  viewer.call(
    json!({"op":"scene","action":"apply","target_sequence":"first","edits":[
      {"action":"patch","id":id,"patch":{"source":{"animation":{"strengths":{"curl":1.25}}}}}
    ]}),
  );
  assert_eq!(wait()["strengths"]["curl"], 0.5);
  assert_eq!(Viewer::request(&viewer.socket, &apply)["ok"], false);
  let update = wait()["placement"]["sync"].clone();
  assert_eq!(update["status"], "conflict");
  assert_eq!(update["changes"][0]["key"], "strength:curl");
  assert_eq!(update["changes"][0]["base"], 1.75);
  assert_eq!(update["changes"][0]["preview"], 0.5);
  assert_eq!(update["changes"][0]["timeline"], 1.25);
  let mut sync = json!({"op":"mesh","action":"rebase","placement_id":id,"if_sync":update["token"]});
  assert_eq!(Viewer::request(&viewer.socket, &sync)["ok"], false);
  assert_eq!(click("mesh-timeline")["mode"], "timeline");
  let magnified = click("pinch-reference-picture");
  assert_eq!(magnified["zoom"], 2.0);
  assert!(magnified["center"][0].as_f64().unwrap() > 0.5);
  viewer.call(json!({"op":"test_monitor","control":"primary-picture","drag_px":42}));
  assert!(wait()["center"][0].as_f64().unwrap() < magnified["center"][0].as_f64().unwrap());
  assert_eq!(click("mesh-fit")["center"], json!([0.5, 0.5]));
  assert_eq!(wait()["zoom"], 1.0);
  let scene_before = viewer.call(scene.clone())["data"].clone();
  viewer.call(json!({"op":"mesh","action":"parameter","id":"curl","strength":0.25}));
  wait();
  sync["choices"] = json!({"strength:curl":"preview"});
  assert_eq!(Viewer::request(&viewer.socket, &sync)["ok"], false);
  click("mesh-keep-preview");
  let merged = click("mesh-rebase");
  assert_eq!(merged["placement"]["sync"]["status"], "current");
  assert_eq!(merged["strengths"]["curl"], 0.25);
  assert_eq!(merged["mode"], "timeline");
  assert_eq!(merged["frame"], frame);
  assert_eq!(viewer.call(scene.clone())["data"], scene_before);
  let mut apply_and_go = apply;
  apply_and_go["locate"] = json!(true);
  viewer.call(apply_and_go);
  wait();
  assert_eq!(
    viewer.call(scene.clone())["state"]["tape_ms"],
    merged["placement"]["frame_ms"]
  );
  assert_eq!(
    viewer.call(scene.clone())["data"]["scene"]["tracks"][0]["placements"][0]["source"]["animation"]
      ["strengths"]["curl"],
    0.25
  );
  viewer.call(json!({"op":"undo","target_sequence":"first"}));
  wait();
  let current = viewer.call(scene);
  assert_eq!(
    current["data"]["scene"]["tracks"][0]["placements"][0]["source"]["animation"]["strengths"]["curl"],
    1.25
  );
  viewer.call(json!({"op":"undo"}));
  wait();
  viewer.call(json!({"op":"undo"}));
  wait();
  assert_eq!(
    viewer.call(json!({"op":"scene","action":"list"}))["data"]["scene"]["tracks"],
    json!([])
  );
  for (file, bytes) in originals {
    assert_eq!(fs::read(file).unwrap(), bytes);
  }
}
