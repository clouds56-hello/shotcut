use super::*;
use review_core::{Edit, Id, Object, Project};
use review_media::{Engine, MediaRoot};
use std::sync::atomic::Ordering::SeqCst;

#[path = "../../../../tools/fixtures/storage.rs"]
mod fixture;

#[test]
fn remote_replacement_and_reconnect_invalidate_prepared_and_warm_cursors() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let local = temp.path().join("take.mp4");
  recording(&local, "320x180")?;
  let server = fixture::Server::start()?;
  let name = "雪/take.mp4";
  server.put(name, std::fs::read(&local)?);
  let old = MediaRoot::new(server.dav())?;
  let media = old.import(name, true)?;
  assert_eq!(
    media.identity,
    MediaRoot::new(temp.path())?
      .import("take.mp4", true)?
      .identity
  );
  let size = Size {
    width: 320,
    height: 180,
  };
  let id: Id = "video".parse().unwrap();
  let project = Project::default().edit(&[Edit::Create {
    id: id.clone(),
    name: "Cut".into(),
    object: Object::Media(media.clone()),
  }])?;
  let picture = |at| -> Result<_> {
    Ok(Picture {
      shot: id.clone(),
      target: None,
      at,
      size,
      camera: Camera::default(),
      post: vec![],
      content: project.source_at(&id, at)?,
    })
  };
  let at = Time::millis(499);
  let prepared = old.prepare_video(&media, at, true)?;
  let mut engine = Engine::new(old)?;
  let again = MediaRoot::new(server.dav())?;
  engine.update_root(again.clone());
  engine.start_measurement();
  let frame = picture(at)?;
  let _ = engine.playback_frame(Some(prepared), |e| e.picture(&project, &frame, size))?;
  let stats = engine.finish_measurement().unwrap();
  let adoption = stats.inputs.preparation.unwrap();
  assert_eq!((adoption.offered, adoption.adopted), (1, 0));
  for ms in [500, 900, 100, 499, 500] {
    let frame = engine.picture(&project, &picture(Time::millis(ms))?, size)?;
    let captured = engine.renderer.capture(&frame)?;
    let pixel = captured.pixel(160, 90);
    assert_eq!(pixel[0] > 200, ms < 500);
    assert_eq!(pixel[2] > 200, ms >= 500);
  }
  // A completed reply for the queued picture must never authorize
  // stale pixels, even if the newly requested sample is still warm.
  let stats = server.stats();
  stats.hold_listings.store(true, SeqCst);
  stats.gather(2);
  let mut next = None;
  engine.with_queued_lookup(None, Some(&mut next), |e| {
    e.playback_frame([], |e| e.picture(&project, &frame, size))
  })?;
  stats.hold_listings.store(false, SeqCst);
  let queued = next.unwrap();
  let start = std::time::Instant::now();
  while !queued.is_finished() {
    assert!(start.elapsed() < std::time::Duration::from_secs(4));
    std::thread::sleep(std::time::Duration::from_millis(1));
  }

  let pending = again.prepare_file(name, false)?;
  let bytes = std::fs::read(&local)?;
  server.put(name, vec![0u8; bytes.len()]);
  assert!(pending.finish_while(|| true).is_err());
  assert!(
    engine
      .with_queued_lookup(Some(queued), None, |e| {
        e.playback_frame([], |e| e.picture(&project, &frame, size))
      })
      .is_err()
  );
  assert!(engine.picture(&project, &frame, size).is_err());
  server.remove(name);
  assert!(engine.picture(&project, &frame, size).is_err());
  server.put(name, bytes);
  engine.picture(&project, &frame, size)?;
  assert_eq!(server.stats().unexpected.load(SeqCst), 0);
  Ok(())
}

#[test]
fn browsing_new_files_does_not_open_every_member() -> Result<()> {
  let server = fixture::Server::start()?;
  for i in 0..100 {
    server.put(&format!("雪/take-{i:03}.mp4"), vec![0u8; 100 + i]);
  }
  for uri in [server.dav(), server.s3()] {
    server.put("雪/take-002.mp4", vec![0u8; 102]);
    server.put("雪/take-003.mp4", vec![0u8; 103]);
    let root = MediaRoot::new(&uri)?;
    let stats = server.stats();
    let before = stats.requests.load(SeqCst);
    let report = root.report(&Project::default())?;
    assert!(report.folder_problem.is_none());
    assert_eq!(report.available.len(), 100);
    for (i, entry) in report.available.iter().enumerate() {
      assert_eq!(entry.path, format!("雪/take-{i:03}.mp4"));
      assert_eq!(entry.bytes, (100 + i) as u64);
    }
    // WebDAV can also check the type of the two folders being listed.
    assert!(stats.requests.load(SeqCst) - before <= 4);
    assert_eq!(stats.ranges.load(SeqCst), 0);
    let path = &report.available[2].path;
    server.remove(path);
    assert!(root.prepare_file(path, false).is_err());
    let other = &report.available[3].path;
    server.put(other, vec![0u8; 300]);
    let next = root.report(&Project::default())?;
    assert_eq!(next.available.len(), 99);
    assert_eq!(next.available[2].path, *other);
    assert_eq!(next.available[2].bytes, 300);
  }
  Ok(())
}

#[test]
fn ordered_remote_windows_match_the_existing_native_identity() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let server = fixture::Server::start()?;
  let name = "sample.bin";
  let data = (0..(5 * 1024 * 1024 + 707))
    .map(|n| (n % 251) as u8)
    .collect::<Vec<_>>();
  std::fs::write(temp.path().join(name), &data)?;
  server.put(name, data);
  let remote = MediaRoot::new(server.dav())?;
  let local = MediaRoot::new(temp.path())?;
  server.stats().gather(4);
  let original = local.read_identity(name, true)?;
  assert_eq!(remote.read_identity(name, true)?, original);
  assert_eq!(server.stats().ranges.load(SeqCst), 6);
  server.stats().gather(4);
  assert_eq!(
    remote.read_identity(name, false)?.sample_sha256,
    original.sample_sha256
  );
  assert_eq!(server.stats().peak.load(SeqCst), 4);
  assert_eq!(server.stats().ranges.load(SeqCst), 16 + 6);
  assert_eq!(std::fs::read_dir(temp.path())?.count(), 1);
  Ok(())
}
