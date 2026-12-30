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
  let pending = again.prepare_file(name, false)?;
  let bytes = std::fs::read(&local)?;
  server.put(name, vec![0u8; bytes.len()]);
  assert!(pending.finish_while(|| true).is_err());
  assert!(engine.picture(&project, &frame, size).is_err());
  server.remove(name);
  assert!(engine.picture(&project, &frame, size).is_err());
  server.put(name, bytes);
  engine.picture(&project, &frame, size)?;
  assert_eq!(server.stats().unexpected.load(SeqCst), 0);
  Ok(())
}
