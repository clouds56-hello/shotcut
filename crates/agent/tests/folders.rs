use anyhow::{Result, ensure};
use review_agent::Session;
use review_store::History;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, path::Path};

fn run(session: &Session, op: Value) -> Result<Value> {
  let response = session.respond(&serde_json::to_vec(&op)?);
  ensure!(response.ok, "{op} failed: {:?}", response.error);
  Ok(response.data.unwrap())
}
fn rejected(session: &Session, op: Value) -> Result<()> {
  let response = session.respond(&serde_json::to_vec(&op)?);
  ensure!(!response.ok, "unexpected success: {op}");
  Ok(())
}
fn put(path: &Path, red: u8) -> Result<()> {
  image::RgbaImage::from_pixel(32, 16, image::Rgba([red, 70, 20, 255])).save(path)?;
  Ok(())
}

#[test]
fn reconnect_two_cuts_and_history_without_copying_or_rewriting_sources() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let here = dir.path().canonicalize()?;
  let root = here.join("project");
  let local = here.join("private");
  let card = here.join("external");
  for p in [&card, &root] {
    fs::create_dir(p)?;
  }
  let film = root.join("cut.review");
  let work = root.join("take.changes");
  let other = root.join("other.changes");
  let session = Session {
    project: Some(film.clone()),
    working: Some(work.clone()),
    media_root: Some(root.clone()),
    locations: Some(local.clone()),
    ..Default::default()
  };
  let history = History::create(&film)?;
  let state = history
    .checkout(history.head(&"main".parse().unwrap())?, &work)?
    .status()?;
  put(&root.join("001.png"), 23)?;
  put(&card.join("001.png"), 209)?;
  put(&card.join("002.png"), 155)?;
  let list = run(&session, json!({"op":"folders"}))?;
  assert_eq!(list["folders"], json!([]));
  assert!(!local.exists());
  let external = Session {
    source_folder: Some(card.clone()),
    ..session.clone()
  };
  let request = json!({"op":"connect_folder","token":state.token,"folder":"card-a","generation":list["generation"]});
  rejected(&session, request.clone())?;
  rejected(
    &session,
    json!({"op":"check_folder","folder":"card-a","token":state.token,"source_folder":card}),
  )?;
  let attach = run(&external, request.clone())?;
  rejected(&external, request)?;
  assert_eq!(
    run(&session, json!({"op":"scan_media","folder":"card-a"}))?,
    json!(["001.png", "002.png"])
  );
  let import = run(
    &session,
    json!({"op":"import","token":state.token,"folder_generation":attach["generation"],"full":true,"items":[
      {"id":"home","name":"Plate","path":"001.png"},
      {"id":"plate","name":"Plate","folder":"card-a","path":"001.png"},
      {"id":"second","name":"Other","folder":"card-a","path":"002.png"}
    ]}),
  )?;
  let checked = run(&session, json!({"op":"media_report"}))?;
  for id in ["home", "plate", "second"] {
    assert_eq!(checked["report"]["sources"][id]["state"], "sample");
  }
  assert_eq!(
    run(
      &session,
      json!({"op":"verify_media","id":"plate","full":true})
    )?["folder"],
    "card-a"
  );
  assert_eq!(
    run(&session, json!({"op":"find_sources","query":"CARD-A/001"}))?["items"][0]["id"],
    "plate"
  );
  let size = json!({"width":32,"height":16});
  let sequence = run(
    &session,
    json!({"op":"apply","token":import["token"],"edits":[
      {"op":"create","id":"angle","name":"Angle","object":{"kind":"shot","source":"plate","size":size,"duration":{"ticks":2,"scale":1}}},
      {"op":"create","id":"film","name":"Film","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},"shots":[{"shot":"angle","id":"place"}]}}
    ]}),
  )?;
  let saved = run(
    &session,
    json!({"op":"publish","token":sequence["token"],"branch":"main","message":"First angle"}),
  )?;
  let sibling = Session {
    working: Some(other.clone()),
    ..session.clone()
  };
  run(&sibling, json!({"op":"checkout","revision":saved["base"]}))?;
  let documents = || -> Result<_> { Ok([fs::read(&film)?, fs::read(&work)?, fs::read(&other)?]) };
  let before = documents()?;
  let private = here.as_os_str().as_encoded_bytes();
  for bytes in &before {
    assert!(!bytes.windows(private.len()).any(|w| w == private));
  }
  assert_eq!(fs::read_dir(&root)?.count(), 4);
  let relocated = here.join("moved");
  fs::rename(&card, &relocated)?;
  let missing = run(&session, json!({"op":"media_report"}))?;
  assert_eq!(missing["report"]["sources"]["plate"]["state"], "missing");
  assert_eq!(missing["report"]["sources"]["home"]["state"], "sample");
  let moved = Session {
    source_folder: Some(relocated.clone()),
    ..session.clone()
  };
  let verify = json!({"op":"check_folder","token":saved["token"],"folder":"card-a"});
  let check = run(&moved, verify.clone())?;
  assert_eq!(check["full"], 2);
  let reconnect = json!({"op":"connect_folder","token":saved["token"],"generation":attach["generation"],"folder":"card-a"});
  fs::copy(root.join("001.png"), relocated.join("001.png"))?;
  assert_eq!(
    run(&moved, verify.clone())?["problems"]["plate"],
    "different"
  );
  rejected(&moved, reconnect.clone())?;
  put(&relocated.join("001.png"), 209)?;
  fs::rename(relocated.join("002.png"), relocated.join("held.png"))?;
  rejected(&moved, reconnect.clone())?;
  assert_eq!(
    run(&moved, verify.clone())?["problems"]["second"],
    "missing"
  );
  fs::rename(relocated.join("held.png"), relocated.join("002.png"))?;
  let current = run(&moved, reconnect)?;
  rejected(
    &moved,
    json!({"op":"import","token":saved["token"],"folder_generation":attach["generation"],"items":[
    {"id":"stale","folder":"card-a","path":"002.png","name":"Old selection"}]}),
  )?;
  rejected(
    &moved,
    json!({"op":"relink","token":saved["token"],"folder_generation":attach["generation"],
    "id":"second","folder":"card-a","path":"002.png"}),
  )?;
  let old = Session {
    working: None,
    ..session.clone()
  };
  for (s, revision) in [
    (&session, Value::Null),
    (&sibling, Value::Null),
    (&old, saved["base"].clone()),
  ] {
    let status = run(
      s,
      json!({"op":"media_report","revision":revision,"folder":"card-a"}),
    )?;
    assert_eq!(status["report"]["sources"]["plate"]["state"], "sample");
    assert_eq!(status["report"]["available"], json!([]));
  }
  let still = here.join("result.png");
  let render = Session {
    output: Some(still.clone()),
    ..old
  };
  run(
    &render,
    json!({"op":"render_frame","sequence":"film","at":{"ticks":0,"scale":1},"from":{"kind":"revision","revision":saved["base"]}}),
  )?;
  let frame = image::open(still)?.to_rgb8();
  assert!(frame.get_pixel(8, 5)[0].abs_diff(209) <= 2);
  assert_eq!(local.metadata()?.permissions().mode() & 0o077, 0);
  let disconnect = json!({"op":"disconnect_folder","token":saved["token"],"generation":current["generation"],"folder":"card-a"});
  run(&session, disconnect.clone())?;
  rejected(&session, disconnect)?;
  rejected(&session, json!({"op":"verify_media","id":"plate"}))?;
  assert_eq!(
    run(&session, json!({"op":"folders"}))?["folders"][0]["connected"],
    false
  );
  assert_eq!(
    run(&session, json!({"op":"media_report"}))?["report"]["sources"]["plate"]["state"],
    "missing"
  );
  assert!(documents()? == before);
  assert!(!root.join("002.png").exists());
  Ok(())
}

#[test]
fn check_only_additional_originals_of_the_requested_reference() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let here = dir.path().canonicalize()?;
  let card = here.join("A");
  let new_disk = here.join("B");
  fs::create_dir(&card)?;
  let file = here.join("edit.review");
  let work = here.join("edit.changes");
  let history = History::create(&file)?;
  let state = history
    .checkout(history.head(&"main".parse().unwrap())?, &work)?
    .status()?;
  let host = Session {
    project: Some(file.clone()),
    working: Some(work.clone()),
    media_root: Some(here.clone()),
    locations: Some(here.join("locations")),
    source_folder: Some(card.clone()),
    ..Default::default()
  };
  put(&card.join("sky.png"), 99)?;
  put(&card.join("hill.png"), 114)?;
  let initial = run(&host, json!({"op":"folders"}))?;
  let attach = run(
    &host,
    json!({"op":"connect_folder","token":state.token,"generation":initial["generation"],"folder":"card-a"}),
  )?;
  let imported = run(
    &host,
    json!({"op":"import","token":state.token,"folder_generation":attach["generation"],"full":true,"items":[
      {"id":"sky","path":"sky.png","name":"Sky","folder":"card-a"},
      {"id":"hill","path":"hill.png","name":"Hill","folder":"card-a"}
    ]}),
  )?;
  let saved = run(
    &host,
    json!({"op":"publish","token":imported["token"],"branch":"main","message":"Two plates"}),
  )?;
  let reference = json!({"kind":"revision","revision":saved["base"]});
  let edit = run(
    &host,
    json!({"op":"apply","token":saved["token"],"edits":[{"op":"remove","id":"hill"}]}),
  )?;
  let token = &edit["token"];
  let snapshots = || -> Result<_> { Ok((fs::read(&file)?, fs::read(&work)?)) };
  let before = snapshots()?;
  let fronts = run(&host, json!({"op":"folders","reference":reference}))?;
  let row = &fronts["folders"][0];
  assert_eq!(row["files"], 1);
  assert_eq!(row["reference_only"], 1);
  assert_eq!(
    run(&host, json!({"op":"folders"}))?["folders"][0]["reference_only"],
    0
  );
  let check = json!({"op":"check_folder","folder":"card-a","token":token,"reference":reference});
  let verified = run(&host, check.clone())?;
  assert_eq!(verified["current_location"], true);
  assert_eq!(verified["full"], 1);
  assert_eq!(verified["reference_only"]["full"], 1);
  assert!(!verified.to_string().contains(here.to_str().unwrap()));
  let conflict = run(
    &host,
    json!({"op":"check_folder","folder":"card-b","token":token}),
  )?;
  assert_eq!(conflict["assigned_to"], "card-a");
  assert_eq!(conflict["problems"], json!({}));
  rejected(
    &host,
    json!({"op":"connect_folder","token":token,"folder":"card-b","generation":fronts["generation"]}),
  )?;
  rejected(
    &host,
    json!({"op":"folders","reference":{"kind":"base","token":saved["token"]}}),
  )?;
  let unrelated = here.join("other.review");
  let second = History::create(&unrelated)?;
  rejected(
    &Session {
      project: Some(unrelated),
      ..host.clone()
    },
    json!({"op":"folders","reference":{"kind":"revision","revision":second.head(&"main".parse().unwrap())?}}),
  )?;

  fs::rename(&card, &new_disk)?;
  let moved = Session {
    source_folder: Some(new_disk.clone()),
    ..host.clone()
  };
  let mut request = json!({"op":"connect_folder","token":token,"folder":"card-a","generation":fronts["generation"],"reference":reference});
  put(&new_disk.join("hill.png"), 19)?;
  let wrong = run(&moved, check.clone())?;
  assert_eq!(wrong["reference_only"]["problems"]["hill"], "different");
  assert_eq!(wrong["verified"], 1);
  assert_eq!(wrong["current_location"], false);
  let subset = run(
    &moved,
    json!({"op":"check_folder","token":token,"folder":"card-a"}),
  )?;
  assert_eq!(subset["verified"], 1);
  assert!(subset.get("reference_only").is_none());
  let mut partial = request.clone();
  partial["allow_missing"] = json!(true);
  rejected(&moved, partial.clone())?;
  fs::rename(new_disk.join("hill.png"), new_disk.join("aside.png"))?;
  assert_eq!(
    run(&moved, check.clone())?["reference_only"]["problems"]["hill"],
    "missing"
  );
  rejected(&moved, request.clone())?;
  fs::rename(new_disk.join("sky.png"), new_disk.join("aside-2.png"))?;
  rejected(&moved, partial.clone())?;
  fs::rename(new_disk.join("aside-2.png"), new_disk.join("sky.png"))?;
  let current = run(&moved, partial)?;
  rejected(&moved, request.clone())?;
  request["generation"] = current["generation"].clone();
  put(&new_disk.join("hill.png"), 114)?;
  assert_eq!(run(&moved, request)?["generation"], current["generation"]);
  ensure!(snapshots()? == before);

  // Same folder, path and object ID, different recording.
  put(&new_disk.join("sky.png"), 212)?;
  let mut media = run(
    &moved,
    json!({"op":"inspect_media","folder":"card-a","path":"sky.png","full":true}),
  )?;
  media["kind"] = json!("media");
  let newer = run(
    &moved,
    json!({"op":"apply","token":token,"edits":[{"op":"replace","id":"sky","object":media}]}),
  )?;
  let identities = run(
    &moved,
    json!({"op":"check_folder","token":newer["token"],"folder":"card-a","reference":reference}),
  )?;
  assert_eq!(identities["verified"], 1);
  assert_eq!(identities["reference_only"]["verified"], 1);
  assert_eq!(identities["reference_only"]["problems"]["sky"], "different");
  Ok(())
}
