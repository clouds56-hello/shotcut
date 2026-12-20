use anyhow::Result;
use review_agent::Session;
use review_store::{History, WorkingCopy};
use serde_json::{Value, json};
use std::fs;

fn run(session: &Session, request: Value) -> Value {
  let response = session.respond(&serde_json::to_vec(&request).unwrap());
  response.data.unwrap_or_else(|| response.error.unwrap())
}

#[test]
fn ingest_relink_and_render_exact_states_without_navigation() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let path = dir.path();
  let mut session = Session {
    project: Some(path.join("project.review")),
    working: Some(path.join("edit.changes")),
    media_root: Some(path.to_owned()),
    output: None,
    ..Default::default()
  };
  let history = History::create(session.project.as_ref().unwrap())?;
  let work: WorkingCopy = history.checkout(
    history.head(&"main".parse().unwrap())?,
    session.working.as_ref().unwrap(),
  )?;
  let token = work.status()?.token;
  for (name, red) in [("image", 203), ("other", 58)] {
    image::RgbaImage::from_pixel(128, 72, image::Rgba([red, 51, 20, 255]))
      .save(path.join(format!("{name}.png")))?;
  }
  assert_eq!(
    run(&session, json!({"op":"scan_media"})),
    json!(["image.png", "other.png"])
  );
  let first = json!({"id":"art","name":"Image","path":"image.png"});
  let missing = json!({"id":"missing","name":"Missing","path":"missing.png"});
  let failed = run(
    &session,
    json!({"op":"import","token":token,"items":[first,missing]}),
  );
  assert_eq!(failed["code"], "media_error");
  assert_eq!(work.status()?.token, token);
  let imported = run(
    &session,
    json!({"op":"import","token":token,"items":[first],"full":true}),
  );
  assert_eq!(imported["dirty"], true, "{imported}");
  let token = &imported["token"];
  let wrong = run(
    &session,
    json!({"op":"relink","token":token,"id":"art","path":"other.png"}),
  );
  assert_eq!(wrong["code"], "media_error");
  fs::rename(path.join("image.png"), path.join("new.png"))?;
  let matched = run(
    &session,
    json!({"op":"verify_media","id":"art","path":"new.png","full":true}),
  );
  assert_eq!(matched["match"], "full");
  let changed = run(
    &session,
    json!({"op":"relink","token":token,"id":"art","path":"new.png","full":true}),
  );
  let size = json!({"width":128,"height":72});
  let change = run(
    &session,
    json!({"op":"apply","token":changed["token"],"edits":[
      {"op":"create","id":"shot","name":"Shot","object":{"kind":"shot","source":"art","duration":{"ticks":1,"scale":2},"size":size}},
      {"op":"create","id":"film","name":"Film","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},"shots":[{"id":"a","shot":"shot"}]}}
    ]}),
  );
  let still = json!({"op":"render_frame","from":{"kind":"working","token":change["token"]},"sequence":"film","at":{"ticks":0,"scale":1}});
  assert_eq!(run(&session, still.clone())["code"], "invalid_request");
  session.output = Some(path.join("frame.png"));
  let mut stale = still.clone();
  stale["from"]["token"] = changed["token"].clone();
  assert_eq!(run(&session, stale)["code"], "stale_working_copy");
  assert!(!path.join("frame.png").exists());
  let frame = run(&session, still.clone());
  assert_eq!(frame["output"]["size"], size, "{frame}");
  assert_eq!(run(&session, still)["code"], "media_error");
  let published = run(
    &session,
    json!({"op":"publish","branch":"main","message":"A still","token":change["token"]}),
  );
  let token = work.status()?.token;
  session.output = Some(path.join("film.mp4"));
  let movie = run(
    &session,
    json!({"op":"export","sequence":"film","from":{"kind":"revision","revision":published["base"]}}),
  );
  assert_eq!(movie["output"]["frames"], 12, "{movie}");
  assert_eq!(movie["base"], published["base"]);
  assert_eq!(token, work.status()?.token);
  Ok(())
}

#[test]
fn report_distinguishes_missing_changed_shared_and_unclaimed_files() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let path = dir.path();
  let session = Session {
    project: Some(path.join("cut.review")),
    working: Some(path.join("test.changes")),
    media_root: Some(path.to_owned()),
    output: None,
    ..Default::default()
  };
  let history = History::create(session.project.as_ref().unwrap())?;
  let copy = history.checkout(
    history.head(&"main".parse().unwrap())?,
    session.working.as_ref().unwrap(),
  )?;
  fs::create_dir(path.join("relocated"))?;
  for (key, value) in [("a", 31), ("b", 95), ("c", 203), ("new", 165)] {
    image::RgbaImage::from_pixel(128, 72, image::Rgba([value, 22, 4, 255]))
      .save(path.join(format!("{key}.png")))?;
  }
  let state = run(
    &session,
    json!({"op":"import","full":true,"token":copy.status()?.token,
    "items":[{"id":"a","name":"Original","path":"a.png"},
      {"id":"copy","name":"Repeated reference","path":"a.png"},
      {"id":"b","name":"Changed","path":"b.png"},
      {"id":"c","name":"Present","path":"c.png"}]}),
  );
  let saved = run(
    &session,
    json!({"op":"publish","token":state["token"],"branch":"main","message":"Save images"}),
  );
  let revision = saved["base"].clone();
  fs::rename(path.join("a.png"), path.join("relocated/a.png"))?;
  fs::copy(path.join("relocated/a.png"), path.join("also.png"))?;
  fs::copy(path.join("b.png"), path.join("relocated/b.png"))?;
  let mut wrong = fs::read(path.join("b.png"))?;
  wrong[35] ^= 1;
  fs::write(path.join("b.png"), wrong)?;
  std::os::unix::fs::symlink(path.join("also.png"), path.join("alias.png"))?;
  let inputs = || -> Result<_> {
    Ok((
      fs::read(path.join("cut.review"))?,
      fs::read(path.join("test.changes"))?,
    ))
  };
  let before = inputs()?;
  let data = run(&session, json!({"op":"media_report"}));
  assert_eq!(data["from"]["token"], saved["token"]);
  let report = &data["report"];
  let sources = &report["sources"];
  assert_eq!(sources["a"]["state"], "missing");
  assert_eq!(sources["a"], sources["copy"]);
  assert_eq!(sources["b"]["state"], "different");
  assert_eq!(sources["c"]["state"], "sample");
  for (id, paths) in [
    ("a", json!(["also.png", "relocated/a.png"])),
    ("b", json!(["relocated/b.png"])),
  ] {
    let sample = sources[id]["saved"]["sample_sha256"].as_str().unwrap();
    assert_eq!(report["candidates"][sample], paths);
  }
  assert_eq!(report["available"].as_array().unwrap().len(), 1);
  assert_eq!(report["available"][0]["path"], "new.png");
  assert!(before == inputs()?);
  fs::write(path.join("also.png"), b"different after listing")?;
  let failed = run(
    &session,
    json!({"op":"relink","token":saved["token"],"id":"a","path":"also.png","full":true}),
  );
  assert_eq!(failed["code"], "media_error");
  assert!(before == inputs()?);
  let linked = session.relink_media(
    review_agent::MediaWrite {
      actor: review_store::Actor::Human,
      token: copy.status()?.token,
      full: true,
      folder_generation: None,
    },
    &"a".parse().unwrap(),
    None,
    "relocated/a.png".into(),
  )?;
  assert_eq!(
    copy.events(0)?.last().unwrap().actor,
    review_store::Actor::Human
  );
  assert_eq!(
    run(&session, json!({"op":"media_report"}))["report"]["sources"]["a"]["state"],
    "sample"
  );
  assert_eq!(
    run(&session, json!({"op":"media_report","revision":revision}))["report"]["sources"]["a"]["state"],
    "missing"
  );
  let stale = run(
    &session,
    json!({"op":"relink","token":saved["token"],"id":"copy","path":"relocated/a.png"}),
  );
  assert_eq!(stale["code"], "stale_working_copy");
  let forged = run(
    &session,
    json!({"op":"relink","token":linked.token,"actor":"human","id":"copy","path":"relocated/a.png"}),
  );
  assert_eq!(forged["code"], "invalid_request");
  assert_eq!(linked, copy.status()?);
  Ok(())
}
