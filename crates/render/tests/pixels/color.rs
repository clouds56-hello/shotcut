use super::*;

fn input(name: &str) -> Sample {
  Sample {
    media: id(name),
    clip: None,
    at: Time::ZERO,
  }
}
fn correction(g: Grade<Sample>) -> ResolvedEffect {
  Effect::Grade {
    id: id("snow"),
    grade: Box::new(g),
  }
}
fn use_table(space: TableSpace, amount: f64) -> Grade<Sample> {
  Grade {
    lut: Some(Lookup {
      space,
      amount,
      source: input("cube"),
    }),
    ..Default::default()
  }
}
fn info(edge: u32) -> CubeInfo {
  CubeInfo {
    edge,
    min: [0.; 3],
    max: [1.; 3],
  }
}

fn lattice(edge: u32, f: impl Fn(f32, f32, f32) -> [f32; 4]) -> Vec<[f32; 4]> {
  (0..edge.pow(3))
    .map(|i| {
      let x = |n: u32| (n % edge) as f32 / (edge - 1) as f32;
      f(x(i), x(i / edge), x(i / (edge * edge)))
    })
    .collect()
}
fn picture(post: Vec<ResolvedEffect>) -> Picture {
  let content = image("film");
  Picture {
    size: content.size(),
    content,
    post,
    ..room()
  }
}

fn read(
  renderer: &mut Renderer,
  rgba: [u8; 4],
  cube: CubeInfo,
  values: &[[f32; 4]],
  grade: Grade<Sample>,
) -> Result<Pixels> {
  let p = picture(vec![correction(grade)]);
  let rendered = renderer.render(&p, p.size, &mut |gpu, s| {
    if s.media == id("cube") {
      gpu.upload_cube(cube, values)
    } else {
      gpu.upload(p.size, &rgba.repeat(32))
    }
  })?;
  renderer.capture(&rendered)
}

#[test]
fn trilinear_lookup_samples_rgb_axes_at_texel_centers_and_honors_the_domain() -> Result<()> {
  let mut renderer = Renderer::new()?;
  // Multilinear polynomials interpolate exactly. A lookup in the wrong
  // space or on the wrong pair of neighboring voxels changes these values.
  let table = lattice(3, |r, g, b| [g * b, r * b, r * g * b, 1.]);
  let mut cube = info(3);
  cube.min = [-0.25, 0.2, 0.];
  cube.max = [0.75, 0.8, 1.];
  let grade = use_table(TableSpace::Srgb, 1.);
  for [r, g, b, a] in [
    [0, 0, 0, 255],
    [255, 255, 255, 255],
    [84, 127, 189, 121],
    [179, 180, 32, 22],
    [6, 81, 92, 206],
  ] {
    let output = read(&mut renderer, [r, g, b, a], cube, &table, grade.clone())?;
    let [x, y, z] = [r, g, b].map(|v| f32::from(v) / 255.);
    let (x, y) = ((x + 0.25).clamp(0., 1.), ((y - 0.2) / 0.6).clamp(0., 1.));
    let u = |v: f32| (255. * v).round() as u8;
    near(output.pixel(4, 2), [u(y * z), u(x * z), u(x * y * z), a]);
  }
  Ok(())
}

#[test]
fn filters_preserve_coverage_and_grain_follows_the_local_clock() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let gray = [160u8, 160, 160, 141].repeat(32);
  let mut draw = |grade: Grade<Sample>, at: Time, data: &[u8]| -> Result<Pixels> {
    let mut p = picture(vec![correction(grade)]);
    p.at = at;
    let rendered = renderer.render(&p, p.size, &mut |gpu, _| gpu.upload(p.size, data))?;
    renderer.capture(&rendered)
  };
  let vignette = Grade {
    vignette: 1.,
    ..Default::default()
  };
  let edges = draw(vignette.clone(), Time::ZERO, &gray)?;
  near(edges.pixel(4, 2), [160, 160, 160, 141]);
  assert!(edges.pixel(0, 0)[0] < 135);
  assert_eq!(edges.pixel(0, 0), edges.pixel(7, 3));
  let off = draw(
    Grade {
      amount: 0.,
      ..vignette
    },
    Time::ZERO,
    &gray,
  )?;
  near(off.pixel(0, 0), [160, 160, 160, 141]);
  let grain = Grade {
    grain: 1.,
    ..Default::default()
  };
  let one = draw(grain.clone(), Time::ZERO, &gray)?;
  let two = draw(grain.clone(), Time::millis(50), &gray)?;
  let again = draw(grain, Time::ZERO, &gray)?;
  assert!(one.rgba == again.rgba && one.rgba != two.rgba);
  for p in one.rgba.as_chunks::<4>().0 {
    assert!(p[0] == p[1] && p[1] == p[2] && p[3] == 141);
  }
  let mut stepped = gray;
  for (i, pixel) in stepped.as_chunks_mut::<4>().0.iter_mut().enumerate() {
    if i % 8 >= 4 {
      pixel[..3].fill(100);
    }
  }
  let sharpen = Grade {
    sharpen: 0.7,
    ..Default::default()
  };
  let sharp = draw(sharpen.clone(), Time::ZERO, &stepped)?;
  assert!(sharp.pixel(3, 1)[0] > 160 && sharp.pixel(4, 1)[0] < 100);
  for (i, pixel) in stepped.as_chunks_mut::<4>().0.iter_mut().enumerate() {
    if i % 8 >= 4 {
      pixel.copy_from_slice(&[255, 0, 255, 0]);
    }
  }
  let hidden = draw(sharpen, Time::ZERO, &stepped)?;
  near(hidden.pixel(3, 1), [160, 160, 160, 141]);
  near(hidden.pixel(4, 1), [0, 0, 0, 0]);
  Ok(())
}

#[test]
fn grade_unassociated_color_then_mix_back_in_linear_light() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let data = lattice(2, |r, _, _| [r * 0.5, 0.5, 0.25, 1.]);
  for (space, expected) in [
    (TableSpace::Srgb, [128, 128, 64, 55]),
    (TableSpace::Linear, [188, 188, 137, 55]),
  ] {
    let pixels = read(
      &mut renderer,
      [255, 0, 0, 55],
      info(2),
      &data,
      use_table(space, 1.),
    )?;
    near(pixels.pixel(0, 0), expected);
  }
  let mut grade = use_table(TableSpace::Linear, 0.5);
  grade.amount = 0.5;
  let quarter = read(&mut renderer, [0, 0, 0, 128], info(2), &data, grade.clone())?;
  near(quarter.pixel(3, 2), [0, 99, 71, 128]);
  let transparent = read(&mut renderer, [0, 255, 255, 0], info(2), &data, grade)?;
  near(transparent.pixel(0, 1), [0, 0, 0, 0]);
  let grade = Grade {
    exposure: -1.,
    slope: [0.5, 1., 1.],
    offset: [0., 0.25, 0.5],
    power: [1., 2., 1.],
    ..Default::default()
  };
  let corrected = read(&mut renderer, [255, 0, 0, 102], info(2), &[], grade)?;
  near(corrected.pixel(0, 0), [137, 71, 188, 102]);
  Ok(())
}

#[test]
fn a_chart_and_a_grade_use_the_same_rgb_table_and_skip_bypassed_inputs() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let content = Content::Chart {
    space: TableSpace::Srgb,
    input: input("cube"),
  };
  let size = content.size();
  let chart = Picture {
    content,
    size,
    ..room()
  };
  let mut seen = 0;
  let mut lookup = |gpu: &Gpu, s: &Sample| {
    if s.media == id("cube") {
      seen += 1;
      gpu.upload_cube(info(2), &lattice(2, |r, g, b| [b, r, g, 1.]))
    } else {
      colors(gpu, s)
    }
  };
  let rendered = renderer.render(&chart, chart.size, &mut lookup)?;
  let pixels = renderer.capture(&rendered)?;
  for y in [3, 40, 158, 350, 470] {
    for x in [5, 60, 114, 199, 309, 407] {
      let pixel = pixels.pixel(x, y);
      near(
        pixels.pixel(x + 480, y),
        [pixel[2], pixel[0], pixel[1], 255],
      );
    }
  }
  let p = picture(vec![correction(use_table(TableSpace::Srgb, 0.))]);
  let skipped = renderer.render(&p, p.size, &mut lookup)?;
  assert_eq!(skipped.passes, 1);
  near(renderer.capture(&skipped)?.pixel(2, 1), [80, 160, 240, 255]);
  let p = picture(vec![correction(use_table(TableSpace::Srgb, 1.)); 2]);
  let applied = renderer.render(&p, p.size, &mut lookup)?;
  near(renderer.capture(&applied)?.pixel(2, 1), [160, 240, 80, 255]);
  assert_eq!(seen, 2);
  assert!(renderer.render(&p, p.size, &mut colors).is_err());
  Ok(())
}

#[test]
fn scope_readback_counts_each_pixel_once_and_distinguishes_white_from_clipping() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let size = Size {
    width: 343,
    height: 79,
  };
  let mut shot = picture(vec![]);
  shot.size = size;
  shot.content = Content::Media {
    input: input("film"),
    size,
  };
  let n = size.width * size.height;
  let draw = |r: &mut Renderer, p: &Picture, rgba: [u8; 4]| {
    r.render(p, size, &mut |gpu, _| {
      gpu.upload(size, &rgba.repeat(n as usize))
    })
  };
  let red = draw(&mut renderer, &shot, [255, 0, 0, 255])?;
  let report = renderer.measure_color(&red)?;
  assert_eq!(report.samples, n);
  assert_eq!(report.below.pixels, 0);
  assert_eq!(report.above.pixels, 0);
  assert_eq!(report.histogram.red[255], n);
  assert_eq!(report.histogram.luma[54], n);
  let glass = draw(&mut renderer, &shot, [255, 255, 255, 128])?;
  let report = renderer.measure_color(&glass)?;
  assert_eq!(report.transparent, 0);
  assert_eq!(report.histogram.blue[188], n);
  assert_eq!(report.histogram.luma[188], n);

  shot.post = vec![correction(Grade {
    exposure: 2.,
    offset: [0., -0.1, 1.5],
    ..Default::default()
  })];
  let bright = draw(&mut renderer, &shot, [255, 0, 0, 255])?;
  let report = renderer.measure_color(&bright)?;
  assert_eq!(report.below.pixels, n);
  assert_eq!(report.above.pixels, n);
  assert_eq!(report.below.rgb, [0, n, 0]);
  assert_eq!(report.above.rgb, [n, 0, n]);
  assert_eq!(report.histogram.red[255], n);
  assert_eq!(report.histogram.green[0], n);
  assert_eq!(report.histogram.blue[255], n);
  let clear = draw(&mut renderer, &shot, [255, 0, 0, 0])?;
  let report = renderer.measure_color(&clear)?;
  assert_eq!(report.transparent, n);
  assert_eq!(report.histogram.luma[0], n);
  assert_eq!(report.below.pixels, 0);
  assert_eq!(report.above.pixels, 0);
  Ok(())
}

#[test]
fn histogram_tracks_every_code_and_resets_between_submissions() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let size = Size {
    width: 256,
    height: 129,
  };
  let mut shot = picture(vec![]);
  shot.size = size;
  shot.content = Content::Media {
    input: input("film"),
    size,
  };
  let pixels = (0..=255u8)
    .flat_map(|i| [i, i, i, 255])
    .collect::<Vec<_>>()
    .repeat(size.height as usize);
  let frame = renderer.render(&shot, size, &mut |gpu, _| gpu.upload(size, &pixels))?;
  for _ in 0..3 {
    let report = renderer.measure_color(&frame)?;
    for channel in [
      &report.histogram.red,
      &report.histogram.green,
      &report.histogram.blue,
      &report.histogram.luma,
    ] {
      assert!(channel.iter().all(|&n| n == size.height));
    }
  }
  Ok(())
}

#[test]
fn display_controls_respect_the_code_values_alpha_and_grade_amount() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let mut sample = |input, grade| -> Result<[u8; 4]> {
    Ok(
      read(&mut renderer, input, info(2), &[], grade)?
        .pixel(1, 1)
        .try_into()
        .unwrap(),
    )
  };
  let grade = Grade {
    space: GradeSpace::Display,
    shadows: 0.5,
    highlights: -0.5,
    ..Default::default()
  };
  near(&sample([8, 8, 8, 120], grade.clone())?, [36, 36, 36, 120]);
  near(
    &sample([250, 250, 250, 65], grade.clone())?,
    [222, 222, 222, 65],
  );
  near(&sample([255, 255, 255, 0], grade)?, [0, 0, 0, 0]);
  let warm = Grade {
    space: GradeSpace::Display,
    temperature: 1.,
    ..Default::default()
  };
  near(&sample([128, 128, 128, 255], warm)?, [150, 128, 109, 255]);
  let tint = Grade {
    space: GradeSpace::Display,
    tint: 1.,
    ..Default::default()
  };
  near(&sample([128, 128, 128, 255], tint)?, [136, 116, 136, 255]);
  let soft = Grade {
    space: GradeSpace::Display,
    glow: 1.,
    ..Default::default()
  };
  let light = sample([191, 191, 191, 171], soft.clone())?;
  assert!(light[0] > 211 && light[0] < 225 && light[3] == 171);
  near(&sample([30, 30, 30, 255], soft)?, [30, 30, 30, 255]);
  let half = Grade {
    space: GradeSpace::Display,
    amount: 0.5,
    offset: [1.; 3],
    ..Default::default()
  };
  near(&sample([0, 0, 0, 200], half)?, [188, 188, 188, 200]);
  let mut table = use_table(TableSpace::Srgb, 1.);
  table.space = GradeSpace::Display;
  table.exposure = -2.2;
  let swap = lattice(2, |r, g, b| [g, b, r, 1.]);
  let result = read(&mut renderer, [200, 80, 40, 130], info(2), &swap, table)?;
  near(result.pixel(1, 1), [40, 20, 100, 130]);
  Ok(())
}
