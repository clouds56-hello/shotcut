use anyhow::{Result, ensure};
use review_core::{Content, Edit, Id, Time};
use review_media::{Engine, MediaRoot};
use review_store::{History, WorkingCopy};
#[path = "composition/renders.rs"]
mod renders;
mod support;

fn id(value: &str) -> Id {
  value.parse().unwrap()
}

#[test]
fn four_playing_windows_and_both_title_placements_survive_publication_and_decoding() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().join("crossing");
  review_demo::create_composition(&dir)?;
  let history = History::open(dir.join("first-light.review"))?;
  let state = WorkingCopy::open(dir.join("take.changes"))?.state()?;
  let film = id("film");
  let pre_lens = history.revision(history.info()?.checkpoints[&id("four-views")])?;
  let published = history.revision(history.info()?.checkpoints[&id("focus")])?;
  assert_eq!(state.project, published);
  let project = &state.project;
  let size = project.sequence(&film)?.size;
  assert_eq!(project.duration(&film)?, Some(Time::seconds(9)));
  let before = history.revision(history.info()?.checkpoints[&id("close-up")])?;
  assert_eq!(project.sound_regions(&film)?, before.sound_regions(&film)?);
  let title = id("heading");
  assert_eq!(project.occurrences(&id("focus-pull"))?.len(), 2);
  let mut previous_distance = 3700.;
  for n in 144..216 {
    let time = project.sequence(&film)?.frame_duration.times(n)?;
    let frame = project.frame(&film, time)?;
    let original = pre_lens.frame(&film, time)?;
    assert_eq!(frame.audio, original.audio);
    assert_eq!(frame.post, original.post);
    assert_eq!(frame.picture.content, original.picture.content);
    let distance = frame.picture.camera.lens.unwrap().focus_distance;
    assert!((3600.0..=previous_distance).contains(&distance));
    if let Some(join) = frame.transition {
      assert_eq!(join.picture.camera.lens.unwrap().focus_distance, 3600.);
      assert_eq!(distance, 3700.);
    }
    previous_distance = distance;
  }
  assert_eq!(previous_distance, 3600.);
  let uses = project.occurrences(&title)?;
  assert_eq!(uses.len(), 2);
  assert_eq!(uses[0].post, Some(id("opening")));
  assert_eq!(uses[1].layers, vec![id("se"), id("sign")]);
  let at = Time::seconds(3);
  let frame = project.frame(&film, at)?;
  let Content::Scene { layers, .. } = &frame.picture.content else {
    panic!()
  };
  assert_eq!(layers.len(), 4);
  let renamed = project.edit(&[Edit::SetText {
    id: title,
    text: "Last run".into(),
  }])?;
  // Share one worker between edits. Both appearances must change while
  // all unaffected quadrants and repeat requests stay identical.
  let mut engine = Engine::new(MediaRoot::new(&dir)?)?;
  let first = engine.pixels(project, &film, Time::seconds(1))?;
  let grid = engine.pixels(project, &film, at)?;
  let b = engine.pixels(&renamed, &film, Time::seconds(1))?;
  let edited = engine.pixels(&renamed, &film, at)?;
  assert!(first.rgba != b.rgba && grid.rgba != edited.rgba);
  assert!(engine.pixels(&published, &film, at)?.rgba == grid.rgba);
  let former = engine.pixels(&pre_lens, &film, at)?;
  let mut softened = [0usize; 4];
  let previous = engine.pixels(&published, &film, Time::millis(2650))?;
  let mut moving = [0usize; 4];
  let mut changed = [0usize; 4];
  for y in (0..size.height).step_by(3) {
    for x in (0..size.width).step_by(3) {
      let i = usize::from(x >= size.width / 2) + 2 * usize::from(y >= size.height / 2);
      let rgb = grid.pixel(x, y);
      softened[i] += usize::from(rgb != former.pixel(x, y));
      moving[i] += usize::from(rgb != previous.pixel(x, y));
      changed[i] += usize::from(rgb != edited.pixel(x, y));
    }
  }
  ensure!(
    moving.iter().all(|&n| n > 100),
    "a pane stayed still {moving:?}"
  );
  assert_eq!(changed[..3], [0; 3]);
  ensure!(
    matches!(softened, [0,ne,sw,0] if ne>100 && sw>100),
    "unrelated pane changed {softened:?}"
  );
  assert!(changed[3] > 100);
  support::verify_movie(
    &dir,
    &mut engine,
    project,
    &[
      0, 24, 47, 48, 54, 60, 72, 78, 83, 84, 96, 108, 144, 156, 167, 168, 170, 171, 175, 180, 183,
      187, 188, 191, 192, 200, 215,
    ],
  )
}
