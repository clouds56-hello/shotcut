use super::*;
use review_agent::Session;

fn click(app: &Hidden, control: &str) -> Result<()> {
  let view = app
    .wait(|v| v["inspector_rows"]["links"][control].is_array())
    .with_context(|| format!("Missing visible control {control}"))?;
  let point = &view["inspector_rows"]["links"][control];
  app.send(json!({"op":"pointer_test","from":point}))?;
  Ok(())
}

fn difference(a: &image::RgbImage, b: &image::RgbImage, left: bool) -> f64 {
  let start = if left { 368 } else { 815 };
  let mut sum = 0.;
  for x in start..start + 155 {
    for y in 255..375 {
      for (&v, u) in a.get_pixel(x, y).0.iter().zip(b.get_pixel(x, y).0) {
        sum += f64::from(v.abs_diff(u));
      }
    }
  }
  sum / (155. * 120. * 3.)
}

#[test]
fn replay_a_movie_with_a_live_grade_and_a_missing_sequence() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path().canonicalize()?;
  fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
  let project = dir.join("sample");
  review_demo::create_color(&project)?;
  let out = capture_directory("exports")?;
  let app = Hidden::open(&dir, &project, 1400, 890, &out)?;
  app.send(seek(5, 1))?;
  let initial = app.ready()?;
  let modified = app.send(json!({"op":"apply","token":initial["token"],"edits":[
    {"op":"set_grade","id":"film","pass":"print","grade":{"exposure":-0.35}}
  ]}))?;
  app.wait(|v| v["token"] == modified["token"])?;
  app.send(json!({"op":"mode","mode":"canvas"}))?;
  let before = app.ready()?;
  assert_eq!(before["delivery_count"], 0);
  let working = project.join("take.changes");
  let history = project.join("first-light.review");
  let movie = dir.join("screen.mp4");
  let files = || [&history, &working, &movie].map(|p| fs::read(p).unwrap());
  let work = fs::read(&working)?;
  let export = Session {
    project: Some(history.clone()),
    working: Some(working.clone()),
    media_root: Some(project.clone()),
    output: Some(movie.clone()),
    ..Default::default()
  };
  let reply = export.respond(&serde_json::to_vec(
    &json!({"op":"export","sequence":"film",
    "from":{"kind":"working","token":before["token"]},"full":true}),
  )?);
  ensure!(reply.ok, "{:?}", reply.error);
  let id = reply.data.unwrap()["delivery"]["id"]
    .as_str()
    .unwrap()
    .to_owned();
  let arrived = app.wait(|v| v["delivery_count"] == 1)?;
  for key in [
    "token",
    "at",
    "mode",
    "sequence",
    "placement",
    "history_panel",
    "reference",
    "revision_count",
  ] {
    assert_eq!(arrived[key], before[key], "{key}");
  }
  assert_eq!(fs::read(&working)?, work);
  let saved = files();
  app.send(json!({"op":"solo_sound","placement":"music"}))?;
  app.send(json!({"op":"history_panel","open":true}))?;
  app.capture("history")?;
  click(&app, "all-exports")?;
  app.wait(|v| v["exports_panel"] == true)?;
  app.capture("list")?;
  let candidate = dir.join("screening.mp4");
  let mut damaged = fs::read(&movie)?;
  damaged[80] ^= 1;
  fs::write(&candidate, damaged)?;
  let choose = json!({"op":"choose_movie_test","file":"screening.mp4"});
  assert!(
    app
      .send(json!({"op":"choose_movie_test","file":"../screen.mp4"}))
      .is_err()
  );
  app.send(choose.clone())?;
  app.wait(|v| v["movie_match"]["matches"] == json!([]))?;
  app.capture("no-match")?;
  click(&app, "clear-movie")?;
  app.wait(|v| v["movie_match"]["matches"].is_null())?;
  fs::copy(&movie, &candidate)?;
  app.send(choose.clone())?;
  let matched = app.wait(|v| v["movie_match"]["matches"][0]["id"] == id)?;
  assert_eq!(matched["movie_match"]["matches"][0]["match"], "full");
  for key in ["token", "at", "mode", "source", "sequence", "library_size"] {
    assert_eq!(matched[key], before[key], "{key}");
  }
  app.capture("renamed")?;
  click(&app, &format!("export-{id}"))?;
  let opened = app.wait(|v| v["ready"] == true && v["sides"] == 2)?;
  assert_eq!(opened["reference"]["kind"], "delivery");
  assert_eq!(opened["reference"]["id"], id);
  assert_eq!(opened["at"], before["at"]);
  assert_eq!(opened["a_at"], before["at"]);
  assert_eq!(opened["mode"], "camera");
  assert_eq!(opened["alignment"], "timeline");
  assert_eq!(opened["audition"], "a");
  assert!(opened["mixer"]["solo"].is_null());
  assert!(opened["comparison_error"].is_null());
  let pair = app.capture("both")?;
  app.send(json!({"op":"preview_grade","owner":"film","pass":"print","enabled":false}))?;
  let bypass = app.capture("bypass")?;
  ensure!(
    difference(&pair, &bypass, true) < 0.1,
    "A inherited a temporary grade bypass"
  );
  ensure!(
    difference(&pair, &bypass, false) > 1.,
    "B did not bypass the live grade"
  );
  app.send(json!({"op":"reset_preview"}))?;
  assert!(saved == files());
  let change = app.send(json!({"op":"apply","token":before["token"],"edits":[
    {"op":"set_grade","id":"film","pass":"print","grade":{"exposure":-2.}}
  ]}))?;
  app.wait(|v| v["token"] == change["token"] && v["changes"]["count"] == 1)?;
  let different = app.capture("changed")?;
  ensure!(difference(&pair, &different, true) < 0.1);
  ensure!(difference(&pair, &different, false) > 10.);
  let removed = app.send(json!({"op":"apply","token":change["token"],"edits":[
    {"op":"remove","id":"film"}
  ]}))?;
  let solo = app.wait(|v| v["token"] == removed["token"] && v["ready"] == true)?;
  assert_eq!(solo["sequence"], "film");
  assert_eq!(solo["b_gap"], "no_sequence");
  assert_eq!(solo["a_at"], opened["a_at"]);
  let alone = app.capture("live-removed")?;
  ensure!(difference(&different, &alone, true) < 0.2);
  let change = app.send(json!({"op":"undo","token":removed["token"]}))?;
  let both = app.wait(|v| v["token"] == change["token"] && v["ready"] == true)?;
  assert_eq!(both["reference_only"], false);
  assert!(both["b_gap"].is_null());
  let returned = app.capture("live-returned")?;
  ensure!(
    difference(&different, &returned, false) < 0.2,
    "B did not repaint after undo"
  );
  let now = files();
  assert_eq!(now[0], saved[0]);
  assert_eq!(now[2], saved[2]);
  app.send(json!({"op":"play"}))?;
  app.wait(|v| v["audio_clock"] == true && v["at"] != before["at"])?;
  app.send(json!({"op":"pause"}))?;
  app.send(json!({"op":"compare","revision":null}))?;
  app.wait(|v| v["exports_panel"] == true)?;
  click(&app, "exports-back")?;
  assert_eq!(app.ready()?["exports_panel"], false);
  assert!(now == files());
  let original = app.send(json!({"op":"object","id":"film"}))?["object"].clone();
  let next = app.send(json!({"op":"apply","token":change["token"],"edits":[
    {"op":"remove","id":"film"},{"op":"create","id":"other","name":"Another cut","object":original}
  ]}))?;
  app.wait(|v| v["token"] == next["token"])?;
  app.quit()?;

  // Two independently recorded deliveries can share a movie. Keep all
  // matches visible even when their verification levels differ.
  let archive = review_store::History::open(&history)?;
  let saved = archive.delivery(id.parse()?)?;
  let source = review_store::RenderSource {
    project_id: saved.delivery.project,
    base: saved.delivery.base,
    project: saved.project,
  };
  let stage = || -> Result<_> {
    let input = archive.prepare_delivery(&source, &saved.from, &saved.delivery.sequence)?;
    let mut identity = saved.delivery.identity.clone();
    identity.sha256 = None;
    Ok(archive.stage_delivery(
      input,
      review_store::Encoding {
        frames: saved.delivery.frames,
        samples: saved.delivery.samples,
        hardware_required: false,
        identity,
      },
    )?)
  };
  let duplicate = stage()?;
  archive.complete_delivery(&duplicate)?;
  let pending = stage()?;
  let copy = files();
  let small = Hidden::open(&dir, &project, 990, 670, &out)?;
  small.send(seek(3, 1))?;
  let bookmark = small.ready()?;
  assert_eq!(bookmark["sequence"], "other");
  small.send(json!({"op":"exports_panel","open":true}))?;
  small.send(choose.clone())?;
  let candidates = small.wait(|v| v["movie_match"]["matches"].is_array())?;
  assert_eq!(candidates["movie_match"]["pending"], 1);
  assert_eq!(
    candidates["movie_match"]["matches"],
    json!([
      {"id":duplicate.id,"match":"sample"},{"id":id,"match":"full"}
    ])
  );
  small.capture("small")?;
  click(&small, &format!("export-{id}"))?;
  let earlier = small.wait(|v| v["ready"] == true && v["reference_only"] == true)?;
  assert_eq!(earlier["sequence"], "film");
  assert_eq!(earlier["b_gap"], "no_sequence");
  assert_eq!(earlier["audition"], "a");
  small.capture("removed")?;
  small.send(json!({"op":"compare","revision":null}))?;
  let back = small.ready()?;
  assert_eq!(back["sequence"], bookmark["sequence"]);
  assert_eq!(back["at"], bookmark["at"]);
  assert!(copy == files());

  let recover = || -> Result<()> {
    small.wait(|v| v["movie_match"]["pending"] == 1 && v["exports_panel"] == true)?;
    small.send(json!({"op":"scroll_test","at":[870,300],"delta":-500.0}))?;
    click(&small, &format!("export-{}", pending.id))?;
    small.wait(|v| v["movie_match"]["confirming"] == json!(pending.id))?;
    Ok(())
  };
  recover()?;
  small.capture("recover")?;
  click(&small, "cancel-recovery")?;
  small.wait(|v| v["movie_match"]["confirming"].is_null())?;
  assert!(copy == files());
  recover()?;
  fs::write(&candidate, b"swapped after a check")?;
  click(&small, "recover-export")?;
  small.wait(|v| v["movie_match"]["error"].is_string())?;
  assert!(copy == files());
  fs::copy(&movie, &candidate)?;
  small.send(choose)?;
  recover()?;
  click(&small, "recover-export")?;
  let complete = small.wait(|v| v["movie_match"]["pending"] == 0 && v["delivery_count"] == 3)?;
  assert_eq!(complete["token"], bookmark["token"]);
  assert_eq!(complete["sequence"], bookmark["sequence"]);
  assert_eq!(complete["at"], bookmark["at"]);
  assert_eq!(complete["revision_count"], bookmark["revision_count"]);
  assert_eq!(archive.delivery(pending.id)?.project, source.project);
  let after = files();
  assert_ne!(after[0], copy[0]);
  assert!(after[1..] == copy[1..]);
  assert_eq!(fs::read(&candidate)?, fs::read(&movie)?);
  small.capture("recovered")?;
  small.quit()
}
