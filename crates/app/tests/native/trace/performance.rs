//! Reproducible, intentionally separate from the functional checks.
//! The temporary 4K recording is never part of an installed project.
use super::*;
use review_agent::Session;
use review_core::Time;

fn direct(session: &Session, req: Value) -> Result<Value> {
  let response = session.respond(&serde_json::to_vec(&req)?);
  ensure!(response.ok, "{:?}", response.error);
  response.data.context("missing response")
}

fn source(dir: &Path) -> Result<()> {
  fs::create_dir(dir)?;
  let generated = Command::new("ffmpeg")
    .args([
      "-nostdin",
      "-v",
      "error",
      "-f",
      "lavfi",
      "-i",
      "testsrc2=size=3840x2160:rate=60:duration=8",
      "-c:v",
      "libx264",
      "-threads",
      "4",
      "-pix_fmt",
      "yuv420p",
      "-g",
      "60",
      "-preset",
      "ultrafast",
      "-crf",
      "20",
    ])
    .arg(dir.join("pattern.mp4"))
    .status()?;
  ensure!(generated.success(), "generate the temporary UHD pattern");
  let session = Session {
    project: Some(dir.join("first-light.review")),
    working: Some(dir.join("take.changes")),
    media_root: Some(dir.into()),
    locations: Some(dir.join("private")),
    ..Default::default()
  };
  let first = direct(&session, json!({"op":"init"}))?;
  let work = direct(
    &session,
    json!({"op":"checkout","revision":first["branches"]["main"]}),
  )?;
  let imported = direct(
    &session,
    json!({"op":"import","token":work["token"],"items":[
      {"path":"pattern.mp4","id":"film","name":"UHD grid"}
    ]}),
  )?;
  let size = json!({"width":1920,"height":1080});
  let mut edits = vec![];
  for (i, offset) in [0, 211, 77, 168].into_iter().enumerate() {
    edits.push(
      json!({"op":"create","id":format!("s{i}"),"name":format!("Travel {}",i+1),
    "object":{"kind":"shot","source":"film","offset":{"ticks":offset,"scale":60},
      "size":size,"duration":{"ticks":4,"scale":1}}}),
    );
  }
  let shots = (0..16)
    .map(|i| json!({"id":format!("p{i}"),"shot":format!("s{}",[1,0,3,2][i%4])}))
    .collect::<Vec<_>>();
  edits.push(
    json!({"op":"create","id":"uhd","name":"Across the grid","object":{
      "kind":"sequence","size":size,"shots":shots,"frame_duration":{"ticks":1,"scale":60}
    }}),
  );
  let edit = direct(
    &session,
    json!({"op":"apply","token":imported["token"],"edits":edits}),
  )?;
  direct(
    &session,
    json!({"op":"publish","token":edit["token"],"branch":"main","message":"Inspect UHD cuts"}),
  )?;
  Ok(())
}

fn prepared_cuts(renders: &[Value]) -> Result<()> {
  let mut durations = Vec::new();
  let mut memory = 0;
  for r in renders
    .iter()
    .filter(|r| r["inputs"]["preparation"]["adopted"] == 1)
  {
    let sample = &r["inputs"]["preparation"];
    let at: Time = serde_json::from_value(r["at"].clone())?;
    let slot = at.index_of(Time::new(1, 60)?)?;
    ensure!(
      slot.is_multiple_of(240) && slot != 0,
      "unexpected input at slot {slot}"
    );
    assert_eq!(r["inputs"]["cold_cursors"], 0);
    assert_eq!(r["inputs"]["reader"]["seeks"], 0);
    assert_eq!(r["inputs"]["reader"]["decoded"], 0);
    assert_eq!(r["inputs"]["cursors"], 1);
    durations.push(
      sample["elapsed_us"]
        .as_u64()
        .context("no preparation time")?,
    );
    memory = memory.max(
      sample["video_bytes"]
        .as_u64()
        .context("missing video byte count")?,
    );
  }
  ensure!(durations.len() <= 15, "too many primed readers");
  eprintln!(
    "Prepared {} of 15 incoming samples. Longest preparation {:.2} ms. Largest handoff {:.2} MiB.",
    durations.len(),
    durations.into_iter().max().unwrap_or(0) as f64 / 1000.,
    memory as f64 / 1048576.
  );
  Ok(())
}

fn summary(rows: &[Value]) -> Result<()> {
  let mut previous: Option<(u64, u64)> = None;
  let mut gaps = vec![];
  let mut cut_gaps = vec![];
  let mut skipped = 0;
  let mut painted = 0;
  let mut worker = vec![];
  let mut gpu = 0;
  let mut footprint = 0;
  let mut decoded = 0;
  let mut missed_tail = 0;
  let mut first = None;
  for row in rows
    .iter()
    .filter(|r| r["playing"] == true && r["reference"] == false)
  {
    footprint = footprint.max(row["memory"]["footprint"].as_u64().unwrap_or(0));
    decoded = decoded.max(row["timing"]["inputs"]["video_bytes"].as_u64().unwrap_or(0));
    let slot = row["slot"].as_u64().context("no frame index")?;
    first.get_or_insert(slot);
    missed_tail = 3839u64.saturating_sub(slot);
    let time = row["at_us"].as_u64().context("no submission time")?;
    if let Some((last, then)) = previous {
      ensure!(slot >= last, "a late picture moved the monitor backwards");
      if slot == last {
        continue;
      }
      skipped += slot - last - 1;
      gaps.push(time - then);
      if slot / 240 != last / 240 {
        cut_gaps.push(time - then);
      }
    }
    previous = Some((slot, time));
    painted += 1;
    if let Some(us) = row["timing"]["render_us"].as_u64() {
      worker.push(us)
    }
    gpu = gpu.max(row["timing"]["inputs"]["metal_bytes"].as_u64().unwrap_or(0));
  }
  ensure!(painted > 0 && !cut_gaps.is_empty(), "no cut was painted");
  eprintln!(
    "Painted {painted} distinct slots. Skipped {skipped} internally, {} at start and {missed_tail} at end.",
    first.unwrap()
  );
  eprintln!(
    "Sampled peaks in MiB, process footprint {}, Metal {}, retained decoded frames {}.",
    footprint / 1048576,
    gpu / 1048576,
    decoded / 1048576
  );
  for (label, mut data) in [
    ("Monitor interval", gaps),
    ("Intervals spanning a cut", cut_gaps),
    ("Worker time of painted frames", worker),
  ] {
    ensure!(!data.is_empty(), "missing {label}");
    data.sort_unstable();
    let p = |n: usize| data[(data.len() * n).div_ceil(100) - 1] as f64 / 1000.;
    eprintln!(
      "{label} in ms • p50 {:.2} • p95 {:.2} • max {:.2}",
      p(50),
      p(95),
      p(100)
    );
  }
  Ok(())
}

#[test]
#[ignore = "generate 4K60 video and play 64 seconds in an optimized, hidden window"]
fn measure_sustained_playback_across_fifteen_cuts() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  source(&project)?;
  let out = capture_directory("sustained")?;
  let read = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let before = read();
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  app.send(json!({"op":"loop","enabled":false}))?;
  app.send(json!({"op":"start_trace","capacity":16384}))?;
  app.send(json!({"op":"play"}))?;
  let deadline = Instant::now() + Duration::from_secs(100);
  loop {
    thread::sleep(Duration::from_millis(550));
    let v = app.view()?;
    ensure!(v["error"].is_null(), "preview failed: {}", v["error"]);
    if v["playing"] == false {
      break;
    }
    ensure!(Instant::now() < deadline, "transport stalled");
  }
  let end = app.ready()?;
  assert_eq!(end["shown_at"], seek(3839, 60)["at"]);
  let trace = app.send(json!({"op":"finish_trace"}))?;
  fs::write(out.join("paints.json"), serde_json::to_vec(&trace)?)?;
  assert_eq!(trace["discarded"], 0);
  assert_eq!(trace["discarded_renders"], 0);
  prepared_cuts(
    trace["renders"]
      .as_array()
      .context("missing worker records")?,
  )?;
  summary(trace["paints"].as_array().context("no paints")?)?;
  // Seek while the render worker is servicing jumps at distant times.
  // Verify the actual monitor, including another refresh after settling.
  let target = seek(521, 60);
  app.send(target.clone())?;
  let known = app.capture("reference")?;
  for n in 0..55 {
    app.send(seek((n * 1349) % 3840, 60))?;
  }
  app.send(target.clone())?;
  let final_image = app.capture("settled")?;
  assert_eq!(app.ready()?["shown_at"], target["at"]);
  assert_eq!(monitor_distance(&known, &final_image), 0.);
  app.send(seek(3113, 60))?;
  let distant = app.capture("distant")?;
  ensure!(
    monitor_distance(&distant, &known) > 1.,
    "another time is showing the same image"
  );
  app.send(target.clone())?;
  let returned = app.capture("returned")?;
  assert_eq!(monitor_distance(&known, &returned), 0.);
  assert_eq!(app.ready()?["shown_at"], target["at"]);
  assert!(read() == before);
  app.quit()
}

#[test]
fn prepare_a_retimed_selection_during_a_dissolve_without_changing_either_view() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let out = capture_directory("incoming")?;
  let session = Session {
    project: Some(project.join("first-light.review")),
    working: Some(project.join("take.changes")),
    media_root: Some(project.clone()),
    ..Default::default()
  };
  let status = direct(&session, json!({"op":"status"}))?;
  let size = json!({"width":1280,"height":720});
  let t = Time::millis;
  let changed = direct(
    &session,
    json!({"op":"apply","token":status["token"],"edits":[
      {"op":"create","id":"still","name":"Clear sky","object":{
        "kind":"shot","source":"sky","size":size,"duration":t(1500)}},
      {"op":"create","id":"turn","name":"Held approach","object":{
        "kind":"shot","source":"summit","size":size,"duration":t(1000),
        "offset":t(125),"time_map":[{"at":t(0),"input":t(0)},
          {"at":t(500),"input":t(1000)},{"at":t(1000),"input":t(1000)}]}},
      {"op":"create","id":"stack","name":"Two moments","object":{
        "kind":"shot","source":"summit","size":size,"duration":t(1000),
        "offset":t(125),"post":[{"kind":"overlay","layer":{
          "id":"window","source":"ridge","offset":t(1700),
          "span":{"start":t(0),"duration":t(1000)},
          "transform":{"width":448,"height":252,"x":375,"y":-186}}}]}},
      {"op":"replace","id":"film","object":{"kind":"sequence","size":size,
        "frame_duration":Time::new(1,24)?,"shots":[
          {"id":"one","shot":"still"},
          {"id":"two","shot":"turn","transition":{"from":"one","duration":t(500)}},
          {"id":"three","shot":"still"},
          {"id":"four","shot":"stack"}]}}
    ]}),
  )?;
  direct(
    &session,
    json!({"op":"publish","token":changed["token"],"branch":"main",
    "message":"Review a retimed hold"}),
  )?;
  let read = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let before = read();
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  let initial = app.ready()?;
  app.send(json!({"op":"compare","revision":initial["base"]}))?;
  app.send(json!({"op":"loop","enabled":false}))?;
  app.send(seek(107, 24))?;
  let expected = app.capture("expected")?;
  app.send(seek(0, 1))?;
  let start = app.capture("opening")?;
  ensure!(
    monitor_distance(&start, &expected) > 1.,
    "the cut must change the picture"
  );
  app.send(json!({"op":"start_trace"}))?;
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["playing"] == true)?;
  app.wait(|v| v["playing"] == false)?;
  let end = app.ready()?;
  assert_eq!(end["sides"], 2);
  assert_eq!(end["token"], initial["token"]);
  assert_eq!(end["shown_at"], seek(107, 24)["at"]);
  let result = app.capture("arrived")?;
  assert_eq!(monitor_distance(&expected, &result), 0.);
  let trace = app.send(json!({"op":"finish_trace"}))?;
  let jobs = trace["renders"].as_array().unwrap();
  let mut prepared = Vec::new();
  for job in jobs
    .iter()
    .filter(|j| j["inputs"]["preparation"]["adopted"].as_u64().unwrap_or(0) > 0)
  {
    let at: Time = serde_json::from_value(job["at"].clone())?;
    let slot = at.index_of(Time::new(1, 24)?)?;
    assert!(matches!(slot, 25 | 84), "unexpected sample at slot {slot}");
    let inputs = &job["inputs"];
    let count = if slot == 25 { 1 } else { 2 };
    assert_eq!(inputs["preparation"]["offered"], count);
    assert_eq!(inputs["preparation"]["adopted"], count);
    assert_eq!(inputs["cursors"], count);
    assert_eq!(inputs["cold_cursors"], 0);
    assert_eq!(job["inputs"]["reader"]["seeks"], 0);
    assert_eq!(job["presentation"]["surfaces"], 2);
    prepared.push(slot);
  }
  assert_eq!(prepared, [25, 84]);
  assert!(before == read());
  app.quit()
}
