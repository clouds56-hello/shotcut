//! Reproducible, intentionally separate from the functional checks.
//! The temporary 4K recording is never part of an installed project.
use super::*;
use review_agent::Session;
use review_core::Time;

#[cfg(windows)]
use crate::smb_fixture as smb;

fn direct(session: &Session, req: Value) -> Result<Value> {
  let response = session.respond(&serde_json::to_vec(&req)?);
  ensure!(response.ok, "{:?}", response.error);
  response.data.context("missing response")
}

fn pattern(originals: &Path) -> Result<()> {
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
    .arg(originals.join("pattern.mp4"))
    .status()?;
  ensure!(generated.success(), "generate the temporary UHD pattern");
  Ok(())
}

fn source(dir: &Path, share: Option<PathBuf>) -> Result<review_media::MediaRoot> {
  fs::create_dir(dir)?;
  if share.is_none() {
    pattern(dir)?;
  }
  let session = Session {
    project: Some(dir.join("first-light.review")),
    working: Some(dir.join("take.changes")),
    media_root: Some(dir.into()),
    locations: Some(dir.parent().unwrap().join("locations")),
    source_folder: share,
    ..Default::default()
  };
  let first = direct(&session, json!({"op":"init"}))?;
  let work = direct(
    &session,
    json!({"op":"checkout","revision":first["branches"]["main"]}),
  )?;
  let mut root = review_media::MediaRoot::new(dir)?;
  let mut import = json!({"op":"import","token":work["token"],"items":[
    {"path":"pattern.mp4","id":"film","name":"UHD grid"}
  ]});
  if let Some(share) = &session.source_folder {
    let linked = direct(
      &session,
      json!({
        "op":"connect_folder","token":work["token"],"folder":"rushes","generation":uuid::Uuid::nil()
      }),
    )?;
    import["items"][0]["folder"] = json!("rushes");
    import["folder_generation"] = linked["generation"].clone();
    let remote = review_media::MediaRoot::new(share)?;
    ensure!(
      review_media::is_network_folder(remote.primary()),
      "expected a network original"
    );
    root = root.with_folders([("rushes".parse().unwrap(), remote.primary().to_owned())].into());
  }
  let imported = direct(&session, import)?;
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
  if session.source_folder.is_some() {
    use review_core::{Edit, Effect, Grade};
    edits.push(serde_json::to_value(Edit::InsertPost {
      id: "uhd".parse().unwrap(),
      index: 0,
      effect: Box::new(Effect::Grade {
        id: "finish".parse().unwrap(),
        grade: Box::new(Grade {
          exposure: 0.25,
          temperature: 0.15,
          saturation: 0.85,
          vignette: 0.25,
          sharpen: 0.3,
          glow: 0.1,
          grain: 0.15,
          ..Grade::default()
        }),
      }),
    })?);
  }
  let edit = direct(
    &session,
    json!({"op":"apply","token":imported["token"],"edits":edits}),
  )?;
  direct(
    &session,
    json!({"op":"publish","token":edit["token"],"branch":"main","message":"Inspect UHD cuts"}),
  )?;
  Ok(root)
}

/// The pattern uses four different entry offsets at exactly 60 fps.
/// Request time and decoded PTS must agree even after a missed cut.
fn check_pattern(render: &Value) -> Result<Option<(u64, u64)>> {
  let at: Time = serde_json::from_value(render["at"].clone())?;
  let slot = at.units_floor(60)?;
  ensure!(
    slot < 3840 && at == Time::new(slot, 60)?,
    "invalid grid position {at:?}"
  );
  let cut = slot / 240;
  let step = slot % 240;
  let offset = [211, 0, 168, 77][cut as usize % 4];
  let expected = Time::new(offset + step, 60)?;
  let inputs = &render["inputs"];
  ensure!(render["failed"] == false, "render failed at slot {slot}");
  if render["cancelled"] == true {
    ensure!(render["obsolete"] == true, "lost a current frame");
    return Ok(None);
  }
  ensure!(
    inputs["video_inputs"] == 1,
    "expected one movie at slot {slot}"
  );
  for key in ["requested", "selected"] {
    let actual: Time = serde_json::from_value(inputs["video_sample"][key].clone())?;
    ensure!(
      actual == expected,
      "slot {slot} {key} {actual:?}, expected {expected:?}"
    );
  }
  let sample = &inputs["preparation"];
  if sample.is_null() || sample["adopted"] == 0 {
    return Ok(None);
  }
  ensure!(
    sample["offered"] == 1 && sample["adopted"] == 1,
    "wrong handoff count at slot {slot}"
  );
  // The prepared reader can only continue forward within 125 ms of
  // source time. One extra decoded picture per skipped CFR slot.
  ensure!(
    cut > 0 && Time::new(step, 60)? <= Time::millis(125),
    "unexpected handoff at slot {slot}"
  );
  ensure!(
    sample["advanced"] == u64::from(step != 0),
    "incorrect continuation at slot {slot}"
  );
  ensure!(
    inputs["reader"]["decoded"] == step,
    "wrong decode count at slot {slot}"
  );
  ensure!(
    inputs["cold_cursors"] == 0 && inputs["opened"] == 0 && inputs["reader"]["seeks"] == 0,
    "reopened or sought at slot {slot}"
  );
  ensure!(inputs["cursors"] == 1, "wrong cursor count at slot {slot}");
  Ok(Some((cut, step)))
}

#[test]
fn check_on_time_and_late_prepared_pictures_against_their_original_times() -> Result<()> {
  let record = |late: u64| {
    json!({
      "at":Time::new(1440+late,60).unwrap(),"failed":false,"cancelled":false,
      "inputs":{"video_inputs":1,"cold_cursors":0,"opened":0,"cursors":1,
        "video_sample":{"requested":Time::new(168+late,60).unwrap(),"selected":Time::new(168+late,60).unwrap()},
        "preparation":{"offered":1,"adopted":1,"advanced":u64::from(late!=0)},
        "reader":{"decoded":late,"seeks":0}}
    })
  };
  for step in [0, 1, 6, 7] {
    assert_eq!(check_pattern(&record(step))?, Some((6, step)));
  }
  assert!(check_pattern(&record(8)).is_err());
  for (group, key, wrong) in [
    ("video_sample", "selected", json!(Time::new(168, 60)?)),
    ("video_sample", "requested", json!(Time::new(168, 60)?)),
    ("preparation", "advanced", json!(0)),
    ("reader", "decoded", json!(5)),
    ("reader", "seeks", json!(1)),
  ] {
    let mut bad = record(6);
    bad["inputs"][group][key] = wrong;
    assert!(check_pattern(&bad).is_err(), "accepted an incorrect {key}");
  }
  Ok(())
}

fn prepared_cuts(renders: &[Value]) -> Result<()> {
  let mut durations = Vec::new();
  let mut memory = 0;
  let mut cuts = std::collections::BTreeSet::new();
  let mut continued = 0;
  for r in renders {
    let Some((cut, step)) = check_pattern(r)? else {
      continue;
    };
    ensure!(cuts.insert(cut), "duplicate handoff at cut {cut}");
    continued += usize::from(step > 0);
    let sample = &r["inputs"]["preparation"];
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
    "Prepared {} of 15 incoming samples, {continued} continued after a late cut. Longest preparation {:.2} ms. Largest handoff {:.2} MiB.",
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
  let mut service = vec![];
  let (mut scheduled, mut overlapped) = (0, 0);
  #[cfg(windows)]
  let mut uploads: [Vec<u64>; 3] = Default::default();
  #[cfg(windows)]
  let (mut reused, mut parallel) = (0, 0);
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
    let inputs = &row["timing"]["inputs"];
    if inputs["service_checks"].as_u64().unwrap_or(0) > 0 {
      scheduled += inputs["scheduled_checks"]
        .as_u64()
        .context("missing scheduled checks")?;
      overlapped += inputs["overlapped_checks"]
        .as_u64()
        .context("missing concurrent checks")?;
      service.push(
        inputs["service_wait_us"]
          .as_u64()
          .context("missing service wait")?,
      );
    }
    #[cfg(windows)]
    if let Some(upload) = inputs["reader"]["upload"].as_object() {
      reused += upload["reused"].as_u64().context("missing upload reuse")?;
      parallel += upload["parallel"]
        .as_u64()
        .context("missing upload copy mode")?;
      for (times, key) in uploads
        .iter_mut()
        .zip(["allocate_us", "copy_us", "submit_us"])
      {
        times.push(upload[key].as_u64().context("missing upload timing")?);
      }
    }
    gpu = gpu.max(inputs[DEVICE_MEMORY].as_u64().unwrap_or(0));
  }
  ensure!(painted > 0 && !cut_gaps.is_empty(), "no cut was painted");
  eprintln!(
    "Painted {painted} distinct slots. Skipped {skipped} internally, {} at start and {missed_tail} at end.",
    first.unwrap()
  );
  eprintln!(
    "Sampled peaks in MiB, process footprint {}, GPU allocations {}, retained decoded frames {}.",
    footprint / 1048576,
    gpu / 1048576,
    decoded / 1048576
  );
  // Without native paint callbacks, the hidden Windows client used to
  // accumulate two unsubmitted monitor uploads per new picture.
  #[cfg(windows)]
  ensure!(
    (1..4_u64 << 30).contains(&footprint),
    "missing or unbounded hidden monitor memory usage"
  );
  let mut timings = vec![
    ("Monitor interval", gaps),
    ("Intervals spanning a cut", cut_gaps),
    ("Worker time of painted frames", worker),
  ];
  if !service.is_empty() {
    eprintln!(
      "On painted frames, scheduled {scheduled} early service checks and used {overlapped} in flight."
    );
    timings.push(("Remaining service wait", service));
  }
  #[cfg(windows)]
  {
    eprintln!(
      "Reused {reused} decoder upload buffers and split {parallel} copies on painted frames."
    );
    timings.extend(["Allocation", "Copy", "Submit"].into_iter().zip(uploads));
  }
  for (label, mut data) in timings {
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
  let dir = fixture_path(&temp)?;
  sustained(&dir, None)
}

#[cfg(windows)]
#[test]
#[ignore = "requires an existing loopback SMB share and generates a temporary 4K60 video"]
fn measure_sustained_playback_from_smb_with_grade_and_filters() -> Result<()> {
  let base =
    std::env::var_os("CLIP_REVIEW_SMB_FIXTURES").context("Set CLIP_REVIEW_SMB_FIXTURES")?;
  smb::loopback(&PathBuf::from(&base).canonicalize()?, false)?;
  let temp = tempfile::tempdir_in(base)?;
  let dir = fixture_path(&temp)?;
  let originals = dir.join("Camera #1 雪");
  fs::create_dir(&originals)?;
  pattern(&originals)?;
  sustained(&dir, Some(smb::loopback(&originals, true)?))?;
  ensure!(
    !dir.join("sample/pattern.mp4").exists(),
    "unexpected local media copy"
  );
  Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "requires the local side of a disposable loopback SMB or SFTP fixture"]
fn measure_sustained_playback_from_account_service() -> Result<()> {
  let address = review_media::RemoteAddress::parse(&std::env::var("CLIP_REVIEW_TEST_SHARE")?)?;
  ensure!(address.is_loopback(), "use an isolated loopback fixture");
  let folder = tempfile::Builder::new().prefix("generated-").tempdir_in(
    std::env::var_os("CLIP_REVIEW_TEST_SOURCE").context("Set CLIP_REVIEW_TEST_SOURCE")?,
  )?;
  let segment = folder.path().file_name().unwrap().to_str().unwrap();
  let uri = format!("{}/{segment}", address.as_str());
  let temp = tempfile::tempdir()?;
  let dir = fixture_path(&temp)?;
  pattern(folder.path())?;
  sustained(&dir, Some(uri.into()))?;
  ensure!(
    !dir.join("sample/pattern.mp4").exists(),
    "unexpected local media copy"
  );
  Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "generate a UHD pattern and play a slow private WebDAV source for 64 seconds"]
fn measure_sustained_playback_from_delayed_webdav() -> Result<()> {
  use std::sync::atomic::Ordering::SeqCst;
  let server = crate::storage_fixture::Server::start()?;
  let recording = tempfile::tempdir()?;
  pattern(recording.path())?;
  server.put(
    "pattern.mp4",
    fs::read(recording.path().join("pattern.mp4"))?,
  );
  recording.close()?;
  let stats = server.stats();
  stats.lookup_delay_ms.store(18, SeqCst);
  stats.delay_ms.store(6, SeqCst);
  let temp = tempfile::tempdir()?;
  let dir = fixture_path(&temp)?;
  sustained(&dir, Some(server.dav().into()))?;
  let lookups = stats.lookups.load(SeqCst);
  let ranges = stats.ranges.load(SeqCst);
  eprintln!("Delayed WebDAV completed {lookups} metadata requests and {ranges} ranges.");
  ensure!(lookups > 0 && ranges > 0);
  assert!(stats.conditional.load(SeqCst) >= ranges);
  assert!(stats.largest.load(SeqCst) <= 1024 * 1024);
  assert_eq!(stats.unexpected.load(SeqCst), 0);
  assert!(!dir.join("sample/pattern.mp4").exists());
  Ok(())
}

fn sustained(dir: &Path, share: Option<PathBuf>) -> Result<()> {
  let project = dir.join("sample");
  let network = share.is_some();
  let root = source(&project, share)?;
  let out = capture_directory(if network {
    "sustained-network"
  } else {
    "sustained"
  })?;
  let read = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let before = read();
  let started = Instant::now();
  let app = Hidden::open(dir, &project, 1400, 890, &out)?;
  eprintln!(
    "Startup to first ready frame {:.1} ms",
    started.elapsed().as_secs_f64() * 1000.
  );
  if network {
    let first = app.ready()?;
    ensure!(
      first["grade_uses"][0]["pass"] == "finish",
      "missing filter pass"
    );
    ensure!(
      first["folder_panel"]["folders"][0]["network"] == true,
      "missing network folder"
    );
  }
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
    if Instant::now() >= deadline {
      let partial = app.send(json!({"op":"finish_trace"}))?;
      fs::write(out.join("partial.json"), serde_json::to_vec(&partial)?)?;
      if let Some(rows) = partial["paints"].as_array() {
        summary(rows)?;
      }
      bail!("transport stalled at {}", v["shown_at"]);
    }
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
  let seeking = Instant::now();
  for n in 0..55 {
    app.send(seek((n * 1349) % 3840, 60))?;
  }
  app.send(target.clone())?;
  let final_image = app.capture("settled")?;
  eprintln!(
    "Seek burst to settled readback {:.1} ms",
    seeking.elapsed().as_secs_f64() * 1000.
  );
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
  app.quit()?;
  delayed_pictures(&project, root)?;
  assert!(read() == before);
  Ok(())
}

// Natural playback can hit every entry on a fast machine. Exercise
// both delayed handoffs independently of the wall clock and compare a
// full picture with a fresh read at the same original timestamp.
fn delayed_pictures(dir: &Path, root: review_media::MediaRoot) -> Result<()> {
  let project = review_store::WorkingCopy::open(dir.join("take.changes"))?
    .state()?
    .project;
  let sequence = "uhd".parse().unwrap();
  let review_core::Object::Media(media) = &project.get(&"film".parse().unwrap())?.object else {
    bail!("missing grid recording")
  };
  let mut engine = review_media::Engine::new(root.clone())?;
  for (cut, offset, step) in [(1440, 168, 6), (2640, 77, 1)] {
    let at = Time::new(cut + step, 60)?;
    let entry = engine.pixels(&project, &sequence, Time::new(cut, 60)?)?;
    engine.playback_frame(None, |_| ());
    let expected = engine.pixels(&project, &sequence, at)?;
    ensure!(entry.rgba != expected.rgba, "unchanged grid at cut {cut}");
    engine.playback_frame(None, |_| ());
    let reader = root
      .prepare_video(media, Time::new(offset, 60)?, true)?
      .after_skipped_entry();
    engine.start_measurement();
    let picture = engine.playback_frame([reader], |e| e.pixels(&project, &sequence, at))?;
    let inputs = engine
      .finish_measurement()
      .context("missing reader times")?
      .inputs;
    let checked =
      check_pattern(&json!({"at":at, "failed":false, "cancelled":false, "inputs":inputs}))?;
    assert_eq!(checked, Some((cut / 240, step)));
    ensure!(
      picture.rgba == expected.rgba,
      "wrong pixels after cut {cut}"
    );
    eprintln!(
      "Cut {cut} + {step} matched a fresh read at source slot {}.",
      offset + step
    );
  }
  Ok(())
}

#[test]
fn prepare_a_retimed_selection_during_a_dissolve_without_changing_either_view() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = fixture_path(&tmp)?;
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
