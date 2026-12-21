//! Inspect worker and GPUI timing separately. A pointer command performs
//! hidden-window layout and travels through the socket. Report submission time
//! separately from the physical mouse and display.
use super::*;
use std::collections::BTreeMap;

fn report(label: &str, trace: &Value, paired: bool) -> Result<()> {
  check_no_loading(trace);
  assert_eq!(trace["discarded"], 0);
  assert_eq!(trace["discarded_renders"], 0);
  let mut first = BTreeMap::new();
  let mut counts = [0usize; 2];
  let mut wakes = 0;
  for paint in trace["paints"].as_array().context("missing paints")? {
    let side = usize::from(paint["reference"] == true);
    counts[side] += 1;
    assert!(paint["observer"].is_object() && paint["visible"].is_object());
    if side == 0 {
      wakes += paint["dispatch"]["turn_wakes"].as_u64().unwrap();
      if let Some(id) = paint["timing"]["request"].as_u64() {
        first.entry(id).or_insert(paint["at_us"].as_u64().unwrap());
      }
    }
  }
  if paired {
    assert_eq!(counts[0], counts[1]);
  }
  let mut work = vec![];
  let mut collect = vec![];
  let mut picture = vec![];
  for render in trace["renders"].as_array().context("missing renders")? {
    assert_eq!(render["failed"], false);
    let id = render["request"].as_u64().unwrap();
    let Some(&submitted) = first.get(&id) else {
      continue;
    };
    let time = |key: &str| render[key].as_u64().unwrap();
    work.push(time("finished_us") - time("started_us"));
    collect.push(time("received_us") - time("finished_us"));
    picture.push(submitted - time("queued_us"));
  }
  ensure!(picture.len() > 2, "no intermediate motion for {label}");
  ensure!(wakes > 0, "no turn notifications");
  eprintln!(
    "{label} • {} different requests presented • {wakes} wakes",
    picture.len()
  );
  for (what, mut values) in [
    ("Render", work),
    ("Finish to collection", collect),
    ("Request to first GPUI submission", picture),
  ] {
    values.sort_unstable();
    let p = |n: usize| values[(values.len() * n).div_ceil(100) - 1] as f64 / 1000.;
    eprintln!(
      "{what} in ms • p50 {:.2} • p95 {:.2} • max {:.2}",
      p(50),
      p(95),
      p(100)
    );
  }
  Ok(())
}

#[test]
#[ignore = "exercise sustained Scene turns in an optimized, hidden window"]
fn measure_observer_turns() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let out = capture_directory("turns")?;
  let project = dir.join("sample");
  review_demo::create(&project)?;
  let files = || ["first-light.review", "take.changes"].map(|n| fs::read(project.join(n)).unwrap());
  let before = files();
  let app = Hidden::open(&dir, &project, 1400, 803, &out)?;
  let pointer =
    |phase: &str, from: [i32; 2]| app.send(json!({"op":"pointer_test","phase":phase,"from":from}));
  app.send(seek(163, 24))?;
  app.send(json!({"op":"mode","mode":"scene"}))?;
  app.ready()?;
  for (i, quality) in ["standard", "uhd", "full_hd", "standard", "standard"]
    .into_iter()
    .enumerate()
  {
    if i == 2 {
      app.send(json!({"op":"compare_base"}))?;
      app.send(json!({"op":"compare_by","mode":"timeline"}))?;
    }
    app.send(json!({"op":"preview_quality","quality":quality}))?;
    if i >= 3 {
      // The final run starts on the compressed opening shot.
      app.send(seek(if i == 3 { 65 } else { 8 }, 24))?;
      app.send(json!({"op":"loop","enabled":true}))?;
      app.send(json!({"op":"play"}))?;
      app.wait(|v| v["playing"] == true && v["shown_observer"].is_object())?;
    }
    let start = app.ready()?;
    check_pose(&start);
    app.send(json!({"op":"start_trace","capacity":4096}))?;
    let mut at = [635, 267];
    pointer("down", at)?;
    for k in 1..=180 {
      let t = k as f64 / 180.;
      at = [
        635 + (108. * (7. * t).sin()).round() as i32,
        267 + (53. * (13. * t).sin()).round() as i32,
      ];
      pointer("move", at)?;
    }
    let held = app.view()?;
    assert_ne!(held["shown_observer"], start["shown_observer"]);
    assert_eq!(held["monitor_size"], start["monitor_size"]);
    if i >= 2 {
      assert!(held["reference_size"].is_object());
    }
    pointer("up", at)?;
    if i >= 3 {
      app.send(json!({"op":"pause"}))?;
    }
    let end = app.ready()?;
    check_pose(&end);
    assert_eq!(end["token"], start["token"]);
    let label = format!("{i}-{quality}");
    let trace = app.send(json!({"op":"finish_trace"}))?;
    fs::write(
      out.join(format!("{label}.json")),
      serde_json::to_vec(&trace)?,
    )?;
    report(&label, &trace, i >= 2)?;
    if i == 4 {
      let rows = trace["renders"].as_array().unwrap();
      let count = |key: &str| {
        rows
          .iter()
          .filter_map(|r| r["inputs"][key].as_u64())
          .sum::<u64>()
      };
      let reused = count("reused_inputs");
      let inputs = count("video_inputs");
      let seeks = rows
        .iter()
        .filter_map(|r| r["inputs"]["reader"]["seeks"].as_u64())
        .sum::<u64>();
      ensure!(
        reused > 0 && reused <= inputs,
        "missing recorded Scene samples"
      );
      eprintln!("Reused {reused} of {inputs} video inputs with {seeks} seeks");
    }
    assert!(files() == before);
  }
  app.quit()
}
