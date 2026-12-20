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
      Object::Shot(Shot {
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
      size: SIZE,
      frame_duration: Time::millis(40),
      shots,
      audio: vec![Sound {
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
