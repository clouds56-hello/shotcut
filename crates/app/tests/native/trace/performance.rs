//! Reproducible, intentionally separate from the functional checks.
//! The temporary 4K recording is never part of an installed project.
use super::*;
use review_agent::Session;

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
