//! Compare real Core Video planes with the system RGB conversion. The
//! moving chart exercises sharp edges as well as flat, saturated fields.
use super::*;
use review_core::{Camera, Content, Picture, Sample};
use review_render::{Pixels, Renderer};
use std::process::Command;

fn chart(dir: &Path, codec: &str, matrix: &str, range: &str) -> Result<std::path::PathBuf> {
  let path = dir.join(format!("chart-{codec}-{matrix}-{range}.mp4"));
  let mut ff = Command::new("ffmpeg");
  ff.args([
    "-nostdin",
    "-v",
    "error",
    "-f",
    "lavfi",
    "-i",
    "testsrc2=size=640x360:rate=12:duration=1",
    "-vf",
    &format!("scale=in_range=tv:out_range={range}:in_color_matrix=bt601:out_color_matrix={matrix}"),
    "-c:v",
    codec,
    "-pix_fmt",
    "yuv420p",
    "-preset",
    "ultrafast",
    "-crf",
    "12",
    "-threads",
    "2",
    "-g",
    "6",
    "-color_primaries",
    "bt709",
    "-color_trc",
    "bt709",
    "-color_range",
    range,
  ]);
  if matrix != "unknown" {
    ff.args([
      "-colorspace",
      if matrix == "bt709" {
        "bt709"
      } else {
        "smpte170m"
      },
    ]);
  }
  if codec == "libx265" {
    ff.args([
      "-tag:v",
      "hvc1",
      "-x265-params",
      "log-level=error:pools=none:frame-threads=1",
    ]);
  }
  ensure!(ff.arg(&path).status()?.success(), "create test video");
  Ok(path)
}

fn image(reader: &mut Video, r: &mut Renderer, at: Time, target: Size) -> Result<Pixels> {
  let MediaKind::Video { size, .. } = reader.kind()? else {
    anyhow::bail!("missing video")
  };
  let pic = Picture {
    shot: "chart".parse().unwrap(),
    target: None,
    size,
    at,
    camera: Camera::default(),
    post: vec![],
    content: Content::Media {
      input: Sample {
        media: "input".parse().unwrap(),
        clip: None,
        at,
      },
      size,
    },
  };
  let frame = r.render(&pic, target, &mut |gpu, s| reader.frame(gpu, s.at))?;
  r.capture(&frame)
}

fn compare(actual: &Pixels, reference: &Pixels) -> [f64; 3] {
  let mut diff = Vec::with_capacity(actual.rgba.len());
  assert_eq!(actual.size, reference.size);
  assert_eq!(actual.rgba.len(), reference.rgba.len());
  let (actual, []) = actual.rgba.as_chunks::<4>() else {
    panic!("invalid RGBA image")
  };
  let (reference, []) = reference.rgba.as_chunks::<4>() else {
    panic!("invalid reference image")
  };
  for (a, b) in actual.iter().zip(reference) {
    assert_eq!(a[3], b[3]);
    for c in 0..3 {
      diff.push(a[c].abs_diff(b[c]));
    }
  }
  let avg = diff.iter().map(|&d| d as u64).sum::<u64>() as f64 / diff.len() as f64;
  diff.sort_unstable();
  [
    avg,
    f64::from(diff[diff.len() * 99 / 100]),
    f64::from(*diff.last().unwrap()),
  ]
}

fn exercise(path: &Path, renderer: &mut Renderer) -> Result<()> {
  let mut native = Video::open(path)?;
  let mut rgb = Video::open(path)?;
  rgb.info.matrix = 0;
  ensure!(
    native.info.matrix != 0,
    "failed to recognize the reference recording"
  );
  for index in [0, 9, 3] {
    let at = Time::new(index, 12)?;
    let target = if index == 3 {
      Size {
        width: 384,
        height: 216,
      }
    } else {
      Size {
        width: 640,
        height: 360,
      }
    };
    let actual = image(&mut native, renderer, at, target)?;
    let reference = image(&mut rgb, renderer, at, target)?;
    assert_eq!(native.selected_time(), Some(at));
    assert_eq!(native.selected_time(), rgb.selected_time());
    assert_ne!(native.info.matrix, 0, "unexpected decoder fallback");
    ensure!(
      native.retained_bytes() < rgb.retained_bytes(),
      "lost two-plane sample"
    );
    let [avg, p99, max] = compare(&actual, &reference);
    eprintln!("frame {index} • mean {avg:.3}, p99 {p99:.0}, max {max:.0}");
    ensure!(avg < 0.8 && p99 <= 3. && max <= 6., "video colors diverged");
  }
  Ok(())
}

#[test]
fn sample_complete_and_restricted_ranges_at_native_and_preview_resolution() -> Result<()> {
  let directory = tempfile::tempdir()?;
  let mut renderer = Renderer::new()?;
  for (codec, matrix, range) in [
    ("libx264", "bt709", "tv"),
    ("libx264", "bt601", "tv"),
    ("libx264", "bt709", "pc"),
    ("libx265", "bt709", "tv"),
  ] {
    eprintln!("{codec} {matrix} {range}");
    let path = chart(directory.path(), codec, matrix, range)?;
    exercise(&path, &mut renderer)?;
  }
  Ok(())
}

fn encode_planes(
  path: &Path,
  matrix: &str,
  range: &str,
  location: &str,
  data: &[u8],
) -> Result<()> {
  use std::io::Write;
  use std::process::Stdio;
  assert_eq!(data.len(), 320 * 160 * 3 / 2);
  let mut ff = Command::new("ffmpeg")
    .args([
      "-nostdin",
      "-v",
      "error",
      "-f",
      "rawvideo",
      "-pixel_format",
      "yuv420p",
      "-video_size",
      "320x160",
      "-framerate",
      "1",
      "-color_primaries",
      "bt709",
      "-color_trc",
      "bt709",
      "-colorspace",
      matrix,
      "-color_range",
      range,
      "-i",
      "pipe:0",
      "-c:v",
      "libx264",
      "-threads",
      "2",
      "-crf",
      "2",
      "-preset",
      "ultrafast",
      "-color_range",
      range,
      "-colorspace",
      matrix,
      "-color_primaries",
      "bt709",
      "-color_trc",
      "bt709",
      "-chroma_sample_location",
      location,
      "-frames:v",
      "1",
    ])
    .arg(path)
    .stdin(Stdio::piped())
    .spawn()?;
  let mut input = ff.stdin.take().unwrap();

  let result = input.write_all(data);
  drop(input);
  ensure!(ff.wait()?.success(), "could not encode YUV chart");
  result?;
  Ok(())
}

fn bars(dir: &Path, matrix: &str, range: &str) -> Result<std::path::PathBuf> {
  // Uniform digital Y, Cb, Cr codes for black, white, red, green and blue.
  // The input bytes avoid a prior RGB conversion in the chart generator.
  let fields = match (matrix, range) {
    ("smpte170m", "tv") => [
      [16, 128, 128],
      [235, 128, 128],
      [81, 90, 240],
      [145, 54, 34],
      [41, 240, 110],
    ],
    ("bt709", "tv") => [
      [16, 128, 128],
      [235, 128, 128],
      [63, 102, 240],
      [173, 42, 26],
      [32, 240, 118],
    ],
    ("bt709", "pc") => [
      [0, 128, 128],
      [255, 128, 128],
      [54, 99, 255],
      [182, 30, 12],
      [18, 255, 116],
    ],
    _ => unreachable!(),
  };
  let path = dir.join(format!("fields-{matrix}-{range}.mp4"));
  let mut data = Vec::new();
  for (i, k) in [1, 2, 2].into_iter().enumerate() {
    let row: Vec<u8> = fields
      .iter()
      .flat_map(|b| std::iter::repeat_n(b[i], 64 / k))
      .collect();
    data.extend(row.repeat(160 / k));
  }
  encode_planes(&path, matrix, range, "left", &data)?;
  Ok(path)
}

#[test]
fn decode_known_patch_codes_in_both_sdr_matrices() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let mut r = Renderer::new()?;
  for (matrix, range) in [("bt709", "tv"), ("bt709", "pc"), ("smpte170m", "tv")] {
    let path = bars(dir.path(), matrix, range)?;
    let mut source = Video::open(&path)?;
    let pixels = image(
      &mut source,
      &mut r,
      Time::ZERO,
      Size {
        width: 320,
        height: 160,
      },
    )?;
    assert_eq!(
      source.info.matrix,
      if matrix == "bt709" { 709 } else { 601 }
    );
    assert_eq!(
      source.info.pixel_format == crate::surface::NV12,
      range == "pc"
    );
    let reference = [
      [0, 0, 0],
      [255, 255, 255],
      [255, 0, 0],
      [0, 255, 0],
      [0, 0, 255],
    ];
    for (i, expected) in reference.into_iter().enumerate() {
      let rgb = pixels.pixel(i as u32 * 64 + 32, 80);
      assert_eq!(rgb[3], 255);
      assert!(
        rgb.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 4),
        "{matrix} {range} patch {i} {rgb:?}"
      );
    }
  }
  Ok(())
}

#[test]
fn a_spatial_video_texture_keeps_its_colors_after_perspective_projection() -> Result<()> {
  use review_core::{Geometry, Lighting, Material, Plane, Projection, Transform};
  let dir = tempfile::tempdir()?;
  let mut r = Renderer::new()?;
  let mut source = Video::open(&bars(dir.path(), "bt709", "tv")?)?;
  let size = Size {
    width: 320,
    height: 160,
  };
  let at = Time::ZERO;
  let surface = Content::Media {
    input: Sample {
      media: "screen".parse().unwrap(),
      clip: None,
      at,
    },
    size,
  };
  let panel = Geometry::Panel;
  let layer = Plane {
    blend: Default::default(),
    blend_space: Default::default(),
    layer: "surface".parse().unwrap(),
    mesh: None,
    opacity: 1.,
    transform: Transform {
      width: 280.,
      height: 136.,
      yaw: 14.,
      ..Default::default()
    },
    content: Content::Geometry {
      asset: "panel".parse().unwrap(),
      bounds: panel.bounds(),
      geometry: panel.into(),
      material: Material {
        albedo: [1.; 3],
        unlit: true,
        ..Default::default()
      },
      texture: Some(Box::new(surface)),
    },
  };
  let pic = Picture {
    shot: "take".parse().unwrap(),
    at,
    target: None,
    size,
    post: vec![],
    camera: Camera {
      projection: Projection::Perspective { distance: 600. },
      ..Default::default()
    },
    content: Content::Scene {
      lighting: Some(Lighting {
        use_parent: false,
        ambient: [1.; 3],
        lights: vec![],
      }),
      scene: "studio".parse().unwrap(),
      size,
      at,
      links: vec![],
      layers: vec![layer],
    },
  };
  let frame = r.render(&pic, size, &mut |gpu, s| source.frame(gpu, s.at))?;
  let pixels = r.capture(&frame)?;
  assert_eq!(source.info.matrix, 709);
  for (x, expected) in [(160, [255, 0, 0]), (215, [0, 255, 0]), (270, [0, 0, 255])] {
    let value = pixels.pixel(x, 80);
    assert_eq!(value[3], 255);
    assert!(
      value.iter().zip(expected).all(|(a, b)| a.abs_diff(b) < 5),
      "texture at {x}: {value:?}"
    );
  }
  Ok(())
}

fn video_file(path: &Path, input: &str, options: &[&str]) -> Result<()> {
  let status = Command::new("ffmpeg")
    .args([
      "-nostdin", "-v", "error", "-f", "lavfi", "-i", input, "-threads", "2",
    ])
    .args(options)
    .arg(path)
    .status()?;
  ensure!(status.success(), "generate test input");
  Ok(())
}

#[test]
#[cfg(windows)]
fn skip_packing_late_pictures_without_losing_their_neighbors_or_lookahead() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let path = dir.path().join("late.mp4");
  video_file(
    &path,
    "testsrc2=size=320x180:rate=30:duration=1",
    &[
      "-vf",
      "select='not(eq(n,8)+eq(n,9))'",
      "-fps_mode",
      "vfr",
      "-c:v",
      "libx264",
      "-bf",
      "2",
    ],
  )?;
  let at = |i| Time::new(i, 30).unwrap();
  let size = Size {
    width: 320,
    height: 180,
  };
  let mut r = Renderer::new()?;
  let mut v = Video::open(&path)?;
  assert_eq!(v.info.matrix, 0);
  v.prime(at(0))?;
  assert_eq!(v.frame_times().unwrap().next, Some(at(1)));
  let mut stats = Some(ReaderCost::default());
  v.measured_frame(r.gpu(), at(5), &mut stats)?;
  assert_eq!(stats.unwrap().decoded, 5);
  let earlier = v.frame_times_at(at(3)).unwrap();
  assert_eq!((earlier.previous, earlier.next), (Some(at(2)), Some(at(4))));
  v.measured_frame(r.gpu(), at(9), &mut stats)?;
  let info = v.frame_times().unwrap();
  assert_eq!(
    (info.current, info.previous, info.next),
    (at(7), Some(at(6)), Some(at(10)))
  );
  assert_eq!(stats.unwrap().decoded, 8);
  assert_eq!(v.next_sample_time()?, Some(at(10)));
  for slot in [9, 10, 19, 4] {
    let mut fresh = Video::open(&path)?;
    let actual = image(&mut v, &mut r, at(slot), size)?;
    let expected = image(&mut fresh, &mut r, at(slot), size)?;
    assert_eq!(v.selected_time(), fresh.selected_time());
    assert!(actual.rgba == expected.rgba, "different picture at {slot}");
  }
  Ok(())
}

#[test]
fn keep_alpha_and_unsupported_color_descriptions_on_the_system_path() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let mut r = Renderer::new()?;
  let native = Size {
    width: 160,
    height: 80,
  };
  let alpha = dir.path().join("alpha.mov");
  video_file(
    &alpha,
    "color=c=red@0.5:size=160x80:rate=2:duration=1,format=yuva444p10le",
    &[
      "-c:v",
      "prores_ks",
      "-profile:v",
      "4",
      "-pix_fmt",
      "yuva444p10le",
    ],
  )?;
  let mut input = Video::open(&alpha)?;
  assert_eq!(input.info.matrix, 0);
  let frame = image(&mut input, &mut r, Time::ZERO, native)?;
  let color = frame.pixel(80, 40);
  assert!((120..=136).contains(&color[3]), "alpha lost {color:?}");
  let chart = "testsrc2=size=160x80:rate=2:duration=1";
  let untagged = dir.path().join("untagged.mp4");
  video_file(
    &untagged,
    chart,
    &["-c:v", "libx264", "-pix_fmt", "yuv420p"],
  )?;
  let mut untagged = Video::open(&untagged)?;
  assert_eq!(untagged.info.matrix, 0);
  image(&mut untagged, &mut r, Time::ZERO, native)?;
  for (name, fmt, matrix, trc) in [
    ("ten", "yuv420p10le", "bt709", "bt709"),
    ("wide", "yuv420p", "bt2020nc", "bt709"),
    ("hdr", "yuv420p10le", "bt2020nc", "smpte2084"),
  ] {
    let path = dir.path().join(format!("{name}.mp4"));
    video_file(
      &path,
      chart,
      &[
        "-c:v",
        "libx265",
        "-x265-params",
        "log-level=error:pools=none:frame-threads=1",
        "-tag:v",
        "hvc1",
        "-pix_fmt",
        fmt,
        "-colorspace",
        matrix,
        "-color_trc",
        trc,
      ],
    )?;
    let mut video = Video::open(&path)?;
    assert_eq!(
      video.info.matrix, 0,
      "{name} needs a different transfer or format"
    );
    image(&mut video, &mut r, Time::ZERO, native)?;
  }
  Ok(())
}

#[test]
fn preserve_rotated_frames_and_long_holds_when_seeking_in_either_direction() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let original = dir.path().join("variable.mp4");
  let file = dir.path().join("upright.mp4");
  video_file(
    &original,
    "testsrc2=size=320x180:rate=25:duration=3",
    &[
      "-vf",
      "select='eq(n,0)+eq(n,4)+eq(n,36)+eq(n,37)+eq(n,50)+eq(n,70)'",
      "-fps_mode",
      "vfr",
      "-c:v",
      "libx264",
      "-g",
      "60",
      "-bf",
      "2",
      "-pix_fmt",
      "yuv420p",
      "-colorspace",
      "bt709",
      "-color_trc",
      "bt709",
    ],
  )?;
  let ok = Command::new("ffmpeg")
    .args([
      "-nostdin",
      "-v",
      "error",
      "-display_rotation:v:0",
      "90",
      "-i",
    ])
    .arg(original)
    .args(["-c", "copy"])
    .arg(&file)
    .status()?;
  ensure!(ok.success(), "rotate source with a display matrix");
  let mut normal = Video::open(&file)?;
  let mut rgb = Video::open(&file)?;
  rgb.info.matrix = 0;
  let mut r = Renderer::new()?;
  let target = Size {
    width: 180,
    height: 320,
  };
  assert_eq!(normal.info.width, target.width);
  assert_eq!(normal.info.height, target.height);
  for (ms, pts) in [
    (1439, 160),
    (1440, 1440),
    (1480, 1480),
    (1200, 160),
    (0, 0),
    (2800, 2800),
  ] {
    let at = Time::millis(ms);
    let actual = image(&mut normal, &mut r, at, target)?;
    let reference = image(&mut rgb, &mut r, at, target)?;
    assert_eq!(normal.info.matrix, 709);
    assert_eq!(normal.selected_time(), Some(Time::millis(pts)));
    assert_eq!(normal.selected_time(), rgb.selected_time());
    let [avg, p99, high] = compare(&actual, &reference);
    eprintln!("rotation {ms}: mean {avg:.3}, p99 {p99}, max {high}");
    ensure!(
      avg < 0.8 && p99 <= 3. && high <= 6.,
      "rotated sample changed at {ms} ms"
    );
  }
  Ok(())
}

#[test]
fn chroma_impulses_match_system_interpolation_on_both_axes() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let mut data = vec![126; 320 * 160];
  data.extend(vec![128; 160 * 80]);
  for y in 0..80 {
    for x in 0..160 {
      data.push(if x == 24 || y == 24 { 176 } else { 80 })
    }
  }
  let mut r = Renderer::new()?;
  for location in ["left", "center"] {
    let path = dir.path().join(format!("{location}.mp4"));
    encode_planes(&path, "bt709", "tv", location, &data)?;
    let mut reference = Video::open(&path)?;
    reference.info.matrix = 0;
    let mut source = Video::open(&path)?;
    let size = Size {
      width: 320,
      height: 160,
    };
    let a = image(&mut reference, &mut r, Time::ZERO, size)?;
    let b = image(&mut source, &mut r, Time::ZERO, size)?;
    assert_eq!(source.info.matrix, 709);
    for (i, expected) in [42, 128, 214, 128, 42].into_iter().enumerate() {
      for (x, y) in [(46 + i as u32, 12), (12, 46 + i as u32)] {
        assert!(b.pixel(x, y)[0].abs_diff(expected) <= 3);
        assert!(b.pixel(x, y)[0].abs_diff(a.pixel(x, y)[0]) <= 3);
      }
    }
  }
  Ok(())
}

#[test]
fn retry_a_rejected_plane_on_the_same_sample_and_keep_the_cursor_usable() -> Result<()> {
  let directory = tempfile::tempdir()?;
  let path = chart(directory.path(), "libx264", "bt709", "tv")?;
  let mut renderer = Renderer::new()?;
  let mut video = Video::open(&path)?;
  let mut rgb = Video::open(&path)?;
  rgb.info.matrix = 0;
  let target = Size {
    width: 384,
    height: 216,
  };
  assert_eq!(video.info.matrix, 709);
  assert!(
    video
      .frame(renderer.gpu(), video.info.duration.time()?)
      .is_err()
  );
  assert_eq!(video.info.matrix, 709);
  let _ = image(&mut video, &mut renderer, Time::new(1, 24)?, target)?;
  assert!(video.next.is_some());

  // Simulate a rejected import while two samples are already retained.
  video.info.matrix = 123;
  for tick in [5, 7, 4] {
    let at = Time::new(tick, 24)?;
    let actual = image(&mut video, &mut renderer, at, target)?;
    let expected = image(&mut rgb, &mut renderer, at, target)?;
    assert_eq!(video.info.matrix, 0);
    assert_eq!(video.selected_time(), Some(Time::new(tick / 2, 12)?));
    assert!(actual.rgba == expected.rgba);
  }
  Ok(())
}

#[test]
fn distinguish_holds_and_decode_retries_without_affecting_the_selected_sample() -> Result<()> {
  let directory = tempfile::tempdir()?;
  let path = chart(directory.path(), "libx264", "bt709", "tv")?;
  let renderer = Renderer::new()?;
  let mut video = Video::open(&path)?;
  let mut stats = Some(ReaderCost::default());
  let at = Time::new(1, 24)?;
  video.measured_frame(renderer.gpu(), at, &mut stats)?;
  let first = stats.unwrap();
  assert_eq!(first.seeks, 1);
  assert_eq!(first.decoded, 2);
  assert_eq!(first.fallbacks, 0);
  assert_eq!(video.selected_time(), Some(Time::ZERO));
  video.measured_frame(renderer.gpu(), at, &mut stats)?;
  video.measured_frame(renderer.gpu(), Time::new(1, 12)?, &mut stats)?;
  let held = stats.unwrap();
  assert_eq!(
    (held.decoded, held.seeks, held.read_us, held.seek_us),
    (first.decoded, first.seeks, first.read_us, first.seek_us)
  );
  assert_eq!(video.selected_time(), Some(Time::new(1, 12)?));
  video.info.matrix = 123;
  video.measured_frame(renderer.gpu(), Time::new(1, 12)?, &mut stats)?;
  let fallback = stats.unwrap();
  assert_eq!(fallback.seeks, 2);
  assert_eq!(fallback.fallbacks, 1);
  assert!(fallback.decoded > first.decoded);
  assert_eq!(video.selected_time(), Some(Time::new(1, 12)?));
  Ok(())
}
