use anyhow::{Result, ensure};
use review_core::{Content, Id, Time};
use review_media::{Engine, MediaRoot};
use review_store::{History, WorkingCopy};
mod support;

fn id(value: &str) -> Id {
  value.parse().unwrap()
}

#[test]
fn a_focused_hold_survives_two_clocks_and_a_shared_camera_move() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().join("crossing");
  review_demo::create_tempo(&dir)?;
  let history = History::open(dir.join("first-light.review"))?;
  let info = history.info()?;
  let prior = history.revision(info.checkpoints[&id("focus")])?;
  let project = history.revision(info.checkpoints[&id("tempo")])?;
  assert_eq!(
    WorkingCopy::open(dir.join("take.changes"))?
      .state()?
      .project,
    project
  );
  let film = id("film");
  let step = project.sequence(&film)?.frame_duration;
  let mut engine = Engine::new(MediaRoot::new(&dir)?)?;
  for n in 0..216 {
    let at = step.times(n)?;
    let frame = project.frame(&film, at)?;
    let original = prior.frame(&film, at)?;
    assert_eq!(frame.audio, original.audio);
    assert_eq!(frame.post, original.post);
    if n < 48 || (108..144).contains(&n) {
      assert_eq!(frame.picture.post, original.picture.post);
      assert_eq!(frame.picture.camera, original.picture.camera);
    }
    if (67..=78).contains(&n) {
      let Content::Scene { layers, .. } = &frame.picture.content else {
        panic!()
      };
      let Content::Filmed { picture, .. } = &layers[1].content else {
        panic!()
      };
      assert_eq!(picture.at, Time::millis(2030));
      assert_eq!(picture.camera.lens.unwrap().focus_distance, 3600.);
    }
  }
  let held = engine.pixels(&project, &film, step.times(68)?)?;
  let later = engine.pixels(&project, &film, step.times(77)?)?;
  let mut moved = [0; 4];
  for y in (8..712).step_by(3) {
    for x in (8..1272).step_by(3) {
      if (636..644).contains(&x) || (356..364).contains(&y) {
        continue;
      }
      let pane = usize::from(x >= 640) + 2 * usize::from(y >= 360);
      moved[pane] += usize::from(held.pixel(x, y) != later.pixel(x, y));
    }
  }
  ensure!(
    matches!(moved,[a,0,b,c] if a>100&&b>100&&c>100),
    "unexpected motion in the grid {moved:?}"
  );
  let first = project.frame(&film, Time::millis(4750))?;
  let last = project.frame(&film, Time::millis(5200))?;
  assert_eq!(first.picture.content, last.picture.content);
  assert_ne!(first.picture.camera, last.picture.camera);
  support::verify_movie(
    &dir,
    &mut engine,
    &project,
    &[
      0, 24, 47, 48, 59, 60, 66, 67, 68, 72, 77, 78, 82, 83, 84, 92, 107, 108, 113, 114, 116, 125,
      126, 136, 144, 167, 180, 215,
    ],
  )
}
