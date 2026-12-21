//! The background, music, path and both cameras come from the existing
//! cut. Replace just its foreground with a transparent numbered animation.
use super::{id, support};
use anyhow::{Result, ensure};
use review_agent::{ImportItem, MediaWrite, MovieOptions, Origin, Session};
use review_core::{Clip, Content, Edit, Object, Span, Time, TimeKey, TimeMap};
use review_media::{Engine, FrameRange, MediaRoot};
use review_store::{Actor, History, WorkingCopy};
use std::{fs, path::Path};
use tiny_skia::{Paint, Pixmap, Rect, Transform};

fn draw(dir: &Path, index: u64) -> Result<()> {
  let mut pixels = Pixmap::new(160, 152).unwrap();
  let mut paint = Paint::default();
  let channel = if index.is_multiple_of(2) {
    [220, 26, 22]
  } else {
    [30, 54, 230]
  };
  paint.set_color_rgba8(channel[0], channel[1], channel[2], 255);
  pixels.fill_rect(
    Rect::from_xywh(28., 36., 104., 96.).unwrap(),
    &paint,
    Transform::identity(),
    None,
  );
  paint.set_color_rgba8(100, 140, 160, 115);
  pixels.fill_rect(
    Rect::from_xywh(45., 16., 70., 20.).unwrap(),
    &paint,
    Transform::identity(),
    None,
  );
  pixels.save_png(dir.join(format!("cabin_{:04}.png", 1001 + index)))?;
  Ok(())
}

#[test]
fn one_render_follows_a_trim_a_hold_and_a_cut_in_the_decoded_movie() -> Result<()> {
  let temp = tempfile::tempdir()?;
  let dir = temp.path().join("crossing");
  review_demo::create(&dir)?;
  let output = temp.path().join("edited");
  fs::create_dir(&output)?;
  let history_path = dir.join("first-light.review");
  let work_path = dir.join("take.changes");
  let history = History::open(&history_path)?;
  let work = WorkingCopy::open(&work_path)?;
  let original = work.state()?;
  let step = Time::new(1, 24)?;
  let film = id("film");
  let pass = id("rendered");
  let scene = id("crossing");
  let folder = dir.join("art");
  fs::create_dir(&folder)?;
  for n in 0..160 {
    draw(&folder, n)?;
  }
  let session = Session {
    project: Some(history_path),
    working: Some(work_path),
    media_root: Some(dir.clone()),
    output: Some(output.join("first-light.mp4")),
    ..Default::default()
  };
  let imported = session.import_media(
    MediaWrite {
      actor: Actor::Agent,
      token: original.status.token,
      folder_generation: None,
      full: false,
    },
    &[ImportItem {
      id: pass.clone(),
      name: "Animated foreground".into(),
      path: "art/cabin_1001.png".into(),
      folder: None,
      frames: Some(FrameRange {
        count: 160,
        frame_duration: step,
      }),
    }],
  )?;
  let mut stage = original
    .project
    .get(&scene)?
    .object
    .stage()
    .unwrap()
    .clone();
  let layer = stage
    .layers
    .iter_mut()
    .find(|l| l.id == id("cabin"))
    .unwrap();
  let clip = id("selected");
  layer.source = clip.clone();
  // Pause just the drawing for twelve frames. The motion and camera
  // keep advancing. The first selected sample starts half way into a hold.
  layer.time_map = TimeMap(
    [(0, 0), (48, 48), (60, 48), (156, 144)]
      .into_iter()
      .map(|(at, input)| TimeKey {
        at: step.times(at).unwrap(),
        input: step.times(input).unwrap(),
        speed: None,
      })
      .collect(),
  );
  let selection = Clip {
    source: pass.clone(),
    span: Span {
      start: Time::new(5, 48)?,
      duration: step.times(156)?,
    },
    description: String::new(),
    moments: vec![],
    image_quality: None,
    suggested_camera: None,
  };
  let edited = work.apply(
    imported.token,
    Actor::Agent,
    &[
      Edit::Create {
        id: clip,
        name: "Crossing".into(),
        object: Object::Clip(selection),
      },
      Edit::Replace {
        id: scene,
        object: Object::Scene2D(stage),
      },
    ],
  )?;
  let status = work
    .publish(
      edited.status.token,
      &history,
      &id("main"),
      Actor::Agent,
      "Follow the rendered cabin",
    )?
    .status;
  let p = history.revision(status.base)?;
  let from = Origin::Revision {
    revision: status.base,
  };
  let movie = session.export_movie(
    &film,
    from.clone(),
    MovieOptions {
      full: true,
      ..Default::default()
    },
  )?;
  assert_eq!(movie.output.frames, 216);
  assert_eq!(movie.output.samples, 9 * 48000);
  let mut engine = Engine::new(MediaRoot::new(&dir)?)?;
  let frames = [
    60, 61, 107, 108, 109, 119, 120, 121, 142, 143, 144, 145, 170, 215,
  ];
  support::verify_samples(&output, &mut engine, &p, &frames, |n, rgb| {
    let f = p.frame(&film, step.times(n)?)?;
    let sample = f.sources().into_iter().find(|s| s.media == pass).unwrap();
    let i = n - 60;
    let index = 2 + i.min(48) + i.saturating_sub(60);
    assert_eq!(p.render_member(&pass, sample.at)?.number, 1001 + index);
    // Test actual decoded pixels at the moving subject. A whole-image
    // average can miss a repeated or skipped small layer.
    let pic = &f.picture;
    let Content::Scene { layers, .. } = &pic.content else {
      panic!("missing scene")
    };
    let part = layers.iter().find(|l| l.layer == id("cabin")).unwrap();
    let [x, y] = pic
      .camera
      .project(part.transform.position(), pic.content.size(), pic.size)
      .unwrap();
    ensure!((0.0..1.).contains(&x) && (0.0..1.).contains(&y));
    let offset = ((y * 720.) as usize * 1280 + (x * 1280.) as usize) * 3;
    let pixel = &rgb[offset..offset + 3];
    let dominant = if index.is_multiple_of(2) { 0 } else { 2 };
    ensure!(
      pixel[dominant] > 170 && pixel[2 - dominant] < 90,
      "wrong foreground {pixel:?} in frame {n}"
    );
    Ok(())
  })?;
  assert_eq!(work.status()?.token, status.token);
  // A late failure must leave no partial export and no change to the edit.
  fs::remove_file(folder.join("cabin_1117.png"))?;
  let incomplete = output.join("incomplete.mp4");
  let broken = Session {
    output: Some(incomplete.clone()),
    ..session
  };
  let error = broken
    .export_movie(&film, from, MovieOptions::default())
    .unwrap_err();
  assert!(format!("{error:#}").contains("1117"), "{error:#}");
  assert!(!incomplete.exists());
  assert_eq!(work.status()?.token, status.token);
  Ok(())
}
