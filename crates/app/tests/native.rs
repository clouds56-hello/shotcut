#![cfg(feature = "visual-tests")]
//! All native checks use a newly created project and a private, non-activating
//! process. Never accept an existing socket or working file from the environment.
use anyhow::{Context, Result, bail, ensure};
use review_agent::transport::call;
use serde_json::{Value, json};
#[cfg(windows)]
#[path = "../../../tools/fixtures/smb.rs"]
mod smb_fixture;
#[cfg(windows)]
#[path = "../../../tools/fixtures/storage.rs"]
mod storage_fixture;

use std::{
  fs,
  path::{Path, PathBuf},
  process::{Child, Command},
  thread,
  time::{Duration, Instant},
};

fn fixture_path(temp: &tempfile::TempDir) -> Result<PathBuf> {
  let dir = temp.path().canonicalize()?;
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  }
  Ok(dir)
}

struct Hidden {
  child: Child,
  socket: PathBuf,
  out: PathBuf,
}
impl Drop for Hidden {
  fn drop(&mut self) {
    if self.child.try_wait().ok().flatten().is_none() {
      let _ = self.child.kill();
    }
    let _ = self.child.wait();
  }
}
impl Hidden {
  /// Cargo can replace the executable between private launches, for
  /// example when installing a build without visual test support. Pin
  /// this run's binary next to its captures, once per test process.
  fn command(out: &Path) -> Command {
    static PROGRAM: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let executable = PROGRAM.get_or_init(|| {
      let source = env!("CARGO_BIN_EXE_clip-review-v2");
      let program = out.join(format!(".test-viewer{}", std::env::consts::EXE_SUFFIX));
      if fs::hard_link(source, &program).is_err() {
        fs::copy(source, &program).expect("keep the selected native test executable");
      }
      program
    });
    Command::new(executable)
  }

  fn open(dir: &Path, project: &Path, width: u32, height: u32, out: &Path) -> Result<Self> {
    let mut command = Self::command(out);
    command
      .arg("--project")
      .arg(project.join("first-light.review"))
      .arg("--working")
      .arg(project.join("take.changes"));
    Self::launch(command, dir, width, height, out)
  }

  fn launch(mut command: Command, dir: &Path, width: u32, height: u32, out: &Path) -> Result<Self> {
    let socket = dir.join(format!("r{width}"));
    #[cfg(windows)]
    {
      use std::os::windows::process::CommandExt;
      command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let child = command
      .arg("--offscreen")
      .arg("--no-activate")
      .arg("--agent-socket")
      .arg(&socket)
      .arg("--width")
      .arg(width.to_string())
      .arg("--height")
      .arg(height.to_string())
      .spawn()?;
    let mut app = Self {
      child,
      socket,
      out: out.to_path_buf(),
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    // A Windows named pipe has no filesystem node.
    while if cfg!(windows) {
      app.view().is_err()
    } else {
      !app.socket.exists()
    } {
      if let Some(status) = app.child.try_wait()? {
        bail!("initialization failed ({status})")
      }
      ensure!(Instant::now() < deadline, "no private socket");
      thread::sleep(Duration::from_millis(25));
    }
    app.wait(|v| v["ready"] == true && v["pending"] == 0 && v["waveform_pending"] == false)?;
    Ok(app)
  }
  fn send(&self, op: Value) -> Result<Value> {
    let response = call(&self.socket, &serde_json::to_vec(&op)?)
      .with_context(|| format!("private viewer request failed for {}", op["op"]))?;
    ensure!(response.ok, "{op}: {:?}", response.error);
    let data = response.data.context("empty response")?;
    if data.get("active").is_some() {
      ensure!(
        data["active"] == false && data["visible"] == false,
        "window activated: {data}"
      );
    }
    Ok(data)
  }
  fn view(&self) -> Result<Value> {
    let data = self.send(json!({"op":"view"}))?;
    ensure!(data["offscreen"] == true, "wrong test process");
    Ok(data)
  }
  fn wait(&self, until: impl Fn(&Value) -> bool) -> Result<Value> {
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
      let v = self.view()?;
      if until(&v) {
        return Ok(v);
      }
      ensure!(Instant::now() < deadline, "view did not settle: {v}");
      thread::sleep(Duration::from_millis(22));
    }
  }
  fn ready(&self) -> Result<Value> {
    let v =
      self.wait(|v| v["ready"] == true && v["pending"] == 0 && v["waveform_pending"] == false)?;
    ensure!(
      v["error"].is_null() && v["audio_warning"].is_null(),
      "preview failed: {v}"
    );
    Ok(v)
  }
  /// macOS can shorten a hidden window to fit the current display. Use the
  /// actual inspector size and on-screen links, including for a folded group.
  fn reveal_inspector(&self, key: &str) -> Result<()> {
    let x = self.view()?["width"].as_f64().context("window width")? - 106.;
    let scroll = |delta: f32| self.send(json!({"op":"scroll_test","at":[x,228],"delta":delta}));
    scroll(8000.)?;
    for _ in 0..40 {
      if self.view()?["inspector_rows"]["links"][key].is_array() {
        return Ok(());
      }
      scroll(-154.)?;
    }
    bail!("Missing inspector control {key}")
  }
  fn click_inspector(&self, key: &str) -> Result<Value> {
    self.reveal_inspector(key)?;
    self.click_control(key)
  }
  fn press_control(&self, key: &str) -> Result<()> {
    self
      .wait(|v| v["inspector_rows"]["links"][key].is_array())
      .with_context(|| format!("Missing visible control {key}"))?;
    self.send(json!({"op":"pointer_test","from":key}))?;
    Ok(())
  }
  fn click_control(&self, key: &str) -> Result<Value> {
    self.press_control(key)?;
    self.ready()
  }
  fn capture(&self, label: &str) -> Result<image::RgbImage> {
    self.ready()?;
    self.readback(label)
  }
  /// A decoded picture can be ready one event before GPUI prepaint
  /// publishes its control positions. Read the layout of a painted frame.
  fn capture_layout(&self, label: &str) -> Result<Value> {
    self.capture(label)?;
    self.view()
  }
  fn readback(&self, label: &str) -> Result<image::RgbImage> {
    let frame = self.send(json!({"op":"window_frame"}))?;
    let path = self
      .socket
      .parent()
      .unwrap()
      .join(frame["file"].as_str().unwrap());
    let image = image::open(&path)?.into_rgb8();
    ensure!(
      image.width() >= 840 && image.height() >= 500,
      "invalid readback {:?}",
      image.dimensions()
    );
    fs::copy(path, self.out.join(format!("{label}.png")))?;
    Ok(image)
  }
  fn quit(mut self) -> Result<()> {
    self.send(json!({"op":"quit_test"}))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
      if let Some(status) = self.child.try_wait()? {
        ensure!(status.success(), "viewer failed during shutdown ({status})");
        return Ok(());
      }
      ensure!(Instant::now() < deadline, "viewer did not close");
      thread::sleep(Duration::from_millis(15));
    }
  }
}
fn fixture(label: &str, width: u32, height: u32) -> Result<(tempfile::TempDir, PathBuf, Hidden)> {
  let tmp = tempfile::tempdir()?;
  let dir = fixture_path(&tmp)?;
  let out = capture_directory(label)?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let app = Hidden::open(&dir, &project, width, height, &out)?;
  Ok((tmp, project, app))
}

fn documents(project: &Path) -> Result<[Vec<u8>; 2]> {
  Ok([
    fs::read(project.join("first-light.review"))?,
    fs::read(project.join("take.changes"))?,
  ])
}

fn seek(ticks: u64, scale: u32) -> Value {
  json!({"op":"seek","at":{"ticks":ticks,"scale":scale}})
}
fn monitor_distance(a: &image::RgbImage, b: &image::RgbImage) -> f64 {
  let mut sum = 0.;
  let mut n = 0;
  for y in (125..530).step_by(2) {
    for x in (283..1070).step_by(2) {
      for c in 0..3 {
        sum += f64::from(a.get_pixel(x, y)[c].abs_diff(b.get_pixel(x, y)[c]));
        n += 1;
      }
    }
  }
  sum / f64::from(n)
}

fn red_pixels(image: &image::RgbImage) -> usize {
  image
    .pixels()
    .filter(|p| p[0] > 150 && p[1] < 90 && p[2] < 100)
    .count()
}

#[test]
fn review_in_one_hidden_monitor_and_follow_agent_changes() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = fixture_path(&tmp)?;
  let out = capture_directory("review")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let working = project.join("take.changes");
  let history = project.join("first-light.review");
  let initial = (fs::read(&working)?, fs::read(&history)?);
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let status = app.ready()?;
  // Only the current collection needs midpoint pictures. Shot strips
  // are sampled independently at the displayed times in every collection.
  assert_eq!(status["scope"], "assets");
  assert_eq!(
    status["tile_ids"],
    json!([
      "cabin", "cables", "clouds", "forest", "peaks", "ridge", "sky"
    ])
  );
  for (scope, tiles) in [
    ("clips", json!(["summit"])),
    ("scenes", json!(["crossing"])),
    ("shots", json!(["detail", "opening", "wide"])),
    ("assets", status["tile_ids"].clone()),
  ] {
    let selected = app.click_control(&format!("scope-{scope}"))?;
    assert_eq!(selected["scope"], scope);
    assert_eq!(selected["tile_ids"], tiles);
    for key in ["token", "at", "sequence", "strip", "placement"] {
      assert_eq!(selected[key], status[key], "{scope} changed {key}");
    }
  }
  assert_eq!(status["waveform"], 1100);
  ensure!(status["strip"].as_u64().unwrap_or_default() > 8);
  let token = status["token"].clone();
  app.send(json!({"op":"focus"}))?;
  app.capture("opening")?;
  // Follow the current instant through the shot and the clip's in point.
  app.send(seek(1, 1))?;
  app.ready()?;
  let selection = app.click_control("input")?;
  assert_eq!(selection["source"], "summit");
  assert_eq!(selection["at"], json!({"ticks":1,"scale":1}));
  app.press_control("clip-original")?;
  let original = app.ready()?;
  assert_eq!(original["source"], "ridge");
  assert_eq!(original["at"], json!({"ticks":5,"scale":4}));
  assert_eq!(original["sequence_at"], selection["sequence_at"]);
  assert_eq!(original["sample_at"], json!({"ticks":5,"scale":4}));
  for key in ["right", "left"] {
    app.send(json!({"op":"key_test","key":key}))?;
    let stepped = app.ready()?;
    let expected = if key == "right" {
      json!({"ticks":31,"scale":24})
    } else {
      original["at"].clone()
    };
    assert_eq!(stepped["at"], expected);
    assert_eq!(stepped["sample_at"], expected);
  }
  app.capture("mapped-source")?;
  let mapped = app.send(json!({"op":"occurrences","id":"ridge"}))?;
  assert_eq!(mapped[0]["offset"], json!({"ticks":1,"scale":4}));
  let linked = app.click_control("occurrence-0")?;
  assert_eq!(linked["source"], Value::Null);
  assert_eq!(linked["at"], selection["sequence_at"]);
  // Exercise real hit-testing and key bindings in the hidden GPUI scene.
  let w = status["width"].as_f64().unwrap();
  let shots = &linked["inspector_rows"]["links"]["timeline-shots"];
  app.send(json!({"op":"pointer_test","from":[w*0.51,shots[1]]}))?;
  assert_eq!(app.ready()?["placement"], "valley");
  app.send(json!({"op":"key_test","key":"3"}))?;
  let from = app.ready()?;
  assert_eq!(from["mode"], "scene");
  app.send(json!({"op":"pointer_test","from":[w*0.46,245.],"to":[w*0.56,280.]}))?;
  let to = app.ready()?;
  ensure!(
    to["observer"]["yaw"].as_f64().unwrap() < from["observer"]["yaw"].as_f64().unwrap() - 7.
      && to["observer"]["pitch"].as_f64().unwrap()
        > from["observer"]["pitch"].as_f64().unwrap() + 3.,
    "orbit did not follow the drag"
  );
  app.send(json!({"op":"key_test","key":"escape"}))?;
  app.send(json!({"op":"key_test","key":"1"}))?;
  let parked = app.ready()?;
  assert_eq!(parked["mode"], "camera");
  app.press_control("scope-clips")?;
  assert_eq!(app.ready()?["scope"], "clips");
  app.press_control("source-row-summit")?;
  assert_eq!(app.ready()?["source"], "summit");
  app.send(json!({"op":"step","forward":false}))?;
  assert_eq!(app.ready()?["at"], json!({"ticks":0,"scale":1}));
  app.send(seek(59, 24))?;
  app.ready()?;
  app.send(json!({"op":"step","forward":true}))?;
  assert_eq!(app.ready()?["at"], json!({"ticks":59,"scale":24}));
  let track = &app.view()?["inspector_rows"]["links"]["source-scrubber"][1];
  app.send(json!({"op":"pointer_test","from":[w*0.27,track],"to":[w*0.61,track]}))?;
  let scrubbed = app.ready()?;
  assert_eq!(scrubbed["sequence_at"], parked["at"]);
  ensure!(
    scrubbed["at"]["ticks"] != 0,
    "source scrub missed: {scrubbed}"
  );
  app.send(json!({"op":"key_test","key":"escape"}))?;
  assert_eq!(app.ready()?["source"], Value::Null);
  app.press_control("scope-assets")?;
  assert_eq!(app.ready()?["scope"], "assets");
  app.send(seek(5, 1))?;
  let wide = app.capture("wide")?;
  ensure!(
    app.ready()?["strip"].as_u64().unwrap_or_default() >= 7,
    "a shot strip should contain multiple real frames"
  );
  // Inspector pictures must survive eviction of the library working set.
  app.send(json!({"op":"library_panel","open":false}))?;
  let isolated = app.capture("inspector")?;
  let cabin = |im: &image::RgbImage| image::imageops::crop_imm(im, 1122, 360, 53, 240).to_image();
  ensure!(
    red_pixels(&cabin(&wide)) > 10 && cabin(&wide) == cabin(&isolated),
    "layer pictures depend on the open library"
  );
  // The number of painting rows depends on the viewport and which
  // camera controls apply. Track their identities across the panel swap.
  let before = app.ready()?;
  let rows = &before["inspector_rows"];
  let samples = &rows["samples"];
  ensure!(
    samples
      .as_array()
      .is_some_and(|s| s.iter().any(|t| t["id"] == "cabin"))
  );
  assert_eq!(rows["visible"], rows["ready"]);
  assert_eq!(before["tiles"], rows["visible"]);
  app.send(json!({"op":"history_panel","open":true}))?;
  app.send(json!({"op":"window_frame"}))?;
  app.wait(|v| {
    v["history_panel"] == true && v["tiles"] == 0 && v["inspector_rows"]["visible"] == 0
  })?;
  app.send(json!({"op":"history_panel","open":false}))?;
  app.send(json!({"op":"window_frame"}))?;
  app.wait(|v| {
    v["history_panel"] == false
      && v["pending"] == 0
      && v["tiles"] == before["tiles"]
      && v["inspector_rows"]["ready"] == rows["visible"]
      && v["inspector_rows"]["samples"] == *samples
  })?;
  ensure!(cabin(&app.capture("restored-inspector")?) == cabin(&wide));
  app.send(json!({"op":"library_panel","open":true}))?;
  app.send(json!({"op":"timeline","zoom":2.0,"start":0.27}))?;
  app.capture("zoom")?;
  app.send(json!({"op":"timeline","zoom":1.0,"start":0.0}))?;
  app.send(json!({"op":"mode","mode":"canvas"}))?;
  let canvas = app.capture("canvas")?;
  assert!(wide.as_raw() != canvas.as_raw());
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.capture("scene")?;
  app.send(json!({"op":"orbit","yaw":-34.0,"pitch":-16.0,"zoom":1.1}))?;
  app.capture("orbit")?;
  app.send(json!({"op":"mode","mode":"camera"}))?;
  app.send(json!({"op":"preview_layer","scene":"crossing","layer":"cabin","mode":"hidden"}))?;
  let hidden = app.capture("without-cabin")?;
  ensure!(
    red_pixels(&wide) > red_pixels(&hidden) + 1000,
    "cabin not visible in the GPUI monitor"
  );
  app.send(json!({"op":"reset_preview"}))?;
  app.send(seek(7, 1))?;
  let detail = app.capture("detail")?;
  ensure!(
    red_pixels(&detail) > red_pixels(&wide),
    "the close shot did not update"
  );
  let log = app.send(json!({"op":"history"}))?;
  app.send(json!({"op":"compare","revision":log["checkpoints"]["assembly"]}))?;
  app.send(json!({"op":"history_panel","open":true}))?;
  let pair = app.capture("compare")?;
  ensure!(
    app.view()?["sides"] == 2 && red_pixels(&pair) > 2000,
    "both pictures must be present"
  );
  app.send(json!({"op":"compare","revision":null}))?;
  app.send(json!({"op":"history_panel","open":false}))?;
  for id in ["cabin", "summit", "bells", "ride", "crossing"] {
    app.send(json!({"op":"select_source","id":id}))?;
    app.capture(id)?;
  }
  app.send(json!({"op":"select_source","id":null}))?;
  assert_eq!(app.view()?["at"], json!({"ticks":7,"scale":1}));
  app.send(seek(5, 2))?;
  let first = app.ready()?;
  assert_eq!(first["placement"], "valley");
  app.send(json!({"op":"step","forward":false}))?;
  assert_eq!(app.ready()?["placement"], "dawn");
  app.send(seek(9, 4))?;
  app.send(json!({"op":"play"}))?;
  let first = app.wait(|v| {
    v["placement"] == "valley"
      && v["audio_clock"] == true
      && v["audio_peak"].as_f64().unwrap_or_default() > 0.01
  })?;
  let mut count = first["presented"].as_u64().unwrap();
  for mode in ["canvas", "scene", "camera"] {
    app.send(json!({"op":"mode","mode":mode}))?;
    let state =
      app.wait(|v| v["presented"].as_u64().unwrap_or_default() > count + 3 && v["mode"] == mode)?;
    ensure!(
      state["playing"] == true && state["audio_clock"] == true,
      "{state}"
    );
    count = state["presented"].as_u64().unwrap();
  }
  app.send(json!({"op":"pause"}))?;
  let stopped = app.ready()?;
  assert_eq!(stopped["token"], token);
  ensure!(
    stopped["prefetched"].as_u64().unwrap_or_default() > 0,
    "no lookahead frame was used"
  );
  assert!(
    initial.0 == fs::read(&working)? && initial.1 == fs::read(&history)?,
    "review changed a document"
  );
  app.send(seek(7, 1))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  let before = app.ready()?;
  let next = app.send(json!({"op":"apply","token":token,"edits":[
    {"op":"reorder","id":"film","order":["passengers","valley","dawn"]},
    {"op":"set_camera","id":"detail","camera":{"zoom":1.3}},
    {"op":"rename","id":"opening","name":"A different shot"}
  ]}))?;
  let changed = app.wait(|v| v["token"] == next["token"] && v["ready"] == true)?;
  assert_eq!(changed["mode"], before["mode"]);
  assert_eq!(changed["observer"], before["observer"]);
  assert_eq!(changed["placement"], "passengers");
  assert_eq!(changed["at"], json!({"ticks":1,"scale":1}));
  assert_eq!(changed["local"], before["local"]);
  app.capture("live-edit")?;
  let external = review_store::WorkingCopy::open(&working)?;
  let previous = external.undo(external.status()?.token, review_store::Actor::Agent)?;
  app.wait(|v| {
    v["token"] == json!(previous.status.token) && v["at"] == json!({"ticks":7,"scale":1})
  })?;
  // A failed picker result does not detach the agent. An explicit successful
  // open moves all four surfaces and subsequent requests to the chosen copy.
  let saved = app.send(json!({"op":"status"}))?;
  fs::write(project.join("invalid.changes"), b"unreadable")?;
  assert!(
    app
      .send(json!({"op":"open_test","file":"invalid.changes"}))
      .is_err()
  );
  assert_eq!(app.send(json!({"op":"status"}))?, saved);
  let versions = review_store::History::open(&history)?;
  let assembly = versions.info()?.checkpoints[&"assembly".parse().unwrap()];
  let other = versions.checkout(assembly, project.join("alternative.changes"))?;
  app.send(json!({"op":"open_test","file":"alternative.changes"}))?;
  let opened = app.ready()?;
  assert_eq!(opened["base"], json!(assembly));
  assert_eq!(opened["placement"], "dawn");
  assert_eq!(opened["token"], json!(other.status()?.token));
  assert_eq!(app.send(json!({"op":"status"}))?["token"], opened["token"]);
  let rejected = call(
    &app.socket,
    &serde_json::to_vec(&json!({"op":"undo","token":saved["token"]}))?,
  )?;
  assert_eq!(rejected.error.unwrap()["code"], "stale_working_copy");
  assert_eq!(json!(external.status()?.token), saved["token"]);

  // Independent history edits must be visible without a new working token.
  versions.checkpoint(&"alt-check".parse().unwrap(), assembly)?;
  versions.branch(&"variation".parse().unwrap(), assembly)?;
  let fresh = app.wait(|v| v["base_label"] == "alt-check" && v["branch_count"] == 2)?;
  assert_eq!(fresh["token"], opened["token"]);
  assert_eq!(fresh["presented"], opened["presented"]);
  let parked = project.join("parked.review");
  fs::rename(&history, &parked)?;
  let detached = app.wait(|v| v["history_connected"] == false)?;
  assert_eq!(detached["at"], opened["at"]);
  let foreign = review_store::History::create(&history)?;
  let foreign_head = foreign.head(&"main".parse().unwrap())?;
  assert!(
    app
      .send(json!({"op":"compare","revision":foreign_head}))
      .is_err()
  );
  // The working file and clock remain usable when history is disconnected.
  app.send(seek(3, 1))?;
  app.ready()?;
  app.send(json!({"op":"play"}))?;
  let running = app.wait(|v| {
    v["playing"] == true
      && v["audio_clock"] == true
      && v["prefetched"].as_u64().unwrap_or_default() > 2
  })?;
  let named = app.send(json!({"op":"apply","token":opened["token"],"edits":[
    {"op":"rename","id":"ridge","name":"Dawn light"}
  ]}))?;
  let renamed = app.wait(|v| v["token"] == named["token"])?;
  assert_eq!(renamed["clock_generation"], running["clock_generation"]);
  assert_eq!(renamed["history_connected"], false);
  fs::rename(&history, project.join("other.review"))?;
  fs::rename(&parked, &history)?;
  let updated = app.send(json!({"op":"apply","token":named["token"],"edits":[
    {"op":"set_camera","id":"wide","camera":{"zoom":1.25}}
  ]}))?;
  let playing = app.wait(|v| {
    v["token"] == updated["token"] && v["history_connected"] == true && v["ready"] == true
  })?;
  assert_eq!(playing["clock_generation"], running["clock_generation"]);
  assert_eq!(playing["playing"], true);
  assert_eq!(playing["audio_clock"], true);
  app.send(json!({"op":"pause"}))?;
  // Scroll through a collection larger than a single thumbnail cache.
  // The last rows have distinctive red pictures for the pixel check.
  let many: Vec<_> = (1..=204)
    .map(|i| {
      json!({"op":"create","id":format!("turn-{i:03}"),"name":format!("Turn {i:03}"),
      "object":{"kind":"clip","source":if i >= 190 {"cabin"} else {"ridge"},
        "span":{"start":{"ticks":i,"scale":100},"duration":{"ticks":1,"scale":2}}}})
    })
    .collect();
  let applied = app.send(json!({"op":"apply","token":updated["token"],"edits":many}))?;
  app.wait(|v| v["token"] == applied["token"])?;
  let saved_other = fs::read(project.join("alternative.changes"))?;
  app.press_control("scope-clips")?;
  let top = app.ready()?;
  assert_eq!(top["library_size"], 205);
  assert_eq!(top["library_start"], 0);
  app.send(json!({"op":"scroll_test","at":[80,225],"delta":-15500.0}))?;
  let bottom = app.wait(|v| v["library_end"] == 205 && v["pending"] == 0)?;
  ensure!(
    bottom["tiles"].as_u64().unwrap() < 50,
    "previews grew with the entire library"
  );
  let list = app.capture("many-clips")?;
  let rows = image::imageops::crop_imm(&list, 8, 115, 86, 420).to_image();
  ensure!(red_pixels(&rows) > 400, "last clip pictures missing");
  app.press_control("source-row-turn-204")?;
  assert_eq!(app.ready()?["source"], "turn-204");
  app.press_control("scope-assets")?;
  assert_eq!(app.ready()?["library_start"], 0);
  app.press_control("scope-clips")?;
  let returned = app.ready()?;
  assert_eq!(returned["library_end"], 205);
  assert_eq!(returned["source"], "turn-204");
  assert!(saved_other == fs::read(project.join("alternative.changes"))?);
  let nested=app.send(json!({"op":"apply","token":returned["token"],"edits":[
    {"op":"create","id":"virtual","name":"Cabin detail","object":{"kind":"clip","source":"wide","span":{"start":{"ticks":1,"scale":2},"duration":{"ticks":1,"scale":1}}}},
    {"op":"create","id":"reuse","name":"Reframed","object":{"kind":"shot","source":"virtual","size":{"width":1280,"height":720},"duration":{"ticks":1,"scale":1}}},
    {"op":"create","id":"film-two","name":"Second cut","object":{"kind":"sequence","size":{"width":1280,"height":720},"frame_duration":{"ticks":1,"scale":24},"shots":[{"id":"repeated","shot":"reuse"}]}}
  ]}))?;
  app.wait(|v| v["token"] == nested["token"])?;
  app.send(json!({"op":"inspect_input","id":"virtual","at":{"ticks":1,"scale":4}}))?;
  app.ready()?;
  app.press_control("clip-original")?;
  let filmed = app.ready()?;
  assert_eq!(filmed["source"], "wide");
  assert_eq!(filmed["at"], json!({"ticks":3,"scale":4}));
  assert_eq!(filmed["occurrences"], 2);
  app.send(json!({"op":"visit","sequence":"film-two","at":{"ticks":1,"scale":4}}))?;
  let other_cut = app.ready()?;
  assert_eq!(other_cut["placement"], "repeated");
  assert_eq!(other_cut["source"], Value::Null);
  assert_eq!(other_cut["token"], nested["token"]);
  check_offscreen_uses(&app, &nested["token"])?;
  app.quit()?;
  let small = Hidden::open(&dir, &project, 860, 560, &out)?;
  small.send(seek(5, 1))?;
  small.capture("small")?;
  small.send(json!({"op":"mode","mode":"scene"}))?;
  small.capture("small-scene")?;
  small.quit()?;
  Ok(())
}

fn check_offscreen_uses(app: &Hidden, token: &Value) -> Result<()> {
  // None of these referenced shots are on the current sequence.
  let mut edits = Vec::new();
  let mut placements = Vec::new();
  for i in 0..60 {
    let id = format!("view-{i:02}");
    edits.push(json!({
      "op":"create","id":id,"name":format!("Lift {i:02}"),
      "object":{"kind":"shot","source":"cabin","size":{"width":1280,"height":720},
        "duration":{"ticks":1,"scale":1}}
    }));
    placements.push(json!({"id":id,"shot":id}));
  }
  edits.push(json!({
    "op":"create","id":"later","name":"Many views",
    "object":{"kind":"sequence","size":{"width":1280,"height":720},
      "frame_duration":{"ticks":1,"scale":24},"shots":placements}
  }));
  let latest = app.send(json!({"op":"apply","token":token,"edits":edits}))?;
  app.wait(|v| v["token"] == latest["token"])?;
  app.send(json!({"op":"library_panel","open":false}))?;
  app.send(json!({"op":"select_source","id":"cabin"}))?;
  app.ready()?;
  for key in ["space", "left", "right"] {
    app.send(json!({"op":"key_test","key":key}))?;
    let still = app.ready()?;
    assert_eq!(still["playing"], false);
    assert_eq!(still["at"], json!({"ticks":0,"scale":1}));
    assert_eq!(still["token"], latest["token"]);
  }
  app.send(json!({"op":"window_frame"}))?;
  let visible = |v: &Value| {
    v["inspector_rows"]["ready"].as_u64().unwrap() >= 4
      && v["inspector_rows"]["ready"] == v["inspector_rows"]["visible"]
      && v["pending"] == 0
  };
  app.press_control("jump-uses")?;
  let top = app.wait(visible)?;
  let bounded = |v: &Value| {
    v["tiles"].as_u64().unwrap() + v["strip"].as_u64().unwrap() < 40
      && v["inspector_rows"]["visible"].as_u64().unwrap() < 16
  };
  ensure!(top["occurrences"].as_u64().unwrap() >= 60);
  ensure!(bounded(&top), "offscreen uses decoded: {top}");
  app.send(json!({"op":"scroll_test","at":[1230,340],"delta":-5000.0}))?;
  app.send(json!({"op":"window_frame"}))?;
  let bottom = app.wait(visible)?;
  ensure!(bounded(&bottom), "old uses retained: {bottom}");
  let picture = app.capture("other-sequence")?;
  let rows = image::imageops::crop_imm(&picture, 1128, 130, 64, 480).to_image();
  ensure!(red_pixels(&rows) > 700, "referenced shot pictures missing");
  let last = bottom["occurrences"].as_u64().unwrap() - 1;
  let visit = app.click_control(&format!("occurrence-{last}"))?;
  ensure!(
    visit["placement"] == "view-59",
    "wrong referenced shot: {visit}"
  );
  assert_eq!(visit["token"], latest["token"]);
  Ok(())
}

fn capture_directory(label: &str) -> Result<PathBuf> {
  let folder = format!("{label}-{}", uuid::Uuid::new_v4());
  let target = Path::new(env!("CARGO_BIN_EXE_clip-review-v2"))
    .ancestors()
    .nth(2)
    .context("missing target directory")?;
  let out = target.join("native-checks").join(&folder);
  fs::create_dir_all(&out)?;
  eprintln!("Capture directory: target/native-checks/{folder}");
  Ok(out)
}

#[test]
fn compare_timed_sources_and_audition_only_one_side() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = fixture_path(&tmp)?;
  let out = capture_directory("plots")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let start = app.ready()?;
  let clip = |seconds| {
    json!({"kind":"clip","source":"bells","span":{
      "start":{"ticks":0,"scale":1},"duration":{"ticks":seconds,"scale":1}
    }})
  };
  let create = app.send(json!({"op":"apply","token":start["token"],"edits":[
    {"op":"create","id":"chime","name":"Opening bells","object":clip(2)}
  ]}))?;
  let saved = app.send(
    json!({"op":"publish","token":create["token"],"branch":"main","message":"Short bells"}),
  )?;
  let mut ride = app.send(json!({"op":"object","id":"ride"}))?["object"].clone();
  ride["channels"][0]["keys"][0]["value"] = json!(-50.);
  ride["channels"][0]["keys"][0]["easing"] = json!("hold");
  ride["channels"].as_array_mut().unwrap().swap(0, 1);
  let changed = app.send(json!({"op":"apply","token":saved["token"],"edits":[
    {"op":"replace","id":"chime","object":clip(6)},
    {"op":"replace","id":"ride","object":ride}
  ]}))?;
  app.wait(|v| v["token"] == changed["token"] && v["revision_count"] != start["revision_count"])?;
  let working = fs::read(project.join("take.changes"))?;
  let history = fs::read(project.join("first-light.review"))?;
  app.send(json!({"op":"select_source","id":"chime"}))?;
  app.send(json!({"op":"compare","revision":start["base"]}))?;
  let missing = app.ready()?;
  assert_eq!(missing["sides"], 2);
  assert_eq!(missing["audition"], Value::Null);
  assert_eq!(missing["a_gap"], "no_source");
  assert!(missing["comparison_error"].is_null() && missing["shown_a_at"].is_null());
  assert_eq!(missing["shown_compare_input"]["id"], "bells");
  ensure!(app.send(json!({"op":"audition","side":"a"})).is_err());
  app.capture("absent-audio")?;
  app.send(json!({"op":"compare","revision":saved["base"]}))?;
  app.send(seek(3, 1))?;
  let wave = app.ready()?;
  assert_eq!(wave["sides"], 2);
  assert_eq!(wave["audition"], "b");
  assert_eq!(wave["source_waveform"], 1100);
  assert_eq!(wave["reference_waveform"], 1100);
  assert_eq!(wave["a_gap"], "end");
  assert!(wave["comparison_error"].is_null() && wave["shown_a_at"].is_null());
  assert_eq!(wave["shown_b_at"], wave["at"]);
  let paired = app.capture("compare-audio")?;
  let blue = |x| {
    image::imageops::crop_imm(&paired, x, 175, 105, 320)
      .to_image()
      .pixels()
      .filter(|p| p[2] > 160 && p[2].saturating_sub(p[0]) > 45)
      .count()
  };
  ensure!(
    blue(293) > 800 && blue(526) < 10 && blue(950) > 800,
    "waveform lengths do not match"
  );
  app.click_control("listen-a")?;
  ensure!(app.view()?["audition"] == "a", "speaker control missed");
  app.send(json!({"op":"play"}))?;
  let quiet = app.wait(|v| v["audio_clock"] == true && v["at"] != wave["at"])?;
  assert_eq!(quiet["audition"], "a");
  assert_eq!(quiet["audio_peak"], 0.);
  let audible = app.send(json!({"op":"audition","side":"b"}))?;
  assert_eq!(audible["playing"], true);
  assert_ne!(audible["clock_generation"], quiet["clock_generation"]);
  assert_ne!(audible["at"]["ticks"], 0);
  app.wait(|v| v["audio_clock"] == true && v["audio_peak"].as_f64().unwrap() > 0.01)?;
  app.send(json!({"op":"pause"}))?;
  app.send(json!({"op":"audition","side":"a"}))?;
  app.send(json!({"op":"select_source","id":"ride"}))?;
  app.send(seek(3, 1))?;
  let graph = app.ready()?;
  assert_eq!(graph["sides"], 2);
  assert!(graph["audition"].is_null() && graph["comparison_error"].is_null());
  assert_eq!(graph["reference_waveform"], 0);
  assert_eq!(graph["source_waveform"], 0);
  let comparison = app.capture("compare-motion")?;
  let x_trace = |left| image::imageops::crop_imm(&comparison, left, 295, 370, 105).to_image();
  let ramp = x_trace(288);
  let hold = x_trace(714);
  let blue_in_row = |img: &image::RgbImage| {
    img
      .rows()
      .map(|row| {
        row
          .filter(|p| p[2] > 145 && p[2].saturating_sub(p[0]) > 40)
          .count()
      })
      .max()
      .unwrap()
  };
  ensure!(
    blue_in_row(&ramp) < 45 && blue_in_row(&hold) > 200,
    "hold and ramp overlap"
  );
  app.send(json!({"op":"play"}))?;
  let playing = app.wait(|v| v["at"] != graph["at"] && v["playing"] == true)?;
  assert_eq!(playing["sides"], 2);
  app.send(json!({"op":"pause"}))?;
  app.send(seek(3, 1))?;
  app.send(json!({"op":"key_test","key":"b"}))?;
  let single = app.ready()?;
  assert_eq!(single["sides"], 1);
  assert_eq!(single["token"], changed["token"]);
  assert_eq!(single["at"], graph["at"]);
  ensure!(working == fs::read(project.join("take.changes"))?);
  ensure!(history == fs::read(project.join("first-light.review"))?);
  app.quit()
}

#[path = "native/alternatives.rs"]
mod alternatives;
#[path = "native/find.rs"]
mod find;
#[path = "native/gestures.rs"]
mod gestures;
#[path = "native/imports.rs"]
mod imports;
#[path = "native/media_files.rs"]
mod media_files;
#[path = "native/navigation.rs"]
mod navigation;
#[path = "native/orbit.rs"]
mod orbit;
#[path = "native/order.rs"]
mod order;
#[path = "native/renders.rs"]
mod renders;
#[path = "native/shortlist.rs"]
mod shortlist;

#[path = "native/folders.rs"]
mod folders;

#[path = "native/operations.rs"]
mod operations;
#[path = "native/transitions.rs"]
mod transitions;

#[path = "native/finishing.rs"]
mod finishing;

#[path = "native/isolation.rs"]
mod isolation;
#[path = "native/parts.rs"]
mod parts;
#[path = "native/rig.rs"]
mod rig;
#[path = "native/trails.rs"]
mod trails;

#[path = "native/optics.rs"]
mod optics;

#[path = "native/shot_original.rs"]
mod shot_original;
#[path = "native/source_views.rs"]
mod source_views;

#[path = "native/spatial.rs"]
mod spatial;

#[path = "native/update.rs"]
mod update;

#[path = "native/comparison.rs"]
mod comparison;

#[path = "native/readout.rs"]
mod readout;
#[path = "native/repeat.rs"]
mod repeat;
#[path = "native/retime.rs"]
mod retime;
#[path = "native/viewport.rs"]
mod viewport;

#[path = "native/mix.rs"]
mod mix;

#[path = "native/cinema.rs"]
mod cinema;
#[path = "native/color.rs"]
mod color;
#[path = "native/delivery.rs"]
mod delivery;

#[path = "native/trace.rs"]
mod trace;

#[path = "native/detail.rs"]
mod detail;
#[path = "native/proxies.rs"]
mod proxies;

#[path = "native/frame_inputs.rs"]
mod frame_inputs;
#[path = "native/framing.rs"]
mod framing;
#[path = "native/handoff.rs"]
mod handoff;
#[path = "native/open.rs"]
mod open;

#[path = "native/scene_lanes.rs"]
mod scene_lanes;

#[path = "native/discussion.rs"]
mod discussion;
