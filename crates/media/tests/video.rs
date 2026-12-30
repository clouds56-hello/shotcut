use anyhow::{Result, ensure};
use review_core::{Camera, Content, Effect, MediaKind, Picture, Sample, Size, Time};
use review_media::{Display, Video};
use review_render::Renderer;
use std::{path::Path, process::Command};

#[cfg(windows)]
#[path = "video/service.rs"]
mod service;

fn recording(path: &Path, size: &str) -> Result<()> {
  let filter = format!(
    "color=c=red:s={size}:r=10:d=0.5[r];color=c=blue:s={size}:r=10:d=0.5[b];[r][b]concat=n=2:v=1:a=0"
  );
  let status = Command::new("ffmpeg")
    .args([
      "-v",
      "error",
      "-f",
      "lavfi",
      "-i",
      &filter,
      "-c:v",
      "libx264",
      "-pix_fmt",
      "yuv420p",
      "-threads",
      "2",
      "-preset",
      "ultrafast",
    ])
    .arg(path)
    .status()?;
  ensure!(status.success(), "test video generation failed");
  Ok(())
}

#[test]
#[cfg(windows)]
fn held_windows_pictures_outlive_pane_reuse_resizing_and_unaligned_rows() -> Result<()> {
  use review_media::{MonitorStyle, MonitorTarget};
  let mut renderer = Renderer::new()?;
  let display = Display::new(renderer.gpu())?;
  let mut main = MonitorTarget::default();
  let mut reference = MonitorTarget::default();
  let mut present = |pane: &mut MonitorTarget, width: u32, pixel: [u8; 4]| {
    let size = Size { width, height: 32 };
    let picture = Picture {
      shot: "first".parse().unwrap(),
      target: None,
      size,
      at: Time::ZERO,
      camera: Camera::default(),
      post: vec![],
      content: Content::Media {
        input: Sample {
          media: "source".parse().unwrap(),
          clip: None,
          at: Time::ZERO,
        },
        size,
      },
    };
    let rendered = renderer.render(&picture, size, &mut |gpu, _| {
      gpu.upload(size, &pixel.repeat(width as usize * 32))
    })?;
    display.present(renderer.gpu(), &rendered, MonitorStyle::Picture, Some(pane))
  };
  let first = present(&mut main, 65, [255, 0, 0, 255])?;
  let second = present(&mut main, 65, [0, 0, 255, 255])?;
  let third = present(&mut main, 65, [255; 4])?;
  let other = present(&mut reference, 65, [0, 255, 0, 255])?;
  let resized = present(&mut main, 128, [0, 0, 0, 255])?;
  drop((main, reference));
  for (image, width, bgra) in [
    (first, 65, [0, 0, 255, 255]),
    (second, 65, [255, 0, 0, 255]),
    (third, 65, [255; 4]),
    (other, 65, [0, 255, 0, 255]),
    (resized, 128, [0, 0, 0, 255]),
  ] {
    assert_eq!(image.0.dimensions(), (width, 32));
    assert!(image.0.pixels().all(|p| p.0 == bgra));
  }
  Ok(())
}

#[test]
fn decode_4k_by_timestamp_in_both_directions_and_present_on_the_monitor() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let path = dir.path().join("sample.mp4");
  recording(&path, "3840x2160")?;
  let mut video = Video::open(&path)?;
  let size = Size {
    width: 3840,
    height: 2160,
  };
  assert_eq!(
    video.kind()?,
    MediaKind::Video {
      size,
      duration: Time::seconds(1),
      has_audio: false
    }
  );
  let mut renderer = Renderer::new()?;
  let display = Display::new(renderer.gpu())?;
  let target = Size {
    width: 1920,
    height: 1080,
  };
  let mut shot = Picture {
    shot: "first".parse().unwrap(),
    target: None,
    size,
    at: Time::ZERO,
    camera: Camera::default(),
    post: vec![
      Effect::Exposure { stops: -0.25 },
      Effect::Contrast { amount: 0.9 },
    ],
    content: Content::Media {
      input: Sample {
        media: "video".parse().unwrap(),
        clip: None,
        at: Time::ZERO,
      },
      size,
    },
  };
  for at in [0, 99, 100, 499, 500, 501, 899, 999, 200, 900, 0] {
    let time = Time::millis(at);
    shot.at = time;
    if let Content::Media { input, .. } = &mut shot.content {
      input.at = time
    }
    let frame = renderer.render(&shot, target, &mut |gpu, sample| {
      video.frame(gpu, sample.at)
    })?;
    assert_eq!(
      video.selected_time(),
      Some(Time::millis(at / 100 * 100)),
      "{at}"
    );
    assert_eq!(
      video.frame_times().unwrap().cadence,
      Some(Time::millis(100))
    );
    let _monitor = display.preview(renderer.gpu(), &frame)?;
    let pixels = renderer.capture(&frame)?;
    let c = pixels.pixel(970, 512);
    if at < 500 {
      assert!(c[0] > 200 && c[2] < 50, "{at} {c:?}")
    } else {
      assert!(c[2] > 200 && c[0] < 50, "{at} {c:?}")
    }
  }
  assert!(video.frame(renderer.gpu(), Time::seconds(1)).is_err());
  Ok(())
}

#[test]
fn seeking_into_a_long_variable_rate_hold_uses_the_preceding_sample() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let path = dir.path().join("variable.mp4");
  variable_recording(&path)?;
  let renderer = Renderer::new()?;
  let mut video = Video::open(&path)?;
  for (at, expected) in [
    (1439, 160),
    (1440, 1440),
    (1479, 1440),
    (2800, 2800),
    (2799, 2000),
    (1842, 1480),
    (159, 0),
    (160, 160),
    (1200, 160),
    (0, 0),
    (2600, 2000),
    (1480, 1480),
  ] {
    video.frame(renderer.gpu(), Time::millis(at))?;
    assert_eq!(video.selected_time(), Some(Time::millis(expected)), "{at}");
    let pts = [0, 160, 1440, 1480, 2000, 2800];
    let index = pts.iter().position(|x| *x == expected).unwrap();
    let timing = video.frame_times().expect("timestamp index available");
    assert_eq!(timing.current, Time::millis(expected));
    assert_eq!(
      timing.previous,
      index.checked_sub(1).map(|i| Time::millis(pts[i]))
    );
    assert_eq!(timing.next, pts.get(index + 1).map(|x| Time::millis(*x)));
  }
  Ok(())
}

fn variable_recording(path: &Path) -> Result<()> {
  let status = Command::new("ffmpeg")
    .args([
      "-v",
      "error",
      "-f",
      "lavfi",
      "-i",
      "testsrc2=size=320x180:rate=25:duration=3",
      "-vf",
      "select='eq(n,0)+eq(n,4)+eq(n,36)+eq(n,37)+eq(n,50)+eq(n,70)'",
      "-fps_mode",
      "vfr",
      "-c:v",
      "libx264",
      "-threads",
      "2",
      "-g",
      "60",
      "-bf",
      "2",
      "-pix_fmt",
      "yuv420p",
    ])
    .arg(path)
    .status()?;
  ensure!(
    status.success(),
    "could not generate a variable rate recording"
  );
  Ok(())
}

#[test]
fn sub_nanosecond_seeks_present_the_correct_side_of_a_cut() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let path = dir.path().join("cut.mp4");
  recording(&path, "640x360")?;
  let renderer = Renderer::new()?;
  for scale in [3_528_000_000, u32::MAX] {
    let cut = Time::millis(500);
    let before = Time::new(cut.units_ceil(scale)? - 1, scale)?;
    let after = Time::new(cut.units_floor(scale)? + 1, scale)?;
    for at in [after, before, cut] {
      // Always start cold so the timestamps cross the native seek boundary.
      let mut video = Video::open(&path)?;
      let _ = video.frame(renderer.gpu(), at)?;
      let times = video.frame_times().unwrap();
      let expected = if at < cut { Time::millis(400) } else { cut };
      assert_eq!(times.current, expected);
      assert_eq!(times.previous, Some(expected.minus(Time::millis(100))?));
      assert_eq!(times.next, Some(expected.plus(Time::millis(100))?));
    }
  }
  Ok(())
}

#[test]
fn adopt_only_the_exact_prepared_input_after_a_seek_or_folder_change() -> Result<()> {
  use review_core::{Edit, Id, Object, Project};
  use review_media::{Engine, MediaRoot, PreparedVideo};
  let first = tempfile::tempdir()?;
  let second = tempfile::tempdir()?;
  let file = first.path().join("take.mp4");
  recording(&file, "320x180")?;
  std::fs::copy(&file, second.path().join("take.mp4"))?;
  let root = MediaRoot::new(first.path())?;
  let media = root.import("take.mp4", true)?;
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
  let prime = |at| {
    std::thread::scope(|scope| {
      scope
        .spawn(|| root.prepare_video(&media, at, true))
        .join()
        .unwrap()
    })
  };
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
  let mut engine = Engine::new(root.clone())?;
  let mut render =
    |folder: MediaRoot, pending: PreparedVideo, at: Time, used: bool| -> Result<()> {
      engine.update_root(folder);
      engine.playback_frame(None, |_| ());
      let pic = picture(at)?;
      engine.start_measurement();
      let frame = engine.playback_frame(Some(pending), |e| e.picture(&project, &pic, size))?;
      let cost = engine.finish_measurement().unwrap().inputs;
      let hint = cost.preparation.unwrap();
      assert_eq!(hint.advanced, 0);
      assert_eq!(hint.offered, 1);
      assert_eq!(hint.adopted, u32::from(used));
      assert!(hint.video_bytes > 0 && hint.elapsed_us > 0);
      assert_eq!(cost.cursors, 1);
      assert_eq!(cost.opened, u32::from(!used));
      assert_eq!(cost.cold_cursors, u32::from(!used));
      assert_eq!(cost.reader.seeks, u32::from(!used));
      assert_eq!(cost.reader.decoded == 0, used);
      let pixels = engine.renderer.capture(&frame)?;
      let color = pixels.pixel(160, 90);
      assert_eq!(color[0] > 200, at < Time::millis(500));
      assert_eq!(color[2] > 200, at >= Time::millis(500));
      Ok(())
    };
  let at = Time::millis(499);
  render(root.clone(), prime(at)?, at, true)?;
  render(root.clone(), prime(at)?, Time::millis(500), false)?;
  render(MediaRoot::new(second.path())?, prime(at)?, at, false)?;
  let old = prime(at)?;
  std::fs::rename(&file, first.path().join("previous.mp4"))?;
  std::fs::copy(second.path().join("take.mp4"), &file)?;
  render(root.clone(), old, at, false)?;
  assert!(prime(Time::seconds(1)).is_err());
  // The playhead missed the cut. A permitted forward decode must
  // cross the actual change of color and keep that sample's PTS.
  let after = Time::millis(500);
  for (prepared, at, adopted, advanced) in [
    (
      vec![prime(Time::millis(499))?.after_skipped_entry()],
      after,
      1,
      1,
    ),
    (
      vec![
        prime(Time::millis(499))?.after_skipped_entry(),
        prime(after)?,
      ],
      after,
      1,
      0,
    ),
    (
      vec![prime(after)?.after_skipped_entry()],
      Time::millis(499),
      0,
      0,
    ),
    (
      vec![prime(Time::millis(300))?.after_skipped_entry()],
      after,
      0,
      0,
    ),
  ] {
    engine.playback_frame(None, |_| ());
    let pic = picture(at)?;
    engine.start_measurement();
    let frame = engine.playback_frame(prepared, |e| e.picture(&project, &pic, size))?;
    let cost = engine.finish_measurement().unwrap().inputs;
    let prep = cost.preparation.unwrap();
    assert_eq!((prep.adopted, prep.advanced), (adopted, advanced));
    let chosen = cost.video_sample.unwrap();
    assert_eq!(chosen.requested, at);
    assert_eq!(
      chosen.selected,
      if at < after { Time::millis(400) } else { after }
    );
    assert_eq!(cost.opened, 1 - adopted);
    assert_eq!(cost.reader.seeks, 1 - adopted);
    let pixels = engine.renderer.capture(&frame)?;
    let color = pixels.pixel(160, 90);
    assert_eq!(color[0] > 200, at < after);
    assert_eq!(color[2] > 200, at >= after);
  }
  // Two different instants of one original. Offer them in reverse order
  // and again with only one ready, then verify each actual image.
  let red = Time::millis(140);
  let blue = Time::millis(850);
  for both in [true, false] {
    engine.playback_frame(None, |_| ());
    let mut pending = vec![prime(blue)?];
    if both {
      pending.push(prime(red)?);
    }
    engine.start_measurement();
    let pixels = engine.playback_frame(pending, |e| -> Result<_> {
      let a = e.picture(&project, &picture(red)?, size)?;
      let b = e.picture(&project, &picture(blue)?, size)?;
      Ok([e.renderer.capture(&a)?, e.renderer.capture(&b)?])
    })?;
    let cost = engine.finish_measurement().unwrap().inputs;
    let hint = cost.preparation.unwrap();
    assert_eq!(hint.offered, 1 + u32::from(both));
    assert_eq!(hint.adopted, hint.offered);
    assert_eq!(cost.cursors, 2);
    assert_eq!(cost.cold_cursors, u32::from(!both));
    assert_eq!(cost.reader.seeks, u32::from(!both));
    assert!(pixels[0].pixel(160, 90)[0] > 200);
    assert!(pixels[1].pixel(160, 90)[2] > 200);
  }
  Ok(())
}

fn proxy_fixture(
  root: &review_media::MediaRoot,
  file: &str,
) -> Result<(review_core::Project, review_core::Id)> {
  use review_core::{Edit, Id, Object, Project};
  let id: Id = "take".parse().unwrap();
  let project = Project::default().edit(&[Edit::Create {
    id: id.clone(),
    name: "Original".into(),
    object: Object::Media(root.import(file, false)?),
  }])?;
  Ok((project, id))
}

#[test]
fn a_local_copy_selects_the_original_variable_sample_and_exact_neighbors() -> Result<()> {
  use review_core::SampleWindow;
  use review_media::{Engine, MediaRoot, ProxyEncoder, ProxyFile, ProxyFiles};
  let dir = tempfile::tempdir()?;
  variable_recording(&dir.path().join("variable.mp4"))?;
  let root = MediaRoot::new(dir.path())?;
  let (p, id) = proxy_fixture(&root, "variable.mp4")?;
  let path = dir.path().join("copy.mp4");
  let ms = Time::millis;
  let window = SampleWindow {
    start: ms(310),
    end: ms(2000),
    includes_end: false,
  };
  let mut encoder = ProxyEncoder::new()?;
  let index = encoder.encode(&root, &p, &id, window, &path, |_, _| Ok(()))?;
  assert_eq!(&*index.pts, &[ms(160), ms(1440), ms(1480)]);
  assert_eq!(index.previous, Some(ms(0)));
  assert_eq!(index.next, Some(ms(2000)));
  let mut broken = index.clone();
  broken.pts = vec![ms(160), ms(1440), ms(1440)].into();
  assert!(broken.validate().is_err());
  let mut view = Engine::new(root.clone())?;
  let mut original = Engine::new(root.clone())?;
  view.use_proxies(ProxyFiles::new([ProxyFile {
    path,
    index: index.into(),
  }])?);
  for t in [1439, 1440, 1479, 1999, 2000, 310, 309, 1480, 2800] {
    let at = ms(t);
    let pic = p.source_picture(&id, at)?;
    let a = view.picture(&p, &pic, pic.size)?;
    let b = original.picture(&p, &pic, pic.size)?;
    let now = view.frame_times(&id).unwrap();
    let expected = original.frame_times(&id).unwrap();
    assert_eq!(
      (now.current, now.previous, now.next),
      (expected.current, expected.previous, expected.next)
    );
    assert_eq!(
      view.preview_inputs().proxies,
      u32::from(window.contains(at))
    );
    assert_eq!(original.preview_inputs().proxies, 0);
    let a = view.renderer.capture(&a)?;
    let b = original.renderer.capture(&b)?;
    let mut sum = 0u64;
    for y in (0..180).step_by(4) {
      for x in (0..320).step_by(4) {
        sum += a
          .pixel(x, y)
          .iter()
          .zip(b.pixel(x, y))
          .map(|(&x, &y)| u64::from(x.abs_diff(y)))
          .sum::<u64>();
      }
    }
    assert!(sum < 80 * 45 * 3 * 10, "at {at}, total error {sum}");
  }
  let held = SampleWindow {
    start: ms(1440),
    end: ms(1440),
    includes_end: true,
  };
  let one = encoder.encode(
    &root,
    &p,
    &id,
    held,
    &dir.path().join("held.mp4"),
    |_, _| Ok(()),
  )?;
  assert_eq!(&*one.pts, &[ms(1440)]);
  assert!(one.sample(ms(1440)).is_some());
  assert!(one.sample(ms(1441)).is_none());
  Ok(())
}

#[test]
fn local_copies_are_optional_and_cannot_mask_a_changed_original() -> Result<()> {
  use review_core::SampleWindow;
  use review_media::{Engine, MediaRoot, ProxyEncoder, ProxyFile, ProxyFiles};
  let dir = tempfile::tempdir()?;
  let input = dir.path().join("take.mp4");
  recording(&input, "1920x1080")?;
  let root = MediaRoot::new(dir.path())?;
  let (p, id) = proxy_fixture(&root, "take.mp4")?;
  let copy = dir.path().join("reduced.mp4");
  let ms = Time::millis;
  let window = SampleWindow {
    start: ms(360),
    end: ms(600),
    includes_end: true,
  };
  let mut encoder = ProxyEncoder::new()?;
  let table = encoder.encode(&root, &p, &id, window, &copy, |_, _| Ok(()))?;
  assert_eq!(&*table.pts, &[ms(300), ms(400), ms(500), ms(600)]);
  assert_eq!(
    table.size,
    Size {
      width: 960,
      height: 540
    }
  );
  let files = ProxyFiles::new([ProxyFile {
    path: copy.clone(),
    index: table.into(),
  }])?;
  let mut engine = Engine::new(root.clone())?;
  engine.use_proxies(files.clone());
  let check = |engine: &mut Engine, at: Time, proxies: u32, failures: u32| -> Result<()> {
    let pic = p.source_picture(&id, at)?;
    engine.start_measurement();
    let f = engine.picture(
      &p,
      &pic,
      Size {
        width: 320,
        height: 180,
      },
    )?;
    let cost = engine.finish_measurement().unwrap().inputs;
    assert_eq!(
      (cost.proxy_inputs, cost.proxy_fallbacks),
      (proxies, failures)
    );
    let chosen = cost.video_sample.unwrap();
    assert_eq!(chosen.requested, at);
    assert_eq!(chosen.selected, ms(at.index_of(ms(100))? * 100));
    let px = engine.renderer.capture(&f)?;
    let color = px.pixel(160, 90);
    assert_eq!(color[0] > 200, at < ms(500));
    assert_eq!(color[2] > 200, at >= ms(500));
    Ok(())
  };
  for t in [359, 360, 499, 500, 600, 601, 750, 415] {
    check(&mut engine, ms(t), u32::from(window.contains(ms(t))), 0)?;
  }
  engine.use_proxies(Default::default());
  check(&mut engine, ms(499), 0, 0)?;
  engine.use_proxies(files.clone());
  std::fs::rename(&copy, dir.path().join("moved.mp4"))?;
  check(&mut engine, ms(499), 0, 1)?;
  std::fs::write(&copy, b"wrong movie")?;
  engine.use_proxies(files.clone());
  check(&mut engine, ms(500), 0, 1)?;
  std::fs::rename(dir.path().join("moved.mp4"), &copy)?;
  engine.use_proxies(files);
  check(&mut engine, ms(500), 1, 0)?;
  std::fs::rename(&input, dir.path().join("backup.mp4"))?;
  let pic = p.source_picture(&id, ms(500))?;
  assert!(engine.picture(&p, &pic, pic.size).is_err());
  std::fs::write(input, b"replaced recording")?;
  assert!(engine.picture(&p, &pic, pic.size).is_err());
  Ok(())
}

#[test]
fn prime_a_local_movie_and_reject_an_original_changed_after_priming() -> Result<()> {
  use review_core::{Object, SampleWindow};
  use review_media::{Engine, MediaRoot, ProxyEncoder, ProxyFile, ProxyFiles};
  let d = tempfile::tempdir()?;
  let input = d.path().join("take.mp4");
  recording(&input, "1920x1080")?;
  let root = MediaRoot::new(d.path())?;
  let (p, id) = proxy_fixture(&root, "take.mp4")?;
  let Object::Media(media) = &p.get(&id)?.object else {
    unreachable!()
  };
  let ms = Time::millis;
  let window = SampleWindow {
    start: ms(360),
    end: ms(600),
    includes_end: true,
  };
  let path = d.path().join("local.mp4");
  let index = ProxyEncoder::new()?
    .encode(&root, &p, &id, window, &path, |_, _| Ok(()))?
    .into();
  let file = ProxyFile {
    path: path.clone(),
    index,
  };
  let pool = ProxyFiles::new([file.clone()])?;
  let picture = p.source_picture(&id, ms(500))?;
  let mut engine = Engine::new(root.clone())?;
  engine.use_proxies(pool.clone());
  let reader = root
    .prepare_proxy(media, &file, ms(420), true)?
    .after_skipped_entry();
  engine.start_measurement();
  let surface = engine.playback_frame([reader], |e| {
    e.picture(
      &p,
      &picture,
      Size {
        width: 320,
        height: 180,
      },
    )
  })?;
  let result = engine.finish_measurement().unwrap().inputs;
  assert_eq!(result.proxy_inputs, 1);
  assert_eq!(result.preparation.unwrap().advanced, 1);
  assert_eq!(result.opened, 0);
  assert!(engine.renderer.capture(&surface)?.pixel(160, 90)[2] > 200);
  engine.use_proxies(pool.clone());
  let reader = root.prepare_proxy(media, &file, ms(500), true)?;
  std::fs::rename(&path, d.path().join("survivor.mp4"))?;
  std::fs::write(&path, b"damaged preview")?;
  engine.playback_frame([reader], |e| {
    e.picture(
      &p,
      &picture,
      Size {
        width: 320,
        height: 180,
      },
    )
  })?;
  assert_eq!(engine.preview_inputs().fallbacks, 1);
  std::fs::rename(d.path().join("survivor.mp4"), &path)?;
  engine.use_proxies(pool);
  let reader = root.prepare_proxy(media, &file, ms(500), true)?;
  std::fs::rename(&input, d.path().join("before.mp4"))?;
  std::fs::write(&input, b"different original")?;
  let missing = engine.playback_frame([reader], |e| {
    e.picture(
      &p,
      &picture,
      Size {
        width: 320,
        height: 180,
      },
    )
  });
  assert!(missing.is_err());
  Ok(())
}

#[test]
fn a_comparison_offer_expires_with_its_pair_and_preserves_both_frames() -> Result<()> {
  use review_media::{Engine, MediaRoot};
  let tmp = tempfile::tempdir()?;
  recording(&tmp.path().join("pair.mp4"), "320x180")?;
  let root = MediaRoot::new(tmp.path())?;
  let (project, id) = proxy_fixture(&root, "pair.mp4")?;
  let media = root.import("pair.mp4", false)?;
  let mut engine = Engine::new(root.clone())?;
  let at = Time::millis;
  let draw = |engine: &mut Engine, ms| -> Result<()> {
    let picture = project.source_picture(&id, at(ms))?;
    let frame = engine.picture(&project, &picture, picture.size)?;
    let image = engine.renderer.capture(&frame)?;
    let pixel = image.pixel(140, 90);
    assert_eq!(pixel[0] > 200, ms < 500);
    assert_eq!(pixel[2] > 200, ms >= 500);
    assert_eq!(engine.frame_times(&id).unwrap().current, at(ms));
    Ok(())
  };
  assert!(!engine.can_continue_video(&media, at(600)));
  let reader = root.prepare_video(&media, at(100), true)?;
  engine.start_measurement();
  engine.monitor_frame(|engine| -> Result<()> {
    draw(engine, 600)?;
    engine.offer_monitor_video(reader);
    draw(engine, 100)
  })?;
  let used = engine.finish_measurement().unwrap().inputs;
  assert_eq!(used.cursors, 2);
  assert_eq!(used.opened, 1);
  assert_eq!(used.shared_tracks, 0);
  assert_eq!(used.preparation.unwrap().adopted, 1);
  assert!(engine.can_continue_video(&media, at(200)));
  assert!(engine.can_continue_video(&media, at(700)));
  assert!(!engine.can_continue_video(&media, at(0)));
  let unused = root.prepare_video(&media, at(0), true)?;
  engine.start_measurement();
  engine.monitor_frame(|engine| -> Result<()> {
    draw(engine, 700)?;
    engine.offer_monitor_video(unused);
    draw(engine, 200)
  })?;
  // A later thumbnail cannot adopt a cancelled reference.
  draw(&mut engine, 0)?;
  let cold = engine.finish_measurement().unwrap().inputs;
  assert_eq!(cold.preparation.unwrap().adopted, 0);
  assert_eq!(cold.opened, 1);
  assert_eq!(cold.shared_tracks, 1);
  assert_eq!(cold.reader.seeks, 1);
  Ok(())
}

#[test]
fn filmstrips_leave_both_parked_cameras_ready_for_the_next_frame() -> Result<()> {
  use review_core::SampleWindow;
  use review_media::{Engine, MediaRoot, ProxyEncoder, ProxyFile, ProxyFiles};
  let temp = tempfile::tempdir()?;
  recording(&temp.path().join("pair.mp4"), "320x180")?;
  let root = MediaRoot::new(temp.path())?;
  let (project, id) = proxy_fixture(&root, "pair.mp4")?;
  let path = temp.path().join("local.mp4");
  let index = ProxyEncoder::new()?.encode(
    &root,
    &project,
    &id,
    SampleWindow {
      start: Time::ZERO,
      end: Time::seconds(1),
      includes_end: false,
    },
    &path,
    |_, _| Ok(()),
  )?;
  let local = ProxyFiles::new([ProxyFile {
    path,
    index: index.into(),
  }])?;
  for proxy in [false, true] {
    let mut e = Engine::new(root.clone())?;
    if proxy {
      e.use_proxies(local.clone());
    }
    let draw = |e: &mut Engine, ms: u64| -> Result<()> {
      let at = Time::millis(ms);
      let picture = project.source_picture(&id, at)?;
      let frame = e.picture(&project, &picture, picture.size)?;
      assert_eq!(e.frame_times(&id).unwrap().current, at);
      assert_eq!(e.preview_inputs().proxies, u32::from(proxy));
      let image = e.renderer.capture(&frame)?;
      let dot = image.pixel(140, 90);
      if ms >= 500 {
        assert!(dot[2] > 200);
      } else {
        assert!(dot[0] > 200);
      }
      Ok(())
    };
    let pair = |e: &mut Engine, offset: u64| -> Result<()> {
      draw(e, 600 + offset)?;
      draw(e, 100 + offset)
    };
    e.monitor_frame(|e| pair(e, 0))?;
    e.start_measurement();
    // An exact lookup can borrow either parked image. Sampling a
    // different part of the same file must not move those two cursors.
    pair(&mut e, 0)?;
    let hits = e.finish_measurement().unwrap().inputs;
    assert_eq!(hits.reader.decoded, 0);
    assert!(hits.video_sample.is_none());
    assert_eq!(hits.cursors, 2);
    for n in 0..2 {
      e.start_measurement();
      for t in [400, 900, 800, 300, 800, 300, 400, 900] {
        draw(&mut e, t)?;
      }
      assert!(e.finish_measurement().unwrap().inputs.cursors <= 4);
      e.start_measurement();
      e.playback_frame(None, |e| pair(e, (n + 1) * 100))?;
      let cost = e.finish_measurement().unwrap().inputs;
      assert_eq!(cost.cursors, 2);
      assert_eq!(cost.opened, 0);
      assert_eq!(cost.reader.seeks, 0);
      assert_eq!(cost.reader.decoded, 2);
    }
  }
  Ok(())
}

#[test]
fn nearby_offsets_in_a_split_keep_their_own_decoders_and_share_identical_requests() -> Result<()> {
  use review_media::{Engine, MediaRoot};
  let dir = tempfile::tempdir()?;
  recording(&dir.path().join("split.mp4"), "320x180")?;
  let root = MediaRoot::new(dir.path())?;
  let (project, id) = proxy_fixture(&root, "split.mp4")?;
  let mut engine = Engine::new(root)?;
  for n in 0..5 {
    let start = Time::millis(n * 100 + 10);
    let end = Time::millis(300 + n * 100 + 10);
    engine.start_measurement();
    engine.playback_frame([], |e| -> Result<()> {
      for at in [start, start, end, end] {
        let p = project.source_picture(&id, at)?;
        let frame = e.picture(&project, &p, p.size)?;
        let pixels = e.renderer.capture(&frame)?;
        let dot = pixels.pixel(160, 90);
        assert_eq!(dot[0] > 200, at < Time::millis(500));
        assert_eq!(dot[2] > 200, at >= Time::millis(500));
      }
      Ok(())
    })?;
    let cost = engine.finish_measurement().unwrap().inputs;
    assert_eq!(cost.cursors, 2, "step {n}");
    if n > 0 {
      assert_eq!(cost.opened, 0, "step {n}");
      assert_eq!(cost.reader.seeks, 0, "step {n}");
      assert_eq!(cost.reader.decoded, 2, "step {n}");
    }
  }
  Ok(())
}

#[test]
fn thumbnail_borrows_a_known_hold_beyond_the_forward_seek_threshold() -> Result<()> {
  use review_media::{Engine, MediaRoot};
  let dir = tempfile::tempdir()?;
  variable_recording(&dir.path().join("holds.mp4"))?;
  let root = MediaRoot::new(dir.path())?;
  let (project, id) = proxy_fixture(&root, "holds.mp4")?;
  let mut engine = Engine::new(root)?;
  let draw = |engine: &mut Engine, ms, expected| -> Result<()> {
    let picture = project.source_picture(&id, Time::millis(ms))?;
    let _frame = engine.picture(&project, &picture, picture.size)?;
    assert_eq!(
      engine.frame_times(&id).unwrap().current,
      Time::millis(expected)
    );
    Ok(())
  };
  // Off-grid decoding has already seen the next timestamp at 1.44 s.
  engine.monitor_frame(|engine| draw(engine, 161, 160))?;
  engine.start_measurement();
  draw(&mut engine, 1439, 160)?;
  draw(&mut engine, 170, 160)?;
  let cost = engine.finish_measurement().unwrap().inputs;
  assert_eq!(cost.cursors, 1);
  assert_eq!(cost.opened, 0);
  assert_eq!(cost.reader.seeks, 0);
  assert_eq!(cost.reader.decoded, 0);
  // A request on the boundary needs a separate cursor.
  engine.start_measurement();
  draw(&mut engine, 1440, 1440)?;
  assert_eq!(engine.finish_measurement().unwrap().inputs.cursors, 2);
  Ok(())
}

#[test]
fn a_turn_reuses_source_pixels_and_leaves_the_advancing_reader_ahead() -> Result<()> {
  use review_core::SampleWindow;
  use review_media::{Engine, MediaRoot, ProxyEncoder, ProxyFile, ProxyFiles};
  use review_render::Observer;
  let temp = tempfile::tempdir()?;
  recording(&temp.path().join("turn.mp4"), "320x180")?;
  let root = MediaRoot::new(temp.path())?;
  let (project, id) = proxy_fixture(&root, "turn.mp4")?;
  let path = temp.path().join("local.mp4");
  let index = ProxyEncoder::new()?.encode(
    &root,
    &project,
    &id,
    SampleWindow {
      start: Time::ZERO,
      end: Time::seconds(1),
      includes_end: false,
    },
    &path,
    |_, _| Ok(()),
  )?;
  let local = ProxyFiles::new([ProxyFile {
    path,
    index: index.into(),
  }])?;
  let mut e = Engine::new(root.clone())?;
  let mut baseline = Engine::new(root.clone())?;
  let draw = |e: &mut Engine, ms, yaw| -> Result<_> {
    let at = Time::millis(ms);
    let picture = project.source_picture(&id, at)?;
    let view = Observer {
      yaw,
      ..Default::default()
    };
    e.start_measurement();
    let (rendered, guides) =
      e.playback_frame([], |e| e.observe(&project, &picture, picture.size, view))?;
    let stats = e.finish_measurement().unwrap().inputs;
    let selected = Time::millis(ms / 100 * 100);
    let timing = e.frame_times(&id).unwrap();
    assert_eq!(stats.video_inputs, 1);
    assert_eq!(stats.video_sample.unwrap().selected, selected);
    assert_eq!(stats.video_sample.unwrap().requested, at);
    assert_eq!(timing.current, selected);
    if ms < 900 {
      assert_eq!(timing.next, Some(selected.plus(Time::millis(100))?));
    }
    assert_eq!(stats.cursors, 1);
    assert!((1..=48 * 1024 * 1024).contains(&stats.projection_bytes));
    Ok((stats, e.renderer.capture(&rendered)?.rgba, guides.gate))
  };
  for proxy in [false, true, false] {
    let files = if proxy {
      local.clone()
    } else {
      ProxyFiles::default()
    };
    e.use_proxies(files.clone());
    baseline.use_proxies(files);
    let (first, red, before) = draw(&mut e, 399, -24.)?;
    assert_eq!(first.reused_inputs, 0);
    assert_eq!(first.proxy_inputs, u32::from(proxy));
    let (_, blue, _) = draw(&mut e, 600, -24.)?;
    assert!(red != blue);
    let (_, expected, gate) = draw(&mut baseline, 350, 19.)?;
    let (back, pixels, after) = draw(&mut e, 350, 19.)?;
    assert_eq!(back.reused_inputs, 1);
    assert_eq!(back.proxy_inputs, u32::from(proxy));
    assert_eq!(
      (back.opened, back.reader.seeks, back.reader.decoded),
      (0, 0, 0)
    );
    assert!(pixels == expected && pixels != red);
    assert_eq!(after, gate);
    assert_ne!(before, after);
    let (next, _, _) = draw(&mut e, 700, 24.)?;
    assert_eq!(
      (next.opened, next.reader.seeks, next.reader.decoded),
      (0, 0, 1)
    );
    e.start_measurement();
    let picture = project.source_picture(&id, Time::millis(700))?;
    e.monitor_frame(|e| e.picture(&project, &picture, picture.size))?;
    assert_eq!(e.finish_measurement().unwrap().inputs.projection_bytes, 0);
  }
  Ok(())
}

#[test]
fn turning_a_split_with_two_offsets_keeps_both_cursors() -> Result<()> {
  use review_media::{Engine, MediaRoot};
  let temp = tempfile::tempdir()?;
  recording(&temp.path().join("trims.mp4"), "320x180")?;
  let root = MediaRoot::new(temp.path())?;
  let (project, id) = proxy_fixture(&root, "trims.mp4")?;
  let mut e = Engine::new(root)?;
  for (offset, hits) in [(0, 0), (100, 0), (0, 2), (200, 0)] {
    e.start_measurement();
    e.playback_frame([], |e| -> Result<()> {
      for ms in [offset, offset + 500] {
        let t = Time::millis(ms);
        let picture = project.source_picture(&id, t)?;
        e.observe(&project, &picture, picture.size, Default::default())?;
        assert_eq!(e.frame_times(&id).unwrap().current, t);
      }
      Ok(())
    })?;
    let cost = e.finish_measurement().unwrap().inputs;
    assert_eq!(cost.cursors, 2, "at {offset} ms with {hits} reused");
    assert_eq!(cost.reused_inputs, hits);
    if offset > 0 || hits > 0 {
      assert_eq!((cost.opened, cost.reader.seeks), (0, 0));
      assert_eq!(cost.reader.decoded, 2 - hits);
    }
  }
  Ok(())
}

#[test]
fn projecting_the_next_cut_keeps_the_last_visible_video_for_a_turn() -> Result<()> {
  use review_media::{Engine, MediaRoot};
  let temp = tempfile::tempdir()?;
  recording(&temp.path().join("before.mp4"), "320x180")?;
  let root = MediaRoot::new(temp.path())?;
  let (project, id) = proxy_fixture(&root, "before.mp4")?;
  let mut engine = Engine::new(root)?;
  let slot = |n| Time::new(n, 24).unwrap();
  let picture = project.source_picture(&id, Time::millis(600))?;
  let mut render = |head, frame, video| -> Result<_> {
    engine.start_measurement();
    engine.scene_playback_frame(slot(head), slot(frame), [], |e| -> Result<()> {
      if video {
        for _ in 0..2 {
          e.observe(&project, &picture, picture.size, Default::default())?;
          assert_eq!(e.frame_times(&id).unwrap().current, Time::millis(600));
        }
      }
      Ok(())
    })?;
    Ok(engine.finish_measurement().unwrap().inputs)
  };
  let last = render(59, 59, true)?;
  assert_eq!(last.reader.decoded, 1);
  assert!(last.projection_bytes > 0);
  let ahead = render(59, 60, false)?;
  assert_eq!(ahead.cursors, 1);
  assert_eq!(ahead.projection_bytes, last.projection_bytes);
  let turn = render(59, 59, true)?;
  assert_eq!(
    (turn.reused_inputs, turn.reader.seeks, turn.opened),
    (2, 0, 0)
  );
  let across = render(60, 61, false)?;
  assert_eq!((across.cursors, across.projection_bytes), (0, 0));
  render(71, 72, true)?;
  let jumped = render(5, 6, false)?;
  assert_eq!((jumped.cursors, jumped.projection_bytes), (0, 0));
  Ok(())
}

#[test]
fn revisit_a_track_in_a_full_pool_while_preserving_both_sample_positions() -> Result<()> {
  use review_media::{Engine, MediaRoot};
  let tmp = tempfile::tempdir()?;
  let root = MediaRoot::new(tmp.path())?;
  let mut movies = Vec::new();
  for path in ["one.mp4", "two.mp4", "three.mp4", "four.mp4"] {
    let file = tmp.path().join(path);
    if movies.is_empty() {
      recording(&file, "320x180")?;
    } else {
      std::fs::copy(tmp.path().join("one.mp4"), file)?;
    }
    movies.push(proxy_fixture(&root, path)?);
  }
  let mut engine = Engine::new(root.clone())?;
  let draw = |e: &mut Engine, index: usize, ms: u64| -> Result<()> {
    let (project, id) = &movies[index];
    let at = Time::millis(ms);
    let picture = project.source_picture(id, at)?;
    let frame = e.picture(project, &picture, picture.size)?;
    let image = e.renderer.capture(&frame)?;
    let pixel = image.pixel(120, 90);
    assert_eq!(pixel[0] > 200, ms < 500);
    assert_eq!(pixel[2] > 200, ms >= 500);
    assert_eq!(e.frame_times(id).unwrap().current, at);
    Ok(())
  };
  for index in 0..4 {
    engine.monitor_frame(|e| draw(e, index, 800))?;
  }
  // Revisit the second file at an earlier time in a full pool.
  // The later sample must still be ready for the other camera.
  engine.start_measurement();
  engine.monitor_frame(|e| -> Result<()> {
    draw(e, 1, 100)?;
    draw(e, 1, 800)
  })?;
  let revisit = engine.finish_measurement().unwrap().inputs;
  assert_eq!(revisit.cursors, 4);
  assert_eq!(revisit.opened, 1);
  assert_eq!(revisit.shared_tracks, 1);
  assert_eq!(revisit.reader.decoded, 1);
  assert_eq!(revisit.reader.seeks, 1);
  // In one monitor draw a different offset of that same file
  // requires a separate cursor. The original still advances in place.
  engine.start_measurement();
  engine.monitor_frame(|e| -> Result<()> {
    draw(e, 1, 200)?;
    draw(e, 1, 900)?;
    draw(e, 1, 0)?;
    draw(e, 1, 200)
  })?;
  let split = engine.finish_measurement().unwrap().inputs;
  assert_eq!(split.cursors, 4);
  assert_eq!(split.opened, 1);
  assert_eq!(split.shared_tracks, 1);
  assert_eq!(split.reader.seeks, 1);
  engine.start_measurement();
  engine.monitor_frame(|e| -> Result<()> {
    draw(e, 1, 300)?;
    draw(e, 1, 100)?;
    draw(e, 1, 900)
  })?;
  let warm = engine.finish_measurement().unwrap().inputs;
  assert_eq!(warm.opened, 0);
  assert_eq!(warm.shared_tracks, 0);
  assert_eq!(warm.reader.seeks, 0);

  let media = root.import("two.mp4", false)?;
  let reader = root.prepare_video(&media, Time::ZERO, true)?;
  engine.start_measurement();
  engine.monitor_frame(|e| {
    e.offer_monitor_video(reader);
    draw(e, 1, 0)
  })?;
  let prepared = engine.finish_measurement().unwrap().inputs;
  assert_eq!(prepared.preparation.unwrap().adopted, 1);
  assert_eq!(prepared.reader.seeks, 0);

  // A changed file at the same location must still fail validation.
  let changed = tmp.path().join("replacement");
  std::fs::write(&changed, b"changed recording")?;
  std::fs::rename(changed, tmp.path().join("two.mp4"))?;
  let error = engine.monitor_frame(|e| draw(e, 1, 800)).unwrap_err();
  ensure!(
    format!("{error:#}").contains("mismatched media"),
    "{error:#}"
  );
  Ok(())
}
