use anyhow::{Result, ensure};
use review_agent::Session;
use review_core::{Id, Time};
use review_store::WorkingCopy;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};
use uuid::Uuid;

fn id(name: &str) -> Id {
  name.parse().unwrap()
}

fn run(session: &Session, request: Value) -> Result<Value> {
  let result = session.respond(&serde_json::to_vec(&request)?);
  ensure!(result.ok, "{request} failed: {:?}", result.error);
  Ok(result.data.unwrap())
}
fn rejected(session: &Session, request: Value) {
  let result = session.respond(&serde_json::to_vec(&request).unwrap());
  assert!(!result.ok, "unexpected success: {request}");
}

struct Test {
  _dir: tempfile::TempDir,
  session: Session,
  project: Uuid,
  token: Uuid,
  card: PathBuf,
  storage: PathBuf,
}

impl Test {
  fn new() -> Result<Self> {
    let dir = tempfile::tempdir()?;
    let here = dir.path().canonicalize()?;
    let card = here.join("external");
    let local = here.join("local");
    let root = here.join("project");
    fs::create_dir(&root)?;
    fs::create_dir(&card)?;
    let result = Command::new("ffmpeg")
      .args([
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=640x360:duration=3:rate=10",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
      ])
      .arg(card.join("001.mp4"))
      .status()?;
    ensure!(result.success(), "failed to create test recording");
    let session = Session {
      project: Some(root.join("cut.review")),
      working: Some(root.join("take.changes")),
      media_root: Some(root),
      locations: Some(local.clone()),
      source_folder: Some(card.clone()),
      ..Default::default()
    };
    let main = run(&session, json!({"op":"init"}))?;
    let state = run(
      &session,
      json!({"op":"checkout","revision":main["branches"]["main"]}),
    )?;
    let connected = run(
      &session,
      json!({"op":"connect_folder","token":state["token"],"folder":"card","generation":Uuid::nil()}),
    )?;
    let added = run(
      &session,
      json!({"op":"import","token":state["token"],"folder_generation":connected["generation"],"items":[
        {"id":"recording","folder":"card","path":"001.mp4","name":"The take"}
      ]}),
    )?;
    let size = json!({"width":640,"height":360});
    let t = Time::millis;
    run(
      &session,
      json!({"op":"apply","token":added["token"],"edits":[
        {"op":"create","id":"pass","name":"Pass","object":{"kind":"clip","source":"recording","span":{"start":t(250),"duration":t(1050)}}},
        {"op":"create","id":"short","name":"Detail","object":{"kind":"shot","source":"pass","size":size,"offset":t(50),"duration":t(400)}},
        {"op":"create","id":"long","name":"Wider","object":{"kind":"shot","source":"recording","size":size,"offset":t(800),"duration":t(1100)}},
        {"op":"create","id":"exit","name":"End","object":{"kind":"shot","source":"recording","size":size,"offset":t(2200),"duration":t(500)}},
        {"op":"create","id":"film","name":"Full","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":10},"shots":[{"shot":"short","id":"place"},{"shot":"exit","id":"end"}]}}
      ]}),
    )?;
    let status = WorkingCopy::open(session.working.as_ref().unwrap())?.status()?;
    let storage = local.join("Previews").join(status.project.to_string());
    Ok(Self {
      _dir: dir,
      card,
      storage,
      session,
      token: status.token,
      project: status.project,
    })
  }

  fn docs(&self) -> Result<(Vec<u8>, Vec<u8>, Vec<u8>)> {
    Ok((
      fs::read(self.session.project.as_ref().unwrap())?,
      fs::read(self.session.working.as_ref().unwrap())?,
      fs::read(self.card.join("001.mp4"))?,
    ))
  }

  fn prepare(&self, ids: &[&str]) -> Result<Value> {
    run(
      &self.session,
      json!({"op":"prepare_proxies","token":self.token,"ids":ids}),
    )
  }

  fn movies(&self) -> Result<Vec<PathBuf>> {
    Ok(
      fs::read_dir(&self.storage)?
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "mp4"))
        .collect(),
    )
  }
}

#[test]
fn prepare_share_and_remove_only_the_chosen_intervals() -> Result<()> {
  let test = Test::new()?;
  let a = &test.session;
  let docs = test.docs()?;
  let store = a.proxy_store(test.project);
  let token = test.token;
  assert!(store.stamp().is_none());
  assert_eq!(run(a, json!({"op":"proxies"}))?["bytes"], 0);
  for ids in [
    json!([]),
    json!(["recording"]),
    json!(["film"]),
    json!(["pass", "unknown"]),
  ] {
    rejected(a, json!({"op":"prepare_proxies","ids":ids,"token":token}));
  }
  let request = json!({"op":"plan_proxies","token":token,"ids":["pass","short","exit","pass"]});
  let plan = run(a, request.clone())?;
  assert_eq!(plan["tasks"].as_array().unwrap().len(), 2);
  assert!(!test.storage.exists());
  let first = test.prepare(&["pass"])?;
  let bytes = first["local"]["bytes"].as_u64().unwrap();
  assert!(bytes > 0);
  assert_eq!(first["local"]["pieces"][0]["frames"], 11);
  assert_eq!(
    first["local"]["selections"]["pass"],
    json!({"exclusive_bytes":bytes,"shared_bytes":0,"pieces":1,"missing":0})
  );
  assert_eq!(test.movies()?.len(), 1);
  let before = store.stamp().unwrap();
  let repeat = test.prepare(&["pass"])?;
  assert_eq!(repeat["local"], first["local"]);
  assert_eq!(repeat["plan"]["tasks"][0]["reuse"], true);
  assert_eq!(store.stamp().unwrap(), before);
  let shared = test.prepare(&["short"])?;
  assert_eq!(shared["local"]["bytes"], bytes);
  for id in ["pass", "short"] {
    assert_eq!(shared["local"]["selections"][id]["shared_bytes"], bytes);
    assert_eq!(shared["local"]["selections"][id]["exclusive_bytes"], 0);
  }
  assert_eq!(
    shared["local"]["pieces"][0]["owners"],
    json!(["pass", "short"])
  );
  assert_ne!(store.stamp().unwrap(), before);
  assert!(!shared.to_string().contains(test.card.to_str().unwrap()));
  let extension = test.prepare(&["long", "exit"])?;
  let tasks = extension["plan"]["tasks"].as_array().unwrap();
  assert_eq!(tasks.len(), 3);
  assert_eq!(tasks[0]["reuse"], true);
  assert_eq!(tasks[1]["window"]["start"], json!(Time::millis(1300)));
  assert_eq!(tasks[1]["window"]["end"], json!(Time::millis(1900)));
  assert_eq!(tasks[2]["window"]["start"], json!(Time::millis(2200)));
  assert_eq!(test.movies()?.len(), 3);
  rejected(
    a,
    json!({"op":"clear_proxies","generation":first["local"]["generation"],"ids":["pass"]}),
  );
  let clear = json!({"op":"clear_proxies","generation":extension["local"]["generation"],"ids":["pass","long","exit"]});
  let left = run(a, clear.clone())?;
  assert_eq!(left["bytes"], bytes);
  assert_eq!(
    left["removed_bytes"],
    extension["local"]["bytes"].as_u64().unwrap() - bytes
  );
  assert_eq!(left["shared_kept"], 1);
  assert_eq!(left["selections"]["short"]["exclusive_bytes"], bytes);
  assert_eq!(left["selections"]["short"]["shared_bytes"], 0);
  assert_eq!(left["pieces"][0]["owners"], json!(["short"]));
  rejected(a, clear);
  assert_eq!(test.movies()?.len(), 1);
  assert_eq!(test.docs()?, docs);
  fs::rename(&test.card, test.card.with_file_name("away"))?;
  let empty = run(
    a,
    json!({"op":"clear_proxies","generation":left["generation"],"ids":["short"]}),
  )?;
  assert_eq!(empty["bytes"], 0);
  assert_eq!(empty["removed_bytes"], bytes);
  assert_eq!(empty["shared_kept"], 0);
  assert!(test.movies()?.is_empty());
  Ok(())
}

#[test]
fn interruption_stale_document_and_parallel_cleanup_do_not_publish() -> Result<()> {
  let test = Test::new()?;
  let a = &test.session;
  let docs = test.docs()?;
  test.prepare(&["pass"])?;
  let store = a.proxy_store(test.project);
  let first = store.load()?.summary;
  let mut interrupted = false;
  let result = a.prepare_proxies(test.token, &[id("exit")], |update| {
    if update.frames >= 2 {
      interrupted = true;
      false
    } else {
      true
    }
  });
  assert!(interrupted && result.is_err());
  assert_eq!(store.load()?.summary.generation, first.generation);
  assert_eq!(test.movies()?.len(), 1);
  assert_eq!(test.docs()?, docs);
  let mut cleared = false;
  let result = a.prepare_proxies(test.token, &[id("long")], |update| {
    if !cleared && update.frames > 0 {
      store.clear(first.generation, &[id("pass")]).unwrap();
      cleared = true;
    }
    true
  });
  assert!(cleared && result.is_err());
  assert_eq!(store.load()?.summary.bytes, 0);
  assert!(test.movies()?.is_empty());
  assert_eq!(test.docs()?, docs);
  let mut edited = false;
  let result = a.prepare_proxies(test.token, &[id("short")], |update| {
    if !edited && update.frames > 0 {
      run(a, json!({"op":"undo","token":test.token})).unwrap();
      edited = true;
    }
    true
  });
  assert!(edited && result.is_err());
  assert!(test.movies()?.is_empty());
  assert_eq!(store.load()?.summary.bytes, 0);
  assert!(fs::read_dir(&test.storage)?.all(|entry| !entry.unwrap().path().is_dir()));
  Ok(())
}

#[test]
fn reconnect_a_moved_folder_and_repair_only_a_damaged_movie() -> Result<()> {
  let test = Test::new()?;
  let a = &test.session;
  let first = test.prepare(&["pass", "exit"])?;
  let store = a.proxy_store(test.project);
  let moved = test.card.with_file_name("reconnected");
  let mut reconnected = false;
  let result = a.prepare_proxies(test.token, &[id("long")], |update| {
    if !reconnected && update.frames > 0 {
      fs::create_dir(&moved).unwrap();
      fs::copy(test.card.join("001.mp4"), moved.join("001.mp4")).unwrap();
      let map = a.folder_store(test.project).load().unwrap();
      a.connect_folder(test.token, &id("card"), map.generation, &moved, false)
        .unwrap();
      reconnected = true;
    }
    true
  });
  assert!(reconnected && result.is_err());
  assert_eq!(test.movies()?.len(), 2);
  assert_eq!(test.prepare(&["pass", "exit"])?["local"], first["local"]);
  let bad = test.movies()?.pop().unwrap();
  fs::write(&bad, b"corrupt")?;
  assert!(store.load()?.summary.pieces.iter().any(|p| !p.available));
  let repaired = test.prepare(&["pass", "exit"])?;
  let tasks = repaired["plan"]["tasks"].as_array().unwrap();
  assert_eq!(tasks.iter().filter(|p| p["reuse"] == false).count(), 1);
  assert_eq!(test.movies()?.len(), 2);
  assert!(store.load()?.summary.pieces.iter().all(|p| p.available));
  fs::write(moved.join("001.mp4"), b"changed")?;
  assert!(test.prepare(&["pass"]).is_err());
  assert_eq!(run(a, json!({"op":"proxies"}))?, repaired["local"]);
  Ok(())
}

#[test]
fn private_storage_never_follows_links_for_read_or_cleanup() -> Result<()> {
  #[cfg(unix)]
  use std::os::unix::fs::{MetadataExt, symlink};
  #[cfg(windows)]
  use std::os::windows::fs::symlink_file as symlink;
  let test = Test::new()?;
  let a = &test.session;
  let docs = test.docs()?;
  let first = test.prepare(&["pass"])?;
  let local = test.storage.join("index.json");
  let movie = test.movies()?.pop().unwrap();
  #[cfg(unix)]
  for path in [&test.storage, &local, &movie] {
    assert_eq!(path.metadata()?.mode() & 0o077, 0);
  }
  fs::remove_file(&movie)?;
  symlink(test.card.join("001.mp4"), &movie)?;
  let clear =
    json!({"op":"clear_proxies","generation":first["local"]["generation"],"ids":["pass"]});
  assert_eq!(run(a, clear)?["removed_bytes"], 0);
  assert!(movie.is_symlink());
  fs::remove_file(&local)?;
  symlink(test.card.join("001.mp4"), &local)?;
  rejected(a, json!({"op":"proxies"}));
  assert!(test.prepare(&["pass"]).is_err());
  assert_eq!(test.docs()?, docs);
  Ok(())
}

#[test]
fn direct_frame_and_movie_delivery_do_not_use_the_viewer_pool() -> Result<()> {
  let test = Test::new()?;
  let before = test.docs()?;
  let render = |stem: &str| -> Result<_> {
    let mut session = test.session.clone();
    let dir = test.card.parent().unwrap();
    let still = dir.join(format!("{stem}.png"));
    let movie = dir.join(format!("{stem}.mp4"));
    let from = json!({"kind":"working","token":test.token});
    session.output = Some(still.clone());
    run(
      &session,
      json!({"op":"render_frame","from":from,"sequence":"film","at":Time::millis(100)}),
    )?;
    session.output = Some(movie.clone());
    let exported = run(
      &session,
      json!({"op":"export","sequence":"film","from":from,"hardware":false,"record":false}),
    )?;
    assert_eq!(exported["output"]["frames"], 9);
    let pixels = Command::new("ffmpeg")
      .args(["-v", "error", "-i"])
      .arg(movie)
      .args(["-map", "0:v", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
      .output()?;
    ensure!(pixels.status.success(), "cannot read delivered frames");
    assert_eq!(pixels.stdout.len(), 640 * 360 * 3 * 9);
    Ok((fs::read(still)?, pixels.stdout))
  };
  let direct = render("before")?;
  let prepared = test.prepare(&["pass", "exit"])?;
  assert!(prepared["local"]["bytes"].as_u64() > Some(0));
  let cached = render("after")?;
  assert!(cached.0 == direct.0);
  assert!(cached.1 == direct.1);
  assert!(test.docs()? == before);
  Ok(())
}

#[cfg(unix)]
#[test]
fn reclaim_an_interrupted_publication_offline_without_unlinking_a_shared_movie() -> Result<()> {
  use std::io::Write;
  use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

  let test = Test::new()?;
  let session = &test.session;
  let docs = test.docs()?;
  let prepared = test.prepare(&["pass", "short"])?;
  let current = &prepared["local"];
  let generation = &current["generation"];
  let movie = test.movies()?.pop().unwrap();
  let bytes = fs::read(&movie)?;
  let orphan = test.storage.join(format!("{}.mp4", Uuid::new_v4()));
  fs::copy(&movie, &orphan)?;
  let card = test.card.with_file_name("removed");
  fs::rename(&test.card, &card)?;

  // A publication can stop immediately after swapping the index. Its
  // receipt identifies both a new indexed file and a retired one.
  let job = Uuid::new_v4();
  let dir = test.storage.join(format!(".preparing-{job}-sample"));
  fs::DirBuilder::new().mode(0o700).create(&dir)?;
  let mut moving = serde_json::Map::new();
  for path in [&movie, &orphan] {
    let m = path.metadata()?;
    moving.insert(
      path.file_stem().unwrap().to_str().unwrap().to_owned(),
      json!({"dev":m.dev(),"ino":m.ino(),"size":m.len(),"mtime":m.mtime(),"nanos":m.mtime_nsec()}),
    );
  }
  let receipt =
    json!({"project":test.project,"job":job,"publishing":true,"staging":[],"moving":moving});
  let mut f = fs::File::options()
    .write(true)
    .create_new(true)
    .mode(0o600)
    .open(dir.join("job.json"))?;
  f.write_all(&serde_json::to_vec(&receipt)?)?;
  drop(f);
  let found = run(session, json!({"op":"proxies"}))?;
  assert_eq!(
    found["interrupted"],
    json!([{"bytes":bytes.len(),"movies":1,"job":job}])
  );
  assert_eq!(found["bytes"], bytes.len());
  assert_eq!(found["interrupted_bytes"], bytes.len());
  assert_eq!(found["selections"]["short"]["shared_bytes"], bytes.len());
  for invalid in [
    json!({"op":"reclaim_proxies","generation":Uuid::new_v4(),"jobs":[job]}),
    json!({"op":"reclaim_proxies","generation":generation,"jobs":[]}),
    json!({"op":"reclaim_proxies","generation":generation,"jobs":[job,Uuid::new_v4()]}),
    json!({"op":"reclaim_proxies","generation":generation,"jobs":[job],"path":"unknown.mp4"}),
  ] {
    rejected(session, invalid);
    assert!(dir.exists() && orphan.exists());
  }
  let clear = json!({"op":"reclaim_proxies","generation":generation,"jobs":[job]});
  let after = run(session, clear.clone())?;
  assert_eq!(&after, current);
  assert!(!orphan.exists() && !dir.exists());
  assert_eq!(fs::read(&movie)?, bytes);
  rejected(session, clear);
  fs::rename(card, &test.card)?;
  assert_eq!(test.docs()?, docs);
  Ok(())
}
