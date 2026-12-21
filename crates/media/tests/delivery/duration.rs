use super::*;

fn stream_time(path: &Path, selector: &str) -> Result<Time> {
  let report = Command::new("ffprobe")
    .args([
      "-v",
      "error",
      "-select_streams",
      selector,
      "-show_entries",
      "stream=time_base,duration_ts",
      "-of",
      "default=nw=1",
    ])
    .arg(path)
    .output()?;
  anyhow::ensure!(report.status.success(), "probe failed");
  let output = String::from_utf8(report.stdout)?;
  let field = |key: &str| {
    output
      .lines()
      .find_map(|line| line.strip_prefix(key))
      .ok_or_else(|| anyhow::anyhow!("missing {key} in {output}"))
  };
  let (n, d) = field("time_base=")?.split_once('/').unwrap();
  let ticks = field("duration_ts=")?.parse::<u64>()?;
  Ok(Time::new(n.parse::<u64>()? * ticks, d.parse()?)?)
}

fn render_inputs(p: &Project, rate: Time, duration: Time, sound: bool) -> Result<Project> {
  let mut sequence = p.sequence(&id("film"))?.clone();
  sequence.frame_duration = rate;
  sequence.shots.truncate(1);
  if !sound {
    sequence.audio.clear()
  }
  let mut shot = p.shot(&id("s-red"))?.clone();
  shot.duration = duration;
  Ok(p.edit(&[
    Edit::Replace {
      id: id("s-red"),
      object: shot.into(),
    },
    Edit::Replace {
      id: id("film"),
      object: Object::Sequence(sequence),
    },
  ])?)
}

#[test]
fn the_movie_and_reimported_video_end_at_the_exact_cut() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let p = cut(dir.path())?;
  let root = MediaRoot::new(dir.path())?;
  let ntsc = Time::new(1001, 30000)?;
  for (index, (step, duration, sound)) in [
    (ntsc, ntsc.times(120)?, false),
    (
      Time::new(1001, 24000)?,
      Time::new(1001, 24000)?.times(29)?,
      false,
    ),
    (Time::new(1, 30)?, Time::new(48001, 48000)?, true),
    (ntsc, ntsc.times(51)?, true),
    (
      Time::new(1001, 60000)?,
      Time::new(1001, 60000)?.times(79)?,
      true,
    ),
    (Time::new(1, 24)?, Time::millis(1001), false),
    (Time::new(1, 25)?, Time::millis(1003), true),
  ]
  .into_iter()
  .enumerate()
  {
    let project = render_inputs(&p, step, duration, sound)?;
    let file = format!("cut-{index}.mp4");
    let path = dir.path().join(&file);
    let out = export(root.clone(), &project, &id("film"), &path, false)?;
    assert_eq!(out.duration, duration);
    let encoded = stream_time(&path, "v:0")?;
    let MediaKind::Video {
      duration: loaded,
      has_audio,
      ..
    } = root.inspect(&file)?
    else {
      panic!("missing video")
    };
    assert_eq!(has_audio, sound);
    assert_eq!(encoded, duration, "video in case {index}");
    assert_eq!(loaded, duration, "movie in case {index}");
    if sound {
      let audio = stream_time(&path, "a:0")?;
      let sample_count = duration.units_ceil(48000)?;
      assert_eq!(out.samples, sample_count);
      let delta = (audio.as_seconds() - duration.as_seconds()).abs() * 48000.;
      assert!(
        delta <= 1.0001,
        "audio in case {index} ended at {audio}, {delta} samples off"
      );
    }
    let last = step.times(out.frames - 1)?;
    let end = duration.boundary_since(last)?;
    let mut shot = p.shot(&id("s-red"))?.clone();
    shot.source = id("last");
    shot.duration = end;
    let mut seq = project.sequence(&id("film"))?.clone();
    seq.audio.clear();
    let movie = p.edit(&[
      Edit::Create {
        id: id("return"),
        name: "Export".into(),
        object: Object::Media(root.import(&file, false)?),
      },
      Edit::Create {
        id: id("last"),
        name: "Last frame".into(),
        object: Object::Clip(Clip {
          source: id("return"),
          span: Span {
            start: last,
            duration: end,
          },
          description: String::new(),
          image_quality: None,
          moments: vec![],
          suggested_camera: None,
        }),
      },
      Edit::Replace {
        id: id("s-red"),
        object: shot.into(),
      },
      Edit::Replace {
        id: id("film"),
        object: Object::Sequence(seq),
      },
    ])?;
    let tail = dir.path().join(format!("tail-{index}.mp4"));
    let repeat = export(root.clone(), &movie, &id("film"), &tail, false)?;
    assert_eq!(repeat.frames, 1);
    assert_eq!(stream_time(&tail, "v:0")?, end, "tail in case {index}");
  }
  Ok(())
}
