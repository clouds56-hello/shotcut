//! The same portable edit must survive a move across transports. All
//! services are loopback only and expose just the generated fixtures.
use super::*;
use review_core::{Edit, Effect, Grade, Lookup, TableSpace, Time};
use std::{path::PathBuf, process::Command};
use uuid::Uuid;

#[path = "../../../../tools/fixtures/smb.rs"]
mod fixture;
use fixture::loopback;
#[path = "../../../../tools/fixtures/storage.rs"]
mod storage;

#[test]
fn opendal_webdav_and_s3_decode_in_place_and_move_to_a_local_folder() -> Result<()> {
  for s3 in [false, true] {
    let server = storage::Server::start()?;
    let uri = if s3 { server.s3() } else { server.dav() };
    let temp = tempfile::tempdir()?;
    workflow(temp.path(), temp.path(), Some(uri.into()), Some(&server))?;
    let stats = server.stats();
    use std::sync::atomic::Ordering::SeqCst;
    assert_eq!(stats.unexpected.load(SeqCst), 0);
    assert!(stats.conditional.load(SeqCst) > 10);
    assert!(stats.largest.load(SeqCst) <= 1024 * 1024);
  }
  Ok(())
}

#[test]
#[ignore = "requires an existing loopback SMB share on the local fixture drive"]
fn footage_stills_and_a_shared_look_survive_loss_and_verified_reconnect() -> Result<()> {
  let parent = std::env::var_os("CLIP_REVIEW_SMB_FIXTURES").expect("set CLIP_REVIEW_SMB_FIXTURES");
  let base = PathBuf::from(parent).canonicalize()?;
  loopback(&base, false)?;
  let temp = tempfile::tempdir_in(base)?;
  workflow(temp.path(), temp.path(), None, None)
}

pub(super) fn authenticated() -> Result<()> {
  let address = review_media::RemoteAddress::parse(&std::env::var("CLIP_REVIEW_TEST_SHARE")?)?;
  ensure!(address.is_loopback(), "use an isolated loopback fixture");
  let source = tempfile::Builder::new().prefix("generated-").tempdir_in(
    std::env::var_os("CLIP_REVIEW_TEST_SOURCE").expect("set CLIP_REVIEW_TEST_SOURCE"),
  )?;
  let segment = source.path().file_name().unwrap().to_str().unwrap();
  let uri = format!("{}/{segment}/Camera%20A", address.as_str());
  let temp = tempfile::tempdir()?;
  workflow(temp.path(), source.path(), Some(uri.into()), None)
}

fn workflow(
  home: &Path,
  card: &Path,
  provider: Option<PathBuf>,
  server: Option<&storage::Server>,
) -> Result<()> {
  let portable = provider.is_some();
  let from_s3 = provider
    .as_deref()
    .and_then(Path::to_str)
    .is_some_and(|uri| uri.starts_with("s3+http://"));
  let original = card.join("Camera A");
  let nested = original.join("雪 景");
  fs::create_dir_all(&nested)?;
  put(&nested.join("plate.png"), 192)?;
  put(&nested.join("frame_01.png"), 32)?;
  put(&nested.join("frame_02.png"), 224)?;
  fs::write(
    nested.join("cool.cube"),
    "LUT_3D_SIZE 2\n0 0 0\n0.8 0 0\n0 1 0\n0.8 1 0\n0 0 1\n0.8 0 1\n0 1 1\n0.8 1 1\n",
  )?;
  let status = Command::new("ffmpeg")
    .current_dir(&nested)
    .args([
      "-v",
      "error",
      "-f",
      "lavfi",
      "-i",
      "testsrc2=size=320x180:rate=10:duration=1",
      "-f",
      "lavfi",
      "-i",
      "sine=frequency=410:sample_rate=48000:duration=1",
      "-c:a",
      "aac",
      "-c:v",
      "libx264",
      "-pix_fmt",
      "yuv420p",
      "take.mp4",
    ])
    .status()?;
  ensure!(status.success(), "Could not generate the clip");
  let paths = [
    "雪 景/cool.cube",
    "雪 景/frame_01.png",
    "雪 景/frame_02.png",
    "雪 景/plate.png",
    "雪 景/take.mp4",
  ];
  let originals = || -> Result<_> {
    paths
      .map(|name| fs::read(original.join(name)))
      .into_iter()
      .collect::<Result<Vec<_>, _>>()
      .map_err(Into::into)
  };
  let before = originals()?;
  if let Some(server) = server {
    for (name, data) in paths.iter().zip(&before) {
      server.put(name, data.clone());
    }
  }
  let root = home.join("project");
  fs::create_dir(&root)?;
  let mut s = Session {
    project: Some(root.join("demo.review")),
    working: Some(root.join("edit.changes")),
    locations: Some(home.join("settings")),
    media_root: Some(root.clone()),
    source_folder: Some(match provider {
      Some(uri) => uri,
      None => loopback(&original, true)?,
    }),
    ..Session::default()
  };
  let branch = run(&s, json!({"op":"init"}))?;
  let token = run(
    &s,
    json!({"op":"checkout","revision":branch["branches"]["main"]}),
  )?;
  let connect = |token: &Value, generation: &Value| {
    json!({
      "op":"connect_folder","token":token,"folder":"rushes","generation":generation
    })
  };
  let check = run(
    &s,
    json!({"op":"check_folder","folder":"rushes","token":token["token"]}),
  )?;
  assert_eq!(check["generation"], json!(Uuid::nil()));
  assert!(!check.to_string().contains("127.0.0.1"));
  let live = run(&s, connect(&token["token"], &json!(Uuid::nil())))?;
  let live = if portable {
    // A confirmed service login can select a new account on the same URI.
    // Stale selections must not carry into that new session.
    let request = connect(&token["token"], &live["generation"]);
    let renewed = run(&s, request.clone())?;
    assert_ne!(renewed["generation"], live["generation"]);
    rejected(&s, request)?;
    rejected(
      &s,
      json!({
        "op":"import","token":token["token"],"folder_generation":live["generation"],
        "items":[{"id":"obsolete","name":"Still","folder":"rushes","path":paths[3]}]
      }),
    )?;
    renewed
  } else {
    live
  };
  assert_eq!(
    run(&s, json!({"op":"folders"}))?["folders"][0]["network"],
    true
  );
  let scan = json!({"op":"scan_media","folder":"rushes"});
  assert_eq!(run(&s, scan.clone())?, json!(paths));
  for path in [
    "../demo.review",
    "smb://outside/card/take.mp4",
    "smb-rs://outside/card/take.mp4",
    "s3://outside/card/take.mp4",
    "webdavs://outside/card/take.mp4",
    r"\\outside\card\take.mp4",
    "other.mp4:stream",
  ] {
    rejected(
      &s,
      json!({"op":"import","token":token["token"],"items":[{"id":"bad","name":"Escape","path":path,"folder":"rushes"}]}),
    )?;
  }
  let mut items = ["cool", "plate", "take"]
    .into_iter()
    .zip([paths[0], paths[3], paths[4]])
    .map(|(id, path)| json!({"id":id,"name":id,"path":path,"folder":"rushes"}))
    .collect::<Vec<_>>();
  items.push(
    json!({"id":"frames","name":"Plates","path":paths[1],"folder":"rushes",
    "frames":{"count":2,"frame_duration":Time::millis(100)}}),
  );
  let added = run(
    &s,
    json!({"op":"import","token":token["token"],"full":true,
    "folder_generation":live["generation"],"items":items}),
  )?;
  let size = json!({"width":320,"height":180});
  let look = Edit::InsertPost {
    id: "film".parse().unwrap(),
    index: 0,
    effect: Box::new(Effect::Grade {
      id: "morning".parse().unwrap(),
      grade: Box::new(Grade {
        lut: Some(Lookup {
          source: "cool".parse().unwrap(),
          space: TableSpace::Srgb,
          amount: 0.9,
        }),
        contrast: 1.1,
        ..Grade::default()
      }),
    }),
  };
  let edit = run(
    &s,
    json!({"op":"apply","token":added["token"],"edits":[
      {"op":"create","id":"moving","name":"Moving","object":{"kind":"shot","size":size,"duration":Time::millis(500),"source":"take"}},
      {"op":"create","id":"still","name":"Still","object":{"kind":"shot","size":size,"duration":Time::millis(300),"source":"plate"}},
      {"op":"create","id":"render","name":"Render","object":{"kind":"shot","size":size,"duration":Time::millis(200),"source":"frames"}},
      {"op":"create","id":"film","name":"Cut","object":{"kind":"sequence","size":size,"frame_duration":Time::millis(100),
        "shots":[{"id":"one","shot":"moving"},{"id":"two","shot":"still"},{"id":"three","shot":"render"}],
        "audio":[{"id":"sound","source":"take","offset":Time::millis(100),
                  "span":{"start":Time::ZERO,"duration":Time::millis(800)}}]}},look
    ]}),
  )?;
  let saved = run(
    &s,
    json!({"op":"publish","token":edit["token"],"branch":"main","message":"First cut"}),
  )?;
  let docs = || -> Result<_> {
    Ok([
      fs::read(root.join("demo.review"))?,
      fs::read(root.join("edit.changes"))?,
    ])
  };
  let frozen = docs()?;
  for data in &frozen {
    for private in [
      "localhost",
      "Camera A",
      "smb://",
      "smb-rs://",
      "sftp://",
      "127.0.0.1",
      "webdav://",
      "s3+http://",
    ] {
      assert!(
        !data
          .windows(private.len())
          .any(|bytes| bytes == private.as_bytes())
      );
    }
  }
  let from = json!({"kind":"revision","revision":saved["base"]});
  let frame = json!({"op":"render_frame","from":from,"sequence":"film","at":Time::millis(300)});
  s.source_folder = None;
  let levels = json!({"op":"measure_audio","from":from,"sequence":"film"});
  let measured = run(&s, levels.clone())?;
  assert!(measured["report"]["output"]["peak"][0].as_f64().unwrap() > 0.01);
  assert_eq!(measured["report"]["output"]["samples"], 48000);
  assert_eq!(run(&s, json!({"op":"proxies"}))?["bytes"], 0);
  s.output = Some(home.join("before.png"));
  run(&s, frame.clone())?;
  s.output = Some(home.join("cut.mp4"));
  let export = json!({"op":"export","from":from,"sequence":"film","hardware":false,"record":false});
  let movie = run(&s, export.clone())?;
  assert_eq!(movie["output"]["frames"], 10);
  assert!(before == originals()?);
  // Import, rendering and delivery are all in place. A user can opt in
  // to just the five frames of this shot and later recover their space.
  assert_eq!(run(&s, json!({"op":"proxies"}))?["bytes"], 0);
  let prepare = json!({"op":"prepare_proxies","token":saved["token"],"ids":["moving"]});
  let prepared = run(&s, prepare.clone())?;
  let local = &prepared["local"];
  let bytes = local["bytes"].as_u64().unwrap();
  assert!(bytes > 0);
  assert_eq!(local["pieces"][0]["frames"], 5);
  assert!(!local.to_string().contains("localhost"));
  let cache = home.join("settings/Previews").join(
    review_store::WorkingCopy::open(root.join("edit.changes"))?
      .status()?
      .project
      .to_string(),
  );
  let stored = || -> Result<u64> {
    let mut size = 0;
    for file in fs::read_dir(&cache)? {
      let file = file?;
      if file.path().extension().is_some_and(|ext| ext == "mp4") {
        size += file.metadata()?.len();
      }
    }
    Ok(size)
  };
  assert_eq!(stored()?, bytes);
  assert!(frozen == docs()?);
  // Keep the table and still online so that only the original covered
  // by the prepared interval is missing. Retry the very same destination.
  let retry = home.join("retry");
  fs::create_dir(&retry)?;
  s.output = Some(retry.join("cut.mp4"));
  let video = original.join(paths[4]);
  let parked = card.join("parked.mp4");
  fs::rename(&video, &parked)?;
  if let Some(server) = server {
    server.remove(paths[4]);
  }
  let denied = s.respond(&serde_json::to_vec(&export)?);
  assert!(!denied.ok);
  let error = denied.error.unwrap();
  assert_eq!(error["code"], "media_error");
  assert!(!error.to_string().contains("localhost"));
  assert!(!error.to_string().contains("127.0.0.1"));
  assert!(fs::read_dir(&retry)?.next().is_none());
  assert_eq!(stored()?, bytes);
  assert!(frozen == docs()?);
  fs::rename(parked, video)?;
  if let Some(server) = server {
    server.put(paths[4], before[4].clone());
  }
  assert_eq!(run(&s, export)?["output"]["frames"], 10);
  assert!(retry.join("cut.mp4").is_file());
  let relocated = home.join("Camera B");
  if home == card {
    fs::rename(&original, &relocated)?;
  } else {
    fs::rename(&original, card.join("away"))?;
    fs::create_dir_all(relocated.join("雪 景"))?;
    for (path, data) in paths.iter().zip(&before) {
      fs::write(relocated.join(path), data)?;
    }
  }
  if let Some(server) = server {
    for name in paths {
      server.remove(name);
    }
  }
  let report = run(&s, json!({"op":"media_report","folder":"rushes"}))?;
  assert_eq!(report["report"]["sources"]["take"]["state"], "missing");
  s.output = Some(home.join("after.png"));
  rejected(&s, frame.clone())?;
  assert!(!home.join("after.png").exists());
  assert_eq!(stored()?, bytes);
  let generation = if portable {
    // Restore directly on a different service. Neither the old account
    // nor the user's optional preview can validate the new location.
    use std::sync::atomic::Ordering::SeqCst;
    let replacement = storage::Server::start()?;
    for (name, data) in paths.iter().zip(&before) {
      replacement.put(name, data.clone());
    }
    let uri = if from_s3 {
      replacement.dav()
    } else {
      replacement.s3()
    };
    s.source_folder = Some(uri.into());
    let request = connect(&saved["token"], &live["generation"]);
    replacement.put(paths[3], before[2].clone());
    rejected(&s, request.clone())?;
    assert_eq!(
      run(&s, json!({"op":"folders"}))?["generation"],
      live["generation"]
    );
    assert!(frozen == docs()?);

    replacement.put(paths[3], before[3].clone());
    let moved = run(&s, request.clone())?;
    assert_ne!(moved["generation"], live["generation"]);
    assert!(!moved.to_string().contains("127.0.0.1"));
    rejected(&s, request)?;
    s.source_folder = None;
    assert_eq!(run(&s, scan.clone())?, json!(paths));
    let stats = replacement.stats();
    let prior = stats.ranges.load(SeqCst);
    s.output = Some(home.join("moved.png"));
    run(&s, frame.clone())?;
    assert!(stats.ranges.load(SeqCst) > prior);
    assert!(
      image::open(home.join("before.png"))?.to_rgb8()
        == image::open(home.join("moved.png"))?.to_rgb8()
    );
    assert!(run(&s, levels.clone())? == measured);
    assert_eq!(stats.unexpected.load(SeqCst), 0);
    assert_eq!(stored()?, bytes);
    assert!(frozen == docs()?);
    s.output = Some(home.join("after.png"));
    moved["generation"].clone()
  } else {
    live["generation"].clone()
  };
  s.source_folder = Some(if portable {
    relocated.clone()
  } else {
    loopback(&relocated, false)?
  });
  let reconnect = connect(&saved["token"], &generation);
  put(&relocated.join(paths[3]), 5)?;
  rejected(&s, reconnect.clone())?;
  fs::write(relocated.join(paths[3]), &before[3])?;
  run(&s, reconnect)?;
  s.source_folder = None;
  assert_eq!(run(&s, scan)?, json!(paths));
  assert!(run(&s, levels)? == measured);
  let again = run(&s, prepare)?;
  assert_eq!(&again["local"], local);
  assert_eq!(again["plan"]["tasks"][0]["reuse"], true);
  assert_eq!(stored()?, bytes);
  let cleared = run(
    &s,
    json!({"op":"clear_proxies","generation":local["generation"],"ids":["moving"]}),
  )?;
  assert_eq!(cleared["removed_bytes"], bytes);
  assert_eq!(cleared["bytes"], 0);
  assert_eq!(stored()?, 0);
  run(&s, frame)?;
  assert!(
    image::open(home.join("before.png"))?.to_rgb8()
      == image::open(home.join("after.png"))?.to_rgb8()
  );
  assert!(frozen == docs()?);
  for (path, bytes) in paths.iter().zip(before) {
    assert!(fs::read(relocated.join(path))? == bytes);
  }
  Ok(())
}

#[test]
fn cancel_a_large_service_import_and_a_reconnection_check_between_ranges() -> Result<()> {
  use review_agent::{ImportStep, MediaWrite};
  use std::sync::atomic::Ordering::SeqCst;
  let server = storage::Server::start()?;
  let temp = tempfile::tempdir()?;
  let base = temp.path();
  let work = base.join("edit.changes");
  let project = base.join("cut.review");
  let history = History::create(&project)?;
  let state = history
    .checkout(history.head(&"main".parse().unwrap())?, &work)?
    .status()?;
  // A valid PNG header followed by enough data to require several
  // verification batches. Inspection alone cannot supply a full identity.
  let source = base.join("poster.png");
  put(&source, 123)?;
  let mut data = fs::read(&source)?;
  data.resize(12 * 1024 * 1024, 0);
  server.put("雪/poster.png", data);
  let session = Session {
    working: Some(work.clone()),
    project: Some(project),
    locations: Some(base.join("private")),
    media_root: Some(base.to_owned()),
    ..Default::default()
  };
  let id = "originals".parse().unwrap();
  let uri = server.dav();
  let connected = session.connect_folder(state.token, &id, Uuid::nil(), Path::new(&uri), false)?;
  let options = MediaWrite {
    token: state.token,
    actor: review_store::Actor::Agent,
    folder_generation: Some(connected.generation),
    full: true,
  };
  let items: Vec<review_agent::ImportItem> = serde_json::from_value(json!([
    {"folder":"originals","path":"雪/poster.png","id":"poster","name":"Poster"}
  ]))?;
  let before = fs::read(&work)?;
  let stats = server.stats();
  let mut stopped = false;
  let cancelled = session.import_media_while(options, &items, |event| {
    assert!(!stopped);
    assert_eq!(event, ImportStep::Checking(0));
    stopped = stats.largest.load(SeqCst) == 1024 * 1024;
    !stopped
  });
  ensure!(stopped && cancelled.is_err());
  ensure!(stats.ranges.load(SeqCst) < 12);
  assert!(fs::read(&work)? == before);
  let imported = session.import_media(options, &items)?;
  let saved = fs::read(&work)?;
  let start = stats.ranges.load(SeqCst);
  stats.gather(5);
  let check = session.check_folder_while(imported.token, &id, Path::new(&uri), None, &|| {
    stats.active.load(SeqCst) < 4
  });
  let waiting = stats.active.load(SeqCst);
  stats.release();
  ensure!(check.is_err());
  assert_eq!(waiting, 4);
  assert_eq!(stats.ranges.load(SeqCst) - start, 4);
  let retry = session.check_folder(imported.token, &id, Path::new(&uri))?;
  assert_eq!(retry.generation, connected.generation);
  assert_eq!(retry.working.full, 1);
  assert!(fs::read(&work)? == saved);
  Ok(())
}
