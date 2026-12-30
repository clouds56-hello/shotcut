use super::*;
use review_media::LinkState;

// Exchange blue and red. Position a lattice value in an unsampled range
// so candidate selection and cached playback must check the full digest.
fn table(dir: &Path) -> Result<(MediaRoot, Project, Media, String, String)> {
  let root = MediaRoot::new(dir)?;
  let comment = format!("#{}\n", " ".repeat(65534));
  let data = format!(
    "LUT_3D_SIZE 2\n{}0 0 0\n0 0 1\n0 1 0\n0 1 1\n1 0 0\n1 0 1\n1 1 0\n1 1 1\n{}",
    comment.repeat(3),
    comment.repeat(61)
  );
  let other = data.replacen("0 0 1\n", "0 0 0\n", 1);
  fs::write(dir.join("swap.cube"), &data)?;
  let media = root.import("swap.cube", false)?;
  let p = cut(dir)?.edit(&[
    Edit::Create {
      id: id("swap"),
      name: "Swap".into(),
      object: Object::Media(media.clone()),
    },
    Edit::InsertPost {
      id: id("film"),
      index: 0,
      effect: Box::new(Effect::Grade {
        id: id("print"),
        grade: Box::new(Grade {
          lut: Some(Lookup {
            source: id("swap"),
            space: TableSpace::Srgb,
            amount: 1.,
          }),
          ..Default::default()
        }),
      }),
    },
  ])?;
  Ok((root, p, media, data, other))
}

#[test]
fn a_changed_lattice_is_never_a_relink_suggestion_or_a_cache_hit() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path();
  let (root, p, media, data, other) = table(dir)?;
  let identity = media.identity.as_ref().unwrap();
  assert!(identity.sha256.is_some());
  assert_eq!(root.report(&p)?.sources[&id("swap")].state, LinkState::Full);
  let mut engine = Engine::new(root.clone())?;
  let pixel = |engine: &mut Engine| -> Result<[u8; 4]> {
    Ok(
      engine
        .pixels(&p, &id("film"), Time::ZERO)?
        .pixel(123, 87)
        .try_into()?,
    )
  };
  let original = pixel(&mut engine)?;
  assert!(original[0] < 20 && original[2] > 225);
  fs::write(dir.join("swap.cube"), &other)?;
  let changed = root.import("swap.cube", false)?.identity.unwrap();
  assert_eq!(identity.sample_sha256, changed.sample_sha256);
  assert_ne!(identity.sha256, changed.sha256);
  assert!(pixel(&mut engine).is_err());
  assert!(root.verify(&media, "swap.cube", false).is_err());
  fs::write(dir.join("copy.CUBE"), &data)?;
  fs::write(dir.join("wrong.cube"), &other)?;
  let report = root.report(&p)?;
  assert_eq!(report.sources[&id("swap")].state, LinkState::Different);
  assert_eq!(report.matches(identity), ["copy.CUBE"]);
  assert!(
    report
      .available
      .iter()
      .any(|item| item.path == "wrong.cube")
  );
  fs::write(dir.join("swap.cube"), &data)?;
  assert_eq!(original, pixel(&mut engine)?);
  let large = fs::File::create(dir.join("oversize.cube"))?;
  large.set_len(CubeInfo::MAX_BYTES + 1)?;
  assert!(root.import("oversize.cube", false).is_err());
  Ok(())
}

#[test]
fn animated_spatial_filters_and_a_lut_reach_the_movie_on_the_same_clock() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path();
  let (root, p, ..) = table(dir)?;
  let mut grade = p
    .get(&id("film"))?
    .object
    .grade(&id("print"))
    .unwrap()
    .clone();
  grade.glow = 0.35;
  grade.sharpen = 0.45;
  grade.grain = 0.18;
  let adjust = |at, value| Edit::SetGradeValue {
    id: id("film"),
    pass: id("print"),
    property: GradeProperty::Vignette,
    at: Some(at),
    value,
  };
  let p = p.edit(&[
    Edit::SetGrade {
      id: id("film"),
      pass: id("print"),
      grade: Box::new(grade),
    },
    adjust(Time::ZERO, 0.),
    adjust(Time::millis(480), 1.),
    adjust(Time::millis(960), 0.),
  ])?;
  let dest = dir.join("filtered.mp4");
  let mut engine = Engine::new(root.clone())?;
  let seq = id("film");
  let done = export(root, &p, &seq, &dest, false)?;
  assert_eq!(done.frames, 25);
  let movie = Command::new("ffmpeg")
    .args(["-v", "error", "-i"])
    .arg(&dest)
    .args(["-an", "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
    .output()?;
  assert!(movie.status.success());
  let stride = SIZE.width as usize * 4;
  let bytes = stride * SIZE.height as usize;
  assert_eq!(movie.stdout.len(), 25 * bytes);
  // Average short patches to tolerate chroma subsampling and grain compression.
  let patch = |frame: &[u8], x: usize, y: usize, c: usize| {
    let mut sum = 0.;
    for row in y..y + 12 {
      for col in x..x + 12 {
        sum += frame[stride * row + 4 * col + c] as f64;
      }
    }
    sum / 144.
  };
  let mut edge = Vec::new();
  for (i, frame) in movie.stdout.chunks_exact(bytes).enumerate() {
    let expected = engine.pixels(&p, &seq, Time::millis(i as u64 * 40))?;
    for (x, y) in [(4, 4), (154, 84), (300, 160)] {
      for c in 0..3 {
        let delta = (patch(frame, x, y, c) - patch(&expected.rgba, x, y, c)).abs();
        assert!(
          delta < 9.,
          "frame {i}, patch {x},{y}, channel {c}, error {delta}"
        );
      }
    }
    edge.push(patch(frame, 4, 4, 2));
  }
  assert!(edge[0] > edge[12] + 25.);
  Ok(())
}

#[test]
fn a_grade_after_the_cut_reaches_the_encoded_image_exactly_once() -> Result<()> {
  let tmp = tempfile::tempdir()?;
  let dir = tmp.path();
  let (root, p, ..) = table(dir)?;
  let dest = dir.join("color.mp4");
  let seq = id("film");
  let mut engine = Engine::new(root.clone())?;
  let done = export(root, &p, &seq, &dest, false)?;
  assert_eq!((done.frames, done.samples), (25, 48000));
  let movie = Command::new("ffmpeg")
    .args(["-v", "error", "-i"])
    .arg(&dest)
    .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
    .output()?;
  assert!(movie.status.success());
  let bytes = (SIZE.width * SIZE.height * 4) as usize;
  assert_eq!(movie.stdout.len(), 25 * bytes);
  for (i, frame) in movie.stdout.chunks_exact(bytes).enumerate() {
    let time = Time::millis(i as u64 * 40);
    let still = engine.pixels(&p, &seq, time)?;
    let expected = if i < 13 {
      [12, 38, 232, 255]
    } else {
      [54, 211, 12, 255]
    };
    for (&actual, goal) in still.pixel(100, 70).iter().zip(expected) {
      assert!(actual.abs_diff(goal) <= 1, "frame {i} mismatch in preview");
    }
    let n = 4 * (70 * SIZE.width as usize + 100);
    for (&actual, goal) in frame[n..n + 4].iter().zip(expected) {
      assert!(
        actual.abs_diff(goal) <= 5,
        "frame {i} mismatch on export, {actual} vs {goal}"
      );
    }
  }
  let sound = Video::open(&dest)?.audio(0, 48000)?;
  assert!(energy(&sound[22800..25200]) > 0.03);
  Ok(())
}
