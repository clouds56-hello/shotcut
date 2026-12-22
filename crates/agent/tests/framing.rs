use anyhow::{Result, ensure};
use review_agent::Session;
use review_core::Time;
use serde_json::{Value, json};
use std::fs;

fn run(s: &Session, op: Value) -> Result<Value> {
  let reply = s.respond(&serde_json::to_vec(&op)?);
  ensure!(reply.ok, "{op} failed: {:?}", reply.error);
  Ok(reply.data.unwrap())
}

#[test]
fn compare_and_copy_a_recorded_proposal_before_assembly() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let root = temp.path().canonicalize()?;
  let mut session = Session {
    media_root: Some(root.clone()),
    working: Some(root.join("choice.changes")),
    project: Some(root.join("trial.review")),
    ..Default::default()
  };
  let docs = || -> Result<_> {
    Ok((
      fs::read(root.join("choice.changes"))?,
      fs::read(root.join("trial.review"))?,
    ))
  };
  image::RgbaImage::from_fn(240, 120, |x, y| {
    image::Rgba([x as u8, (y * 2) as u8, 140, 255])
  })
  .save(root.join("slope.png"))?;
  let main = run(&session, json!({"op":"init"}))?;
  let start = run(
    &session,
    json!({"op":"checkout","revision":main["branches"]["main"]}),
  )?;
  let t = Time::seconds;
  let at = Time::millis(750);
  let size = json!({"width":240,"height":120});
  let gate = json!({"width":120,"height":120});
  let add = run(
    &session,
    json!({"op":"apply","token":start["token"],"edits":[
      {"op":"create","id":"still","name":"Photo","object":{"kind":"media","media":{"kind":"image","size":size},"path":"slope.png"}},
      {"op":"create","id":"detail","name":"Pass","object":{"kind":"clip","source":"still","span":{"start":t(0),"duration":t(2)}}},
      {"op":"create","id":"long","name":"Long view","object":{"kind":"shot","source":"detail","size":size,"offset":Time::millis(250),"duration":t(1)}},
      {"op":"set_suggested_camera","id":"detail","suggestion":{"gate":gate,"note":"Watch the treeline",
        "keys":[{"at":t(0),"center":[0.4,0.5],"zoom":2.2},{"at":t(2),"center":[0.6,0.5],"zoom":2.6,"roll":8.}]}}
    ]}),
  )?;
  let published = run(
    &session,
    json!({"op":"publish","branch":"main","token":add["token"],"message":"Propose a detail"}),
  )?;
  let revision = json!({"kind":"revision","revision":published["base"]});
  let initial = docs()?;
  let edges = json!({"op":"framing_ranges","id":"long","first_frame":5,"frames":10,"revision":published["base"]});
  let first = run(&session, edges.clone())?;
  assert_eq!(first["frames"], 10);
  assert_eq!(first["total_frames"], 30);
  assert_eq!(first["next_frame"], 15);
  assert_eq!(first["measured"], 0);
  assert!(first["ranges"].as_array().unwrap().is_empty());
  assert!(
    run(
      &session,
      json!({"op":"framing_ranges","id":"long","frames":5000})
    )
    .is_err()
  );
  let sample = run(
    &session,
    json!({"op":"camera_suggestion_at","id":"detail","at":at}),
  )?;
  assert_eq!(sample["source_at"], json!(at));
  assert_eq!(sample["gate"], gate);
  let wide = run(
    &session,
    json!({"op":"camera_suggestion_at","id":"detail","at":at,"gate":size,"revision":published["base"]}),
  )?;
  assert_eq!(wide["gate"], size);
  assert_ne!(wide["corners"], sample["corners"]);
  let reading = json!({"op":"shot_framing_at","id":"long","at":Time::millis(500)});
  let mut prior = reading.clone();
  prior["revision"] = published["base"].clone();
  let pair = run(&session, reading.clone())?;
  assert_eq!(pair["suggested"], wide);
  assert_eq!(pair["authored"]["zoom"], 1.);
  assert_eq!(pair, run(&session, prior.clone())?);
  let original = json!({"op":"render_source","id":"detail","at":at,"from":revision});
  let proposed =
    json!({"op":"render_source","id":"detail","at":at,"from":revision,"suggested":true});
  let render = |s: &mut Session, name: &str, command: Value| -> Result<_> {
    let target = root.join(format!("{name}.png"));
    s.output = Some(target.clone());
    let result = run(s, command)?;
    let image = image::open(target)?.into_rgba8();
    Ok((result, image))
  };
  let (meta, a) = render(&mut session, "original", original.clone())?;
  assert_eq!(meta["output"]["size"], size);
  assert_eq!(a.dimensions(), (240, 120));
  let mut small = proposed.clone();
  small["preview_edge"] = json!(80);
  let (_, thumb) = render(&mut session, "thumb", small)?;
  assert_eq!(thumb.dimensions(), (80, 80));
  ensure!(initial == docs()?);
  let issued = run(
    &session,
    json!({"op":"apply","token":published["token"],"edits":[
      {"op":"create","id":"view","name":"Reframe","object":{"kind":"shot","source":"detail","size":gate,"duration":t(2)}},
      {"op":"apply_suggested_camera","id":"view","clip":"detail"},
      {"op":"set_suggested_camera","id":"detail","suggestion":null},
      {"op":"create","id":"film","name":"Day","object":{"kind":"sequence","size":gate,"frame_duration":Time::millis(40),
        "shots":[{"id":"one","shot":"view"}]}}
    ]}),
  )?;
  let before = docs()?;
  assert_eq!(run(&session, edges)?, first);
  assert!(run(&session, reading)?.is_null());
  assert_eq!(pair, run(&session, prior)?);
  let historical = run(
    &session,
    json!({"op":"camera_suggestion_at","id":"detail","at":at,"revision":published["base"]}),
  )?;
  assert_eq!(historical, sample);
  let (meta, b) = render(&mut session, "historical", proposed.clone())?;
  assert_eq!(meta["camera"], sample["camera"]);
  let working = json!({"kind":"working","token":issued["token"]});
  let (_, film) = render(
    &mut session,
    "applied",
    json!({"op":"render_frame","sequence":"film","from":working,"at":at}),
  )?;
  assert_eq!(b.dimensions(), (120, 120));
  ensure!(film == b, "a shot differs from the reviewed frame");
  assert_ne!(a.get_pixel(1, 1), b.get_pixel(1, 1));
  let protected = fs::read(root.join("applied.png"))?;
  ensure!(run(&session, original.clone()).is_err());
  ensure!(fs::read(root.join("applied.png"))? == protected);
  let reject = root.join("unused.png");
  session.output = Some(reject.clone());
  for (key, val) in [
    ("preview_edge", json!(15)),
    ("id", json!("still")),
    ("from", working),
    ("from", json!({"kind":"working","token":published["token"]})),
    ("gate", json!({"width":0,"height":1})),
  ] {
    let mut invalid = proposed.clone();
    invalid[key] = val;
    ensure!(run(&session, invalid).is_err());
    ensure!(!reject.exists());
  }
  let mut invalid = original.clone();
  invalid["gate"] = gate;
  ensure!(run(&session, invalid).is_err());
  ensure!(before == docs()?);
  run(&session, json!({"op":"undo","token":issued["token"]}))?;
  assert_eq!(
    run(
      &session,
      json!({"op":"camera_suggestion_at","id":"detail","at":at})
    )?,
    sample
  );
  Ok(())
}

#[test]
fn inspect_a_model_without_needing_its_neighbours_or_changing_the_edit() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let root = temp.path().canonicalize()?;
  let mut s = Session {
    media_root: Some(root.clone()),
    working: Some(root.join("sample.changes")),
    project: Some(root.join("trial.review")),
    ..Default::default()
  };
  let init = run(&s, json!({"op":"init"}))?;
  let start = run(
    &s,
    json!({"op":"checkout","revision":init["branches"]["main"]}),
  )?;
  let at = Time::seconds(1);
  let span = json!({"start":Time::ZERO,"duration":Time::seconds(2)});
  let size = json!({"width":620,"height":420});
  let edits = run(
    &s,
    json!({"op":"apply","token":start["token"],"edits":[
      {"op":"create","id":"panel","name":"Pane","object":{"kind":"geometry","shape":"panel"}},
      {"op":"create","id":"offline","name":"Sky","object":{"kind":"media","path":"offline.png","media":{"kind":"image","size":size}}},
      {"op":"create","id":"stage","name":"Glass","object":{"kind":"scene_3d","size":size,"duration":Time::seconds(2),"layers":[
        {"id":"background","source":"offline","span":span,"transform":size},
        {"id":"blue","source":"panel","visible":false,"opacity":0.5,"span":span,"material":{"unlit":true,"albedo":[0,0,1]},
          "transform":{"width":80,"height":43,"x":-400,"yaw":48}}
      ]}}
    ]}),
  )?;
  let snapshot = || fs::read(root.join("sample.changes"));
  let before = snapshot()?;
  let mut op = json!({"op":"render_source","id":"stage","layer":"blue","at":at,"from":{"kind":"working","token":edits["token"]},"preview_edge":160});
  let out = root.join("isolated.png");
  s.output = Some(out.clone());
  let meta = run(&s, op.clone())?;
  assert_eq!(meta["layer"], "blue");
  let pixels = image::open(out)?.into_rgba8();
  assert_eq!(pixels.dimensions(), (160, 90));
  let [r, g, b, a] = pixels.get_pixel(80, 45).0;
  assert!(
    r < 5 && g < 5 && b > 180 && a.abs_diff(128) <= 1,
    "{r} {g} {b} {a}"
  );
  assert_eq!(pixels.get_pixel(10, 45).0[3], 0);
  s.output = Some(root.join("bad.png"));
  op["suggested"] = json!(true);
  assert!(run(&s, op.clone()).is_err());
  op["suggested"] = json!(false);
  op["layer"] = json!("background");
  assert!(run(&s, op).is_err());
  assert!(!root.join("bad.png").exists());
  assert_eq!(before, snapshot()?);
  Ok(())
}
