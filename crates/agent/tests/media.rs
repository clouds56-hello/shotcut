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
fn bypass_an_animated_filter_for_one_measurement_only() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let root = tmp.path().canonicalize()?;
  let session = Session {
    project: Some(root.join("sample.review")),
    working: Some(root.join("take.changes")),
    media_root: Some(root.clone()),
    locations: Some(root.join("local")),
    ..Default::default()
  };
  image::RgbaImage::from_pixel(128, 72, image::Rgba([202, 97, 54, 255]))
    .save(root.join("image.png"))?;
  let history = run(&session, json!({"op":"init"}));
  let work = run(
    &session,
    json!({"op":"checkout","revision":history["branches"]["main"]}),
  );
  let size = json!({"width":128, "height":72});
  let at = json!({"ticks":1,"scale":2});
  let first = run(
    &session,
    json!({"op":"apply","token":work["token"],"edits":[
      {"op":"create","id":"plate","name":"Plate","object":{"kind":"media","path":"image.png","media":{"kind":"image","size":size}}},
      {"op":"create","id":"shot","name":"Shot","object":{"kind":"shot","source":"plate","duration":{"ticks":1,"scale":1},"size":size}},
      {"op":"create","id":"film","name":"Film","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},"shots":[{"id":"a","shot":"shot"}]}}
    ]}),
  );
  let measure = |token: &Value, without: Value| -> Result<Value> {
    let m = run(
      &session,
      json!({"op":"measure_color","from":{"kind":"working","token":token},
      "sequence":"film","at":at,"without":without}),
    );
    anyhow::ensure!(m["report"]["samples"] == 128 * 72, "missing measurements");
    Ok(m["report"].clone())
  };
  let before = measure(&first["token"], Value::Null)?;
  let changed = run(
    &session,
    json!({"op":"apply","token":first["token"],"edits":[
      {"op":"insert_post","id":"shot","index":0,"effect":{"kind":"grade","id":"evening","grade":{"amount":0.,"exposure":-1.,"vignette":0.45,"grain":0.35}}},
      {"op":"set_grade_value","id":"shot","pass":"evening","property":"amount","value":1.,"at":at}
    ]}),
  );
  let path = session.working.as_ref().unwrap();
  let saved = fs::read(path)?;
  let graded = measure(&changed["token"], Value::Null)?;
  assert!(graded != before);
  let off = measure(&changed["token"], json!({"owner":"shot","pass":"evening"}))?;
  assert!(off == before);
  assert!(measure(&changed["token"], Value::Null)? == graded);
  assert!(saved == fs::read(path)?);
  Ok(())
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
  #[cfg(unix)]
  use std::os::unix::fs::symlink;
  #[cfg(windows)]
  use std::os::windows::fs::symlink_file as symlink;
  symlink(path.join("also.png"), path.join("alias.png"))?;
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

#[test]
fn frame_ranges_are_atomic_and_replay_at_the_saved_rate() -> Result<()> {
  use review_core::Time;
  let dir = tempfile::tempdir()?;
  let path = dir.path();
  let session = Session {
    project: Some(path.join("cut.review")),
    working: Some(path.join("cut.changes")),
    media_root: Some(path.to_owned()),
    ..Default::default()
  };
  let history = History::create(session.project.as_ref().unwrap())?;
  let work = history.checkout(
    history.head(&"main".parse().unwrap())?,
    session.working.as_ref().unwrap(),
  )?;
  let token = work.status()?.token;
  let path_for = |n: u32| path.join(format!("flare_{n:04}.png"));
  let make = |n: u32, color: u8| {
    image::RgbaImage::from_pixel(160, 90, image::Rgba([color, 81, 10, 150])).save(path_for(n))
  };
  for n in 1..=12 {
    if n != 4 {
      make(n, n as u8)?;
    }
  }
  let step = Time::new(1001, 30000)?;
  let items = json!([
    {"id":"poster","name":"Poster","path":"flare_0001.png"},
    {"id":"flare","name":"Flare","path":"flare_0001.png","frames":{"count":12,"frame_duration":step}}
  ]);
  let import = json!({"op":"import","token":token,"items":items});
  let failed = run(&session, import.clone());
  assert_eq!(failed["code"], "media_error");
  assert!(failed.to_string().contains("0004.png"), "{failed}");
  assert_eq!(work.status()?.token, token);
  assert_eq!(work.state()?.project.entries().count(), 0);
  make(4, 4)?;
  let batch = serde_json::from_value::<Vec<review_agent::ImportItem>>(items.clone())?;
  let options = review_agent::MediaWrite {
    token,
    actor: review_store::Actor::Agent,
    folder_generation: None,
    full: false,
  };
  use review_agent::ImportStep::{Checking, Commit};
  for interrupt in [Checking(0), Checking(3), Checking(13), Commit] {
    let mut stopped = false;
    let cancelled = session.import_media_while(options, &batch, |next| {
      stopped = next == interrupt;
      !stopped
    });
    assert!(stopped && cancelled.is_err());
    assert_eq!(work.status()?.token, token);
    assert_eq!(work.state()?.project.entries().count(), 0);
  }
  let scan = run(&session, json!({"op":"media_report"}));
  assert_eq!(scan["report"]["frame_runs"][0]["count"], 12);
  let loaded = run(&session, import.clone());
  assert_eq!(loaded["dirty"], true, "{loaded}");
  assert_eq!(run(&session, import)["code"], "stale_working_copy");
  let added = run(
    &session,
    json!({"op":"apply","token":loaded["token"],"edits":[
      {"op":"create","id":"pick","name":"Flash","object":{"kind":"clip","source":"flare","span":{"start":step,"duration":step.times(6)?}}}
    ]}),
  );
  let report = run(&session, json!({"op":"media_report"}));
  assert_eq!(report["report"]["available"], json!([]));
  assert_eq!(report["report"]["sources"]["poster"]["state"], "sample");
  assert_eq!(
    run(
      &session,
      json!({"op":"find_sources","filter":{"content":"frames"}})
    )["total"],
    2
  );
  let at = step.times(2)?;
  let query = json!({"op":"frame_member","id":"pick","at":at});
  let sample = run(&session, query.clone());
  assert_eq!(sample["number"], 4, "{sample}");
  assert_eq!(sample["at"], json!(step.times(3)?));
  let published = run(
    &session,
    json!({"op":"publish","token":added["token"],"branch":"main","message":"Flare before the cut"}),
  );
  assert!(published["base"].is_string(), "{published}");
  for n in 1..=12 {
    fs::rename(path_for(n), path_for(1000 + n))?;
  }
  let renamed = run(
    &session,
    json!({"op":"relink","token":work.status()?.token,"id":"flare","path":"flare_1001.png"}),
  );
  assert_eq!(renamed["dirty"], true, "{renamed}");
  assert_eq!(run(&session, query.clone())["number"], 1004);
  let past = run(
    &session,
    json!({"op":"frame_member","id":"pick","at":at,"revision":published["base"]}),
  );
  assert_eq!(past, sample);
  let undo = run(&session, json!({"op":"undo","token":renamed["token"]}));
  assert_eq!(run(&session, query.clone()), sample);
  let redo = run(&session, json!({"op":"redo","token":undo["token"]}));
  assert_eq!(run(&session, query)["number"], 1004);
  make(1009, 200)?;
  let wrong = run(
    &session,
    json!({"op":"verify_media","id":"flare","full":true}),
  );
  assert_eq!(wrong["code"], "media_error");
  assert!(wrong.to_string().contains("1009.png"), "{wrong}");
  assert_eq!(json!(work.status()?.token), redo["token"]);
  Ok(())
}

/// Replacing one already-read file while a later pass is checked must
/// never create a broken first asset or a partial undo entry.
#[test]
fn a_batch_rechecks_earlier_stills_and_renders_just_before_commit() -> Result<()> {
  use review_agent::ImportStep::{Checking, Commit};
  let dir = tempfile::tempdir()?;
  let path = dir.path();
  let project = path.join("cut.review");
  let working = path.join("cut.changes");
  let session = Session {
    project: Some(project.clone()),
    working: Some(working.clone()),
    media_root: Some(path.to_owned()),
    ..Default::default()
  };
  let history = History::create(&project)?;
  let work = history.checkout(history.head(&"main".parse().unwrap())?, &working)?;
  let options = review_agent::MediaWrite {
    token: work.status()?.token,
    actor: review_store::Actor::Agent,
    folder_generation: None,
    full: false,
  };
  let frames = json!({"count":3,"frame_duration":{"ticks":1,"scale":24}});
  for n in 1..=6 {
    image::RgbaImage::from_pixel(4, 4, image::Rgba([n as u8, 8, 14, 255]))
      .save(path.join(format!("fog_{n}.png")))?;
  }
  let before = (fs::read(&project)?, fs::read(&working)?);
  for (first, changed, during) in [
    (Value::Null, "fog_1.png", 2),
    (frames.clone(), "fog_2.png", 4),
  ] {
    let batch = serde_json::from_value::<Vec<review_agent::ImportItem>>(json!([
      {"id":"near","name":"Near","path":"fog_1.png","frames":first},
      {"id":"far","name":"Far","path":"fog_4.png","frames":frames}
    ]))?;
    let file = path.join(changed);
    let bytes = fs::read(&file)?;
    for change in ["edit", "replace", "remove", "move"] {
      let mut modified = false;
      let mut committing = false;
      let backup = path.join("old.png");
      let result = session.import_media_while(options, &batch, |step| {
        committing |= step == Commit;
        if step == Checking(during) && !modified {
          modified = true;
          match change {
            "edit" => fs::write(&file, [0; 12]).unwrap(),
            "replace" => {
              let replacement = path.join("new.png");
              fs::write(&replacement, vec![0; bytes.len()]).unwrap();
              fs::rename(replacement, &file).unwrap();
            }
            "remove" => fs::remove_file(&file).unwrap(),
            _ => fs::rename(&file, &backup).unwrap(),
          }
        }
        true
      });
      assert!(
        modified && !committing && result.is_err(),
        "{changed} {change}"
      );
      let message = format!("{:#}", result.unwrap_err());
      assert!(message.contains(changed), "{message}");
      assert_eq!(work.status()?.token, options.token);
      assert_eq!((fs::read(&project)?, fs::read(&working)?), before);
      if backup.is_file() {
        fs::rename(&backup, &file)?;
      }
      fs::write(&file, &bytes)?;
    }
  }
  Ok(())
}
