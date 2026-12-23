use anyhow::Result;
use review_core::{Edit, Id, Media, MediaKind, Object, Project, Size, Time};
use review_media::{Engine, FrameRange, FrameRun, LinkState, MediaRoot};
use std::{fs, path::Path};

fn id(name: &str) -> Id {
  name.parse().unwrap()
}
fn picture(path: &Path, n: u8) -> Result<()> {
  image::RgbaImage::from_fn(160, 90, |x, _| {
    if x < 32 {
      image::Rgba([120, 90, 40, 0])
    } else {
      image::Rgba([10 + n * 15, 80, 210, if x > 125 { 128 } else { 255 }])
    }
  })
  .save(path)?;
  Ok(())
}
fn range(count: usize) -> FrameRange {
  FrameRange {
    count,
    frame_duration: Time::new(1001, 30000).unwrap(),
  }
}
fn project(media: &Media) -> Result<Project> {
  Ok(Project::default().edit(&[Edit::Create {
    id: id("plate"),
    name: "Front".to_string(),
    object: Object::Media(media.clone()),
  }])?)
}

#[test]
fn selection_requires_one_contiguous_relative_pattern() {
  let series =
    FrameRun::selected(["pass/face.11.png", "pass/face.9.png", "pass/face.10.png"]).unwrap();
  assert_eq!(series.path, "pass/face.9.png");
  assert_eq!(series.last, "pass/face.11.png");
  for pair in [
    ["eye.01.png", "eye.03.png"],
    ["a/a2.png", "b/a3.png"],
    ["a1.png", "a2.jpg"],
    ["a001.png", "a02.png"],
    ["a1.png", "b2.png"],
    ["a.png", "a2.png"],
    ["a1.png", "a1.png"],
  ] {
    assert!(FrameRun::selected(pair).is_none());
  }
}

#[test]
fn every_member_is_validated_before_ingest() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let path = dir.path();
  let root = MediaRoot::new(path)?;
  let first = "foreground0001.png";
  let original = path.join(first);
  let changed = path.join("foreground0002.png");
  picture(&original, 0)?;
  picture(&path.join("foreground0003.png"), 2)?;
  let rejects = || root.import_frames(first, range(3)).unwrap_err().to_string();
  assert!(rejects().contains("0002"));
  image::RgbaImage::new(160, 89).save(&changed)?;
  assert!(rejects().contains("dimensions"));
  {
    // An animated PNG could otherwise appear to be one ordinary image.
    let mut encoder = png::Encoder::new(fs::File::create(&changed)?, 160, 90);
    encoder.set_animated(2, 0)?;
    let mut stream = encoder.write_header()?;
    stream.write_image_data(&[0; 160 * 90])?;
    stream.write_image_data(&[7; 160 * 90])?;
    stream.finish()?;
  }
  assert!(rejects().contains("0002"));
  let mut data = fs::read(&original)?;
  data.truncate(data.len() - 20);
  fs::write(&changed, &data)?;
  assert!(rejects().contains("0002"));
  picture(&changed, 1)?;
  assert!(root.import_frames(first, range(0)).is_err());
  assert!(
    root
      .import_frames(
        first,
        FrameRange {
          frame_duration: Time::ZERO,
          ..range(3)
        }
      )
      .is_err()
  );
  assert!(
    root
      .import_frames_while(first, range(3), |i| i < 1)
      .is_err()
  );
  let moved = root
    .import_frames_while(first, range(3), |i| {
      if i == 2 {
        picture(&original, 3).unwrap();
      }
      true
    })
    .unwrap_err();
  assert!(moved.to_string().contains("0001"));
  let media = root.import_frames(first, range(3))?;
  assert_eq!(
    media.identity.as_ref().unwrap().bytes,
    fs::metadata(original)?.len()
      + fs::metadata(changed)?.len()
      + fs::metadata(path.join("foreground0003.png"))?.len()
  );
  let MediaKind::Frames(render) = &media.media else {
    unreachable!()
  };
  assert_eq!(
    render.members[0],
    root.import(first, true)?.identity.unwrap()
  );
  assert_eq!(render.members.len(), 3);
  assert_eq!(
    render.size,
    Size {
      width: 160,
      height: 90
    }
  );
  assert!(render.members.iter().all(|m| m.sha256.is_some()));
  Ok(())
}

#[test]
fn relink_checks_a_middle_member_and_finds_overlapping_renumbered_ranges() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let path = dir.path();
  let root = MediaRoot::new(path)?;
  for i in 1..=5 {
    picture(&path.join(format!("pass_{i:03}.png")), i % 2)?;
  }
  let initial = root.report(&Project::default())?;
  assert_eq!(initial.available.len(), 5);
  assert_eq!(initial.frame_runs.len(), 1);
  assert_eq!(initial.frame_runs[0].count, 5);
  let media = root.import_frames("pass_001.png", range(5))?;
  let p = project(&media)?;
  let linked = root.report(&p)?;
  assert!(linked.available.is_empty());
  assert_eq!(linked.sources[&id("plate")].state, LinkState::Sample);
  root.verify(&media, &media.path, true)?;
  fs::remove_file(path.join("pass_003.png"))?;
  let missing = root.report(&p)?;
  let source = &missing.sources[&id("plate")];
  assert_eq!(source.state, LinkState::Missing);
  assert_eq!(source.failed_member.as_deref(), Some("pass_003.png"));
  assert!(missing.available.is_empty());
  assert!(root.verify(&media, &media.path, true).is_err());
  picture(&path.join("pass_003.png"), 9)?;
  fs::create_dir(path.join("rerender"))?;
  for i in 0..9 {
    picture(
      &path.join(format!("rerender/output.{}.PNG", 998 + u32::from(i))),
      (i + 1) % 2,
    )?;
  }
  let report = root.report(&p)?;
  let link = &report.sources[&id("plate")];
  assert_eq!(link.state, LinkState::Different);
  assert_eq!(link.failed_member.as_deref(), Some("pass_003.png"));
  let found = report.matches(media.identity.as_ref().unwrap());
  assert_eq!(
    found,
    [
      "rerender/output.1000.PNG",
      "rerender/output.1002.PNG",
      "rerender/output.998.PNG"
    ]
  );
  for filename in found {
    root.verify(&media, filename, true)?;
  }
  assert!(report.available.is_empty());
  assert!(root.report_while(&p, || false).is_err());
  Ok(())
}

#[test]
fn seeking_reads_one_member_and_keeps_exact_neighbors_and_transparency() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let root = MediaRoot::new(dir.path())?;
  let path = |i: u8| {
    dir
      .path()
      .join(format!("glow.{:04}.png", 1001 + u32::from(i)))
  };
  for i in 0..12 {
    picture(&path(i), i)?;
  }
  let media = root.import_frames("glow.1001.png", range(12))?;
  let p = project(&media)?;
  let mut engine = Engine::new(root.clone())?;
  let input = id("plate");
  let step = range(12).frame_duration;
  let draw = |e: &mut Engine, i: u8| -> Result<()> {
    let at = step.times(i.into())?;
    let picture = p.source_picture(&input, at.plus(Time::millis(1))?)?;
    let frame = e.picture(&p, &picture, picture.size)?;
    let rgba = e.renderer.capture(&frame)?;
    assert!(rgba.pixel(5, 10)[3] < 3);
    assert!(rgba.pixel(80, 40)[0].abs_diff(10 + i * 15) <= 1);
    assert!(rgba.pixel(144, 40)[3].abs_diff(128) <= 1);
    let timing = e.frame_times(&input).unwrap();
    assert_eq!(timing.current, at);
    assert_eq!(timing.cadence, Some(step));
    assert_eq!(
      timing.previous,
      i.checked_sub(1).map(|j| step.times(j.into()).unwrap())
    );
    assert_eq!(timing.next, (i < 11).then(|| at.plus(step).unwrap()));
    Ok(())
  };
  for i in [0, 11, 3, 4, 3, 7, 9, 1, 0] {
    draw(&mut engine, i)?;
  }
  fs::remove_file(path(0))?;
  draw(&mut engine, 8)?;
  assert!(draw(&mut engine, 0).is_err());
  picture(&path(3), 6)?;
  assert!(draw(&mut engine, 3).is_err());
  picture(&path(3), 3)?;
  draw(&mut engine, 3)?;
  Ok(())
}

#[test]
fn stepping_keeps_recent_textures_and_bounds_a_long_run() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let root = MediaRoot::new(dir.path())?;
  for n in 0..48u8 {
    picture(&dir.path().join(format!("step_{n:04}.png")), n % 12)?;
  }
  let media = root.import_frames("step_0000.png", range(48))?;
  let p = project(&media)?;
  let input = id("plate");
  let mut engine = Engine::new(root)?;
  let mut draw = |i: u64| -> Result<review_media::FrameCost> {
    let at = range(48).frame_duration.times(i)?;
    let picture = p.source_picture(&input, at)?;
    engine.start_measurement();
    let rendered = engine.picture(&p, &picture, picture.size)?;
    assert_eq!(
      engine.renderer.capture(&rendered)?.pixel(80, 40)[0],
      10 + (i % 12) as u8 * 15
    );
    let costs = engine.finish_measurement().unwrap().inputs;
    let frames = costs.frames.unwrap();
    assert_eq!(frames.inputs, 1);
    assert!(frames.textures <= 12);
    assert_eq!(
      frames.texture_bytes,
      160 * 90 * 4 * u64::from(frames.textures)
    );
    assert_eq!(costs.image_bytes, frames.texture_bytes);
    Ok(frames)
  };
  for n in 0..48 {
    let m = draw(n)?;
    assert_eq!(m.hits, 0);
    assert!(m.bytes_read > 0);
  }
  for n in (36..48).rev() {
    let m = draw(n)?;
    assert_eq!(m.hits, 1);
    assert_eq!(m.bytes_read, 0);
    assert_eq!(m.decode_us, 0);
  }
  assert_eq!(draw(0)?.hits, 0);
  Ok(())
}

#[test]
fn distinct_clocks_share_a_bounded_set_of_reads_without_leaking_across_views() -> Result<()> {
  use review_core::{Layer, Span, Stage, Transform};
  let dir = tempfile::tempdir()?;
  let path = |i: u8| dir.path().join(format!("tiles{i:02}.png"));
  let root = MediaRoot::new(dir.path())?;
  for i in 0..12 {
    picture(&path(i), i)?;
  }
  let range = range(12);
  let step = range.frame_duration;
  let media = root.import_frames("tiles00.png", range)?;
  let stage = id("tiles");
  let order = [0, 2, 4, 6, 8, 2, 11];
  let layers = order
    .iter()
    .enumerate()
    .map(|(i, n)| Layer {
      controls: None,
      name: None,
      blend: Default::default(),
      blend_space: Default::default(),
      id: id(&format!("tile{i}")),
      source: id("plate"),
      span: Span {
        start: Time::ZERO,
        duration: step,
      },
      offset: step.times(*n).unwrap(),
      transform: Transform {
        x: 160. * i as f64 - 400.,
        width: 160.,
        height: 90.,
        ..Default::default()
      },
      opacity: 1.,
      visible: *n != 11,
      mesh: None,
      motion: None,
      material: None,
      time_map: Default::default(),
    })
    .collect();
  let p = project(&media)?.edit(&[Edit::Create {
    id: stage.clone(),
    name: "Six views".into(),
    object: Object::Scene2D(Stage {
      layers,
      duration: step,
      size: Size {
        width: 960,
        height: 90,
      },
      rig: Default::default(),
    }),
  }])?;
  fs::remove_file(path(11))?;
  let mut engine = Engine::new(root)?;
  let sample = p.source_picture(&stage, Time::ZERO)?;
  let draw = |e: &mut Engine| -> Result<review_media::FrameCost> {
    e.start_measurement();
    let frame = e.picture(&p, &sample, sample.size)?;
    let rgba = e.renderer.capture(&frame)?;
    for (i, n) in order[..6].iter().enumerate() {
      let x = 80 + 160 * i as u32;
      assert!(rgba.pixel(x, 40)[0].abs_diff(10 + *n as u8 * 15) <= 1);
      assert!(rgba.pixel(x + 64, 40)[3].abs_diff(128) <= 1);
    }
    Ok(e.finish_measurement().unwrap().inputs.frames.unwrap())
  };
  let cold = draw(&mut engine)?;
  assert_eq!(cold.parallel, 3);
  assert_eq!(cold.textures, 5);
  assert!(cold.reserved_bytes > 0 && cold.reserved_bytes <= 96 * 1024 * 1024);
  let warm = draw(&mut engine)?;
  assert_eq!(warm.inputs, warm.hits);
  assert_eq!(warm.parallel, 0);
  assert_eq!(warm.reserved_bytes, 0);
  engine.update_root(MediaRoot::new(tempfile::tempdir()?.path())?);
  assert!(engine.picture(&p, &sample, sample.size).is_err());
  engine.update_root(MediaRoot::new(dir.path())?);
  // Expire a draw after submissions. No stale pixels can replace the
  // different content that occupies a worker's path on the next request.
  let calls = std::cell::Cell::new(0);
  assert!(
    engine
      .picture_while(&p, &sample, sample.size, &|| {
        calls.set(calls.get() + 1);
        calls.get() < 5
      })
      .is_err()
  );
  picture(&path(2), 9)?;
  let error = draw(&mut engine).unwrap_err();
  assert!(format!("{error:#}").contains("tiles02"), "{error:#}");
  picture(&path(2), 2)?;
  draw(&mut engine)?;
  Ok(())
}
