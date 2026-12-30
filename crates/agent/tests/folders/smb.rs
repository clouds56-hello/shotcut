//! Only run on an explicitly selected local fixture drive whose loopback
//! share is already enabled. All writes use a fresh local temp directory.
use super::*;
use review_core::{Edit, Effect, Grade, Lookup, TableSpace, Time};
use std::{path::PathBuf, process::Command};
use uuid::Uuid;

#[path = "../../../../tools/fixtures/smb.rs"]
mod fixture;
use fixture::loopback;

#[test]
#[ignore = "requires an existing loopback SMB share on the local fixture drive"]
fn footage_stills_and_a_shared_look_survive_loss_and_verified_reconnect() -> Result<()> {
  let parent = std::env::var_os("CLIP_REVIEW_SMB_FIXTURES").expect("set CLIP_REVIEW_SMB_FIXTURES");
  let base = PathBuf::from(parent).canonicalize()?;
  loopback(&base, false)?;
  let temp = tempfile::tempdir_in(base)?;
  let home = temp.path();
  let original = home.join("Camera A");
  let nested = original.join("雪 景");
  fs::create_dir_all(&nested)?;
  put(&nested.join("plate.png"), 192)?;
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
      "-c:v",
      "libx264",
      "-pix_fmt",
      "yuv420p",
      "take.mp4",
    ])
    .status()?;
  ensure!(status.success(), "Could not generate the clip");
  let paths = ["雪 景/cool.cube", "雪 景/plate.png", "雪 景/take.mp4"];
  let originals = || -> Result<_> {
    paths
      .map(|name| fs::read(original.join(name)))
      .into_iter()
      .collect::<Result<Vec<_>, _>>()
      .map_err(Into::into)
  };
  let before = originals()?;
  let root = home.join("project");
  fs::create_dir(&root)?;
  let mut s = Session {
    project: Some(root.join("demo.review")),
    working: Some(root.join("edit.changes")),
    locations: Some(home.join("settings")),
    media_root: Some(root.clone()),
    source_folder: Some(loopback(&original, true)?),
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
  let live = run(&s, connect(&token["token"], &json!(Uuid::nil())))?;
  assert_eq!(
    run(&s, json!({"op":"folders"}))?["folders"][0]["network"],
    true
  );
  let scan = json!({"op":"scan_media","folder":"rushes"});
  assert_eq!(run(&s, scan.clone())?, json!(paths));
  for path in [
    "../demo.review",
    "smb://outside/card/take.mp4",
    r"\\outside\card\take.mp4",
    "other.mp4:stream",
  ] {
    rejected(
      &s,
      json!({"op":"import","token":token["token"],"items":[{"id":"bad","name":"Escape","path":path,"folder":"rushes"}]}),
    )?;
  }
  let items = ["cool", "plate", "take"]
    .into_iter()
    .zip(paths)
    .map(|(id, path)| json!({"id":id,"name":id,"path":path,"folder":"rushes"}))
    .collect::<Vec<_>>();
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
      {"op":"create","id":"film","name":"Cut","object":{"kind":"sequence","size":size,"frame_duration":Time::millis(100),
        "shots":[{"id":"one","shot":"moving"},{"id":"two","shot":"still"}]}},look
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
    for private in ["localhost", "Camera A", "smb://"] {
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
  s.output = Some(home.join("before.png"));
  run(&s, frame.clone())?;
  s.output = Some(home.join("cut.mp4"));
  let export = json!({"op":"export","from":from,"sequence":"film","hardware":false,"record":false});
  let movie = run(&s, export.clone())?;
  assert_eq!(movie["output"]["frames"], 8);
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
  let video = original.join(paths[2]);
  let parked = home.join("parked.mp4");
  fs::rename(&video, &parked)?;
  let denied = s.respond(&serde_json::to_vec(&export)?);
  assert!(!denied.ok);
  let error = denied.error.unwrap();
  assert_eq!(error["code"], "media_error");
  assert!(!error.to_string().contains("localhost"));
  assert!(fs::read_dir(&retry)?.next().is_none());
  assert_eq!(stored()?, bytes);
  assert!(frozen == docs()?);
  fs::rename(parked, video)?;
  assert_eq!(run(&s, export)?["output"]["frames"], 8);
  assert!(retry.join("cut.mp4").is_file());
  let relocated = home.join("Camera B");
  fs::rename(&original, &relocated)?;
  let report = run(&s, json!({"op":"media_report","folder":"rushes"}))?;
  assert_eq!(report["report"]["sources"]["take"]["state"], "missing");
  s.output = Some(home.join("after.png"));
  rejected(&s, frame.clone())?;
  assert!(!home.join("after.png").exists());
  assert_eq!(stored()?, bytes);
  s.source_folder = Some(loopback(&relocated, false)?);
  let reconnect = connect(&saved["token"], &live["generation"]);
  put(&relocated.join(paths[1]), 5)?;
  rejected(&s, reconnect.clone())?;
  fs::write(relocated.join(paths[1]), &before[1])?;
  run(&s, reconnect)?;
  s.source_folder = None;
  assert_eq!(run(&s, scan)?, json!(paths));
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
