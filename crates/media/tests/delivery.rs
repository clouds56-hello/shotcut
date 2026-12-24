use anyhow::Result;
use review_core::*;
use review_media::{Engine, MediaRoot, Mixer, Video, export};
use std::{fs, path::Path, process::Command};

fn id(value: &str) -> Id {
  value.parse().unwrap()
}
const SIZE: Size = Size {
  width: 320,
  height: 180,
};

fn cut(root: &Path) -> Result<Project> {
  let mut edits = vec![];
  let mut add = |name: &str, object: Object| {
    edits.push(Edit::Create {
      id: id(name),
      name: name.to_owned(),
      object,
    })
  };
  let mut shots = vec![];
  for (name, rgb) in [("red", [232, 38, 12, 255]), ("green", [12, 211, 54, 255])] {
    let path = format!("{name}.png");
    image::RgbaImage::from_pixel(SIZE.width, SIZE.height, image::Rgba(rgb))
      .save(root.join(&path))?;
    add(
      name,
      Object::Media(Media {
        folder: None,
        identity: None,
        path,
        media: MediaKind::Image { size: SIZE },
      }),
    );
    let shot = format!("s-{name}");
    add(
      &shot,
      Object::from(Shot {
        time_map: Default::default(),
        focus_target: None,
        tracking: None,
        motion: None,
        source: id(name),
        size: SIZE,
        offset: Time::ZERO,
        duration: Time::millis(500),
        camera: Camera::default(),
        post: vec![],
      }),
    );
    shots.push(Placement {
      transition: None,
      id: id(name),
      shot: id(&shot),
    });
  }
  assert!(
    Command::new("ffmpeg")
      .args([
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=1:sample_rate=44100"
      ])
      .arg(root.join("tone.wav"))
      .status()?
      .success()
  );
  let kind = MediaRoot::new(root)?.inspect("tone.wav")?;
  assert_eq!(
    kind,
    MediaKind::Audio {
      duration: Time::seconds(1)
    }
  );
  add(
    "tone",
    Object::Media(Media {
      folder: None,
      identity: None,
      path: "tone.wav".into(),
      media: kind,
    }),
  );
  add(
    "film",
    Object::Sequence(Sequence {
      post: Vec::new(),
      size: SIZE,
      frame_duration: Time::millis(40),
      shots,
      audio: vec![Sound {
        balance: 0.,
        low_cut_hz: 0,
        envelope: Default::default(),
        id: id("bed"),
        source: id("tone"),
        span: Span {
          start: Time::millis(125),
          duration: Time::millis(750),
        },
        offset: Time::millis(125),
        gain: 0.7,
      }],
    }),
  );
  Ok(Project::default().edit(&edits)?)
}

fn energy(samples: &[[f32; 2]]) -> f32 {
  (samples.iter().map(|s| s[0] * s[0]).sum::<f32>() / samples.len() as f32).sqrt()
}

#[test]
fn hardware_h264_export_matches_preview_with_continuous_music_across_two_shots() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let project = cut(dir.path())?;
  let root = MediaRoot::new(dir.path())?;
  let seq = id("film");
  let mut mixer = Mixer::new(&root, &project, &seq)?;
  let samples = mixer.render(0..48000)?;
  assert_eq!(energy(&samples[..6000]), 0.);
  assert!(energy(&samples[6050..41900]) > 0.03);
  assert_eq!(energy(&samples[42000..]), 0.);
  assert_eq!(samples[23000..25000], mixer.render(23000..25000)?);
  let path = dir.path().join("film.mp4");
  let result = export(root.clone(), &project, &seq, &path, true)?;
  let probe = Command::new("ffprobe")
    .args([
      "-v",
      "error",
      "-select_streams",
      "v:0",
      "-show_entries",
      "stream=color_space,color_primaries,color_transfer,color_range,pix_fmt,r_frame_rate",
    ])
    .arg(&path)
    .output()?;
  assert!(probe.status.success());
  let tags = String::from_utf8(probe.stdout)?;
  for key in ["color_space", "color_transfer", "color_primaries"] {
    assert!(tags.contains(&format!("{key}=bt709")), "{tags}");
  }
  let raw = Command::new("ffmpeg")
    .args(["-v", "error", "-i"])
    .arg(&path)
    .args([
      "-frames:v",
      "1",
      "-f",
      "rawvideo",
      "-pix_fmt",
      "rgba",
      "pipe:1",
    ])
    .output()?;
  assert!(raw.status.success());
  assert!(
    raw.stdout[..4]
      .iter()
      .zip([232, 38, 12, 255])
      .all(|(&x, y)| x.abs_diff(y) <= 4)
  );
  assert_eq!((result.frames, result.samples), (25, 48000));
  let mut movie = Video::open(&path)?;
  let MediaKind::Video {
    has_audio,
    size,
    duration,
  } = movie.kind()?
  else {
    panic!("missing video")
  };
  assert!(has_audio);
  assert_eq!(size, SIZE);
  assert!((duration.as_seconds() - 1.).abs() <= 0.025, "{duration}");
  let check = movie.audio(0, 48000)?;
  assert!(energy(&check[..5000]) < 0.002);
  assert!(energy(&check[22800..25200]) > 0.03);
  assert!(energy(&check[43000..]) < 0.002);
  let mut engine = Engine::new(root.clone())?;
  for ms in [0, 480, 520, 960, 40] {
    let time = Time::millis(ms);
    let expected = engine.pixels(&project, &seq, time)?;
    let frame = project.frame(&seq, time)?;
    let output = engine
      .renderer
      .render(&frame.picture, SIZE, &mut |gpu, _| movie.frame(gpu, time))?;
    let actual = engine.renderer.capture(&output)?;
    let (a, b) = (expected.pixel(120, 60), actual.pixel(120, 60));
    assert!(
      a.iter().zip(b).all(|(&x, &y)| x.abs_diff(y) <= 8),
      "at {time}: {a:?} and {b:?}"
    );
  }
  let before = fs::read(&path)?;
  assert!(export(root.clone(), &project, &seq, &path, false).is_err());
  assert_eq!(fs::read(&path)?, before);
  fs::remove_file(dir.path().join("green.png"))?;
  let failed = dir.path().join("incomplete.mp4");
  assert!(export(root, &project, &seq, &failed, false).is_err());
  assert!(!failed.exists());
  Ok(())
}

#[test]
fn writer_keeps_both_encoders_moving_beyond_the_initial_buffers() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let base = cut(dir.path())?;
  let seq = id("film");
  let mut film = base.sequence(&seq)?.clone();
  film.frame_duration = Time::new(1, 24)?;
  let sound = film.audio[0].clone();
  film.shots.clear();
  film.audio.clear();
  for i in 0..11 {
    for shot in ["red", "green"] {
      film.shots.push(Placement {
        transition: None,
        id: id(&format!("{shot}-{i}")),
        shot: id(&format!("s-{shot}")),
      });
    }
    film.audio.push(Sound {
      id: id(&format!("bell-{i}")),
      span: Span {
        start: Time::seconds(i),
        duration: Time::seconds(1),
      },
      offset: Time::ZERO,
      ..sound.clone()
    });
  }
  let project = base.edit(&[Edit::Replace {
    id: seq.clone(),
    object: Object::Sequence(film),
  }])?;
  let path = dir.path().join("longer.mp4");
  let movie = export(MediaRoot::new(dir.path())?, &project, &seq, &path, false)?;
  assert_eq!((movie.frames, movie.samples), (264, 528000));
  let mut movie = Video::open(&path)?;
  assert!(energy(&movie.audio(510000, 12000)?) > 0.03);
  Ok(())
}

#[test]
fn superseded_dissolve_skips_the_next_input_and_leaves_the_engine_usable() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let base = cut(dir.path())?;
  let seq = id("film");
  let mut film = base.sequence(&seq)?.clone();
  film.audio.clear();
  film.shots[1].transition = Some(Transition {
    from: id("red"),
    duration: Time::millis(250),
    blend: Blend::Dissolve,
    easing: Easing::Linear,
  });
  let project = base.edit(&[Edit::Replace {
    id: seq.clone(),
    object: Object::Sequence(film),
  }])?;
  let at = Time::millis(375);
  let frame = project.frame(&seq, at)?;
  let mut engine = Engine::new(MediaRoot::new(dir.path())?)?;
  for count in [0, 1] {
    let remaining = std::cell::Cell::new(count);
    let current = || match remaining.get() {
      0 => false,
      n => {
        remaining.set(n - 1);
        true
      }
    };
    engine.start_measurement();
    let result = engine.render_while(&project, &frame, SIZE, &current);
    assert!(result.is_err());
    let stats = engine.finish_measurement().unwrap();
    assert_eq!(stats.inputs.inputs, count);
    assert_eq!(stats.presentation.surfaces, 0);
  }
  engine.start_measurement();
  let pixels = engine.pixels(&project, &seq, at)?;
  assert_eq!(engine.finish_measurement().unwrap().inputs.inputs, 2);
  let p = pixels.pixel(131, 80);
  assert!(p[0] > 140 && p[1] > 128);
  Ok(())
}

#[test]
fn decoded_transitions_and_music_match_the_frame_schedule() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let base = cut(dir.path())?;
  let root = MediaRoot::new(dir.path())?;
  let seq = id("film");
  let mut film = base.sequence(&seq)?.clone();
  film.frame_duration = Time::millis(25);
  let entry = |from: &str, blend: Blend| {
    Some(Transition {
      from: id(from),
      duration: Time::millis(250),
      blend,
      easing: Easing::Linear,
    })
  };
  film.shots[1].transition = entry("red", Blend::Dissolve);
  film.shots.push(Placement {
    id: id("return"),
    shot: id("s-red"),
    transition: entry(
      "green",
      Blend::Wipe {
        direction: Direction::Right,
        feather: 0.,
      },
    ),
  });
  let project = base.edit(&[Edit::Replace {
    id: seq.clone(),
    object: Object::Sequence(film),
  }])?;
  let path = dir.path().join("joined.mp4");
  let encoded = export(root.clone(), &project, &seq, &path, true)?;
  assert_eq!((encoded.frames, encoded.samples), (40, 48000));
  let mut movie = Video::open(&path)?;
  let mut engine = Engine::new(root.clone())?;
  for index in [0, 9, 10, 11, 15, 19, 20, 21, 25, 29, 30, 39] {
    let time = Time::millis(index * 25);
    let pixels = engine.pixels(&project, &seq, time)?;
    let shot = base.picture(&id("s-red"), Time::ZERO)?;
    let rendered = engine
      .renderer
      .render(&shot, SIZE, &mut |gpu, _| movie.frame(gpu, time))?;
    let actual = engine.renderer.capture(&rendered)?;
    for x in [18, 131, 183, 301] {
      let (a, b) = (pixels.pixel(x, 80), actual.pixel(x, 80));
      assert!(
        a.iter().zip(b).all(|(&v, &w)| v.abs_diff(w) <= 9),
        "{time} at x={x}, expected {a:?}, found {b:?}"
      );
    }
    if index == 15 {
      let p = actual.pixel(131, 80);
      assert!(p[0] > 140 && p[1] > 128);
    }
    if index == 25 {
      assert!(actual.pixel(18, 80)[0] > 210 && actual.pixel(301, 80)[1] > 190);
    }
  }
  let before = Mixer::new(&root, &base, &seq)?.render(0..48000)?;
  let after = Mixer::new(&root, &project, &seq)?.render(0..48000)?;
  assert_eq!(before, after);
  let sound = movie.audio(0, 48000)?;
  for n in (12000..36000).step_by(2400) {
    assert!(energy(&sound[n..n + 2400]) > 0.025);
  }
  Ok(())
}

#[path = "delivery/mix.rs"]
mod mix;

#[path = "delivery/color.rs"]
mod color;

#[test]
fn an_output_claimed_during_encoding_is_never_overwritten() -> Result<()> {
  use review_media::{encode, file_identity};
  let dir = tempfile::tempdir()?;
  let project = cut(dir.path())?;
  let path = dir.path().join("finished.mp4");
  let root = MediaRoot::new(dir.path())?;
  let count = || dir.path().read_dir().unwrap().count();
  let initial = count();
  let stage = || encode(root.clone(), &project, &id("film"), &path, false);
  let pending = stage()?;
  assert!(!path.exists());
  let identity = pending.identity(true)?;
  assert!(identity.valid() && identity.sha256.is_some());
  fs::write(&path, b"another export")?;
  assert!(pending.publish().is_err());
  assert_eq!(fs::read(&path)?, b"another export");
  assert_eq!(count(), initial + 1);
  fs::remove_file(&path)?;
  drop(stage()?);
  assert_eq!(count(), initial);
  let movie = stage()?;
  let info = movie.details();
  let identity = movie.identity(true)?;
  assert_eq!(movie.publish()?, info);
  assert_eq!(file_identity(&path, true)?, identity);
  assert_eq!(count(), initial + 1);
  Ok(())
}

#[path = "delivery/duration.rs"]
mod duration;

#[path = "delivery/space.rs"]
mod space;
