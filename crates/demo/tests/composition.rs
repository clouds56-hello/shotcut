use anyhow::{Result, ensure};
use review_core::{Content, Edit, Id, Time};
use review_media::{Engine, MediaRoot, Video};
use review_store::{History, WorkingCopy};
use std::process::Command;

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
  let published = history.revision(history.info()?.checkpoints[&id("four-views")])?;
  assert_eq!(state.project, published);
  let project = &state.project;
  let size = project.sequence(&film)?.size;
  let step = project.sequence(&film)?.frame_duration;
  assert_eq!(project.duration(&film)?, Some(Time::seconds(9)));
  let before = history.revision(history.info()?.checkpoints[&id("close-up")])?;
  assert_eq!(project.sound_regions(&film)?, before.sound_regions(&film)?);
  let title = id("heading");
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
  let previous = engine.pixels(&published, &film, Time::millis(2650))?;
  let mut moving = [0usize; 4];
  let mut changed = [0usize; 4];
  for y in (0..size.height).step_by(3) {
    for x in (0..size.width).step_by(3) {
      let i = usize::from(x >= size.width / 2) + 2 * usize::from(y >= size.height / 2);
      let rgb = grid.pixel(x, y);
      moving[i] += usize::from(rgb != previous.pixel(x, y));
      changed[i] += usize::from(rgb != edited.pixel(x, y));
    }
  }
  ensure!(
    moving.iter().all(|&n| n > 100),
    "a pane stayed still {moving:?}"
  );
  assert_eq!(changed[..3], [0; 3]);
  assert!(changed[3] > 100);
  let movie = dir.join("first-light.mp4");
  let mut stream = Video::open(&movie)?;
  let sound = stream.audio(48_000 * 4, 2048)?;
  assert!(sound.iter().flatten().any(|s| s.abs() > 0.01));
  // FFmpeg decodes the finished movie in presentation order independently
  // of the editor's source reader. Include every join and both caption ends.
  let frames = [
    0, 24, 47, 48, 54, 60, 72, 78, 83, 84, 96, 108, 144, 156, 168, 187, 188, 215,
  ];
  let select = frames
    .iter()
    .map(|n| format!("eq(n\\,{n})"))
    .collect::<Vec<_>>()
    .join("+");
  let data = Command::new("ffmpeg")
    .args(["-v", "error", "-nostdin", "-i"])
    .arg(&movie)
    .args([
      "-vf",
      &format!("select={select}"),
      "-fps_mode",
      "passthrough",
      "-f",
      "rawvideo",
      "-pix_fmt",
      "rgb24",
      "-",
    ])
    .output()?;
  ensure!(
    data.status.success(),
    "{}",
    String::from_utf8_lossy(&data.stderr)
  );
  let bytes = size.width as usize * size.height as usize * 3;
  assert_eq!(data.stdout.len(), bytes * frames.len());
  for (n, decoded) in frames.into_iter().zip(data.stdout.chunks_exact(bytes)) {
    let target = engine.pixels(project, &film, step.times(n)?)?;
    let mut diff = 0usize;
    let mut count = 0usize;
    for (expect, actual) in target
      .rgba
      .as_chunks::<4>()
      .0
      .iter()
      .zip(decoded.as_chunks::<3>().0)
      .step_by(11)
    {
      if expect[3] != 255 {
        continue;
      }
      for c in 0..3 {
        diff += usize::from(expect[c].abs_diff(actual[c]));
        count += 1;
      }
    }
    let error = diff as f64 / count as f64;
    ensure!(
      count > 100_000 && error < 5.0,
      "decoded frame {n} differs by {error:.3} levels"
    );
  }
  Ok(())
}
