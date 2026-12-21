use anyhow::Result;
use review_core::{Id, Time};
use review_media::{Engine, MediaRoot, Video};
use review_store::{History, WorkingCopy};

#[test]
fn reopen_shared_space_and_compare_two_published_edits() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let root = dir.path().join("sample");
  review_demo::create(&root)?;
  assert!(review_demo::create(&root).is_err());
  let history = History::open(root.join("first-light.review"))?;
  let state = WorkingCopy::open(root.join("take.changes"))?.state()?;
  let keys = history.info()?.checkpoints;
  let id = |s: &str| s.parse::<Id>().unwrap();
  assert_eq!(keys[&id("close-up")], state.status.base);
  assert!(!state.status.dirty);
  let previous = history.revision(keys[&id("assembly")])?;
  let film = id("film");
  assert_eq!(previous.duration(&film)?, Some(Time::seconds(9)));
  let mut engine = Engine::new(MediaRoot::new(&root)?)?;
  for (ms, changed, inputs) in [
    (2499, false, 1),
    (2500, true, 6),
    (5999, true, 6),
    (6000, true, 6),
    (8950, true, 6),
  ] {
    let t = Time::millis(ms);
    let a = engine.pixels(&previous, &film, t)?;
    let b = engine.pixels(&state.project, &film, t)?;
    assert_eq!(a.rgba != b.rgba, changed, "at {t}");
    let frame = state.project.frame(&film, t)?;
    assert_eq!(frame.picture.sources().len(), inputs);
    assert_eq!(frame.audio.len(), 1);
    assert_eq!(frame.audio[0].input.at, t);
  }
  let movie = root.join("first-light.mp4");
  let renamed = dir.path().join("screening.mp4");
  std::fs::rename(movie, &renamed)?;
  let matched = review_agent::identify_movie(&history, &renamed)?;
  assert_eq!(matched.matches.len(), 1);
  let found = &matched.matches[0];
  assert!(found.complete);
  assert_eq!(found.strength, review_agent::MatchStrength::Full);
  assert_eq!(found.delivery.base, state.status.base);
  assert_eq!(found.delivery.kind, review_store::OriginKind::Revision);
  assert_eq!(found.delivery.sequence, film);
  assert_eq!(history.delivery(found.delivery.id)?.project, state.project);
  assert_eq!(history.info()?.deliveries.len(), 1);
  let mut delivered = Video::open(&renamed)?;
  for start in [0, 115000, 285000, 374000] {
    let data = delivered.audio(start, 10000)?;
    let peak = data.into_iter().flatten().map(f32::abs).fold(0., f32::max);
    assert!((0.005..0.99).contains(&peak), "peak {peak} at {start}");
  }
  Ok(())
}
