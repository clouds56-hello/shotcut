use anyhow::Result;
use review_core::*;
use review_render::*;

fn id(name: &str) -> Id {
  name.parse().unwrap()
}
fn image(name: &str) -> Content {
  Content::Media {
    input: Sample {
      media: id(name),
      clip: None,
      at: Time::ZERO,
    },
    size: Size {
      width: 8,
      height: 4,
    },
  }
}
fn plane(name: &str, x: f64, z: f64, width: f64) -> Plane {
  Plane {
    blend: Default::default(),
    blend_space: Default::default(),
    mesh: None,
    layer: id(name),
    transform: Transform {
      x,
      y: 0.,
      z,
      width,
      height: 4.,
      rotation: 0.,
      ..Default::default()
    },
    opacity: 1.,
    content: image(name),
  }
}
fn room() -> Picture {
  let size = Size {
    width: 16,
    height: 8,
  };
  Picture {
    shot: id("room"),
    target: None,
    at: Time::ZERO,
    size,
    camera: Camera::default(),
    post: vec![],
    content: Content::Scene {
      lighting: None,
      scene: id("stage"),
      links: vec![],
      size,
      at: Time::ZERO,
      layers: vec![plane("red", 0., 0., 8.), plane("blue", 2., 5., 4.)],
    },
  }
}

fn colors(gpu: &Gpu, sample: &Sample) -> Result<Input> {
  let color = match sample.media.as_str() {
    "red" => [255, 0, 0, 255],
    "blue" => [0, 0, 255, 128],
    _ => [80, 160, 240, 255],
  };
  gpu.upload(
    Size {
      width: 8,
      height: 4,
    },
    &color.repeat(32),
  )
}

fn near(actual: &[u8], expected: [u8; 4]) {
  assert!(
    actual
      .iter()
      .zip(expected)
      .all(|(&a, b)| a.abs_diff(b) <= 2),
    "{actual:?} vs {expected:?}"
  );
}

#[cfg(windows)]
#[test]
fn recycling_a_decoder_upload_preserves_prior_frames_and_unaligned_rows() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let upload = |width, pixel: [u8; 4]| {
    renderer.gpu().upload_bgra(
      Size {
        width,
        height: 1024,
      },
      &pixel.repeat(width as usize * 1024),
    )
  };
  let red = upload(1024, [0, 0, 255, 255])?;
  let green = upload(1024, [0, 255, 0, 255])?;
  renderer
    .gpu()
    .device
    .poll(wgpu::PollType::wait_indefinitely())?;
  let blue = upload(1024, [255, 0, 0, 255])?;
  let odd = upload(1025, [0, 128, 255, 255])?;
  let picture = Picture {
    content: image("frame"),
    size: Size {
      width: 8,
      height: 4,
    },
    ..room()
  };
  for (source, expected) in [
    (blue, [0, 0, 255, 255]),
    (odd, [255, 128, 0, 255]),
    (red, [255, 0, 0, 255]),
    (green, [0, 255, 0, 255]),
  ] {
    let frame = renderer.render(&picture, picture.size, &mut |_, _| Ok(source.clone()))?;
    let captured = renderer.capture(&frame)?;
    for p in captured.rgba.as_chunks::<4>().0 {
      near(p, expected);
    }
  }
  Ok(())
}

#[cfg(windows)]
#[test]
fn uploading_both_video_planes_retains_color_range_and_held_frames() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let mut cost = UploadCost::default();
  let mut upload = |width, [y, u, v]: [u8; 3], matrix, full_range| {
    let size = Size {
      width,
      height: 1536,
    };
    let count = (size.width * size.height) as usize;
    let mut data = vec![y; count];
    data.extend([u, v].repeat(count / 4));
    renderer.gpu().upload_video(
      size,
      &data,
      DecoderFormat::Nv12 { matrix, full_range },
      Some(&mut cost),
    )
  };
  let red = upload(2048, [63, 102, 240], VideoMatrix::Bt709, false)?;
  renderer
    .gpu()
    .device
    .poll(wgpu::PollType::wait_indefinitely())?;
  let blue = upload(2048, [29, 255, 107], VideoMatrix::Bt601, true)?;
  let green = upload(2050, [173, 42, 26], VideoMatrix::Bt709, false)?;
  assert_eq!(cost.staged, 2);
  assert_eq!(cost.reused, 1);
  assert_eq!(cost.direct, 1);
  let picture = Picture {
    content: image("frame"),
    size: Size {
      width: 8,
      height: 4,
    },
    ..room()
  };
  for (source, expected) in [
    (green, [0, 255, 0, 255]),
    (blue, [0, 0, 255, 255]),
    (red, [255, 0, 0, 255]),
  ] {
    assert!(source.is_planar());
    let frame = renderer.render(&picture, picture.size, &mut |_, _| Ok(source.clone()))?;
    for p in renderer.capture(&frame)?.rgba.as_chunks::<4>().0 {
      near(p, expected);
    }
  }
  Ok(())
}

#[test]
fn display_blending_converts_straight_color_at_each_boundary() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let mut capture = |p: &Picture| -> Result<Pixels> {
    let output = renderer.render(p, p.size, &mut colors)?;
    renderer.capture(&output)
  };
  let mut p = room();
  let Content::Scene { layers, .. } = &mut p.content else {
    unreachable!()
  };
  layers[1].blend_space = BlendSpace::Srgb;
  let over = capture(&p)?;
  near(over.pixel(9, 4), [127, 0, 128, 255]);
  near(over.pixel(6, 4), [255, 0, 0, 255]);
  near(over.pixel(0, 0), [0; 4]);
  let Content::Scene { layers, .. } = &mut p.content else {
    unreachable!()
  };
  layers[0].blend_space = BlendSpace::Srgb;
  layers[0].opacity = 0.5;
  layers[1].blend = BlendMode::Screen;
  near(capture(&p)?.pixel(9, 4), [170, 0, 170, 192]);
  let Content::Scene { layers, .. } = &mut p.content else {
    unreachable!()
  };
  layers[0].opacity = 1.;
  let mut half = plane("red", 2., 8., 4.);
  half.opacity = 0.5;
  layers.push(half);
  // The last layer uses linear light, leaving half the linear value
  // of the display-encoded blue channel underneath it.
  near(capture(&p)?.pixel(9, 4), [255, 0, 92, 255]);
  let mut panel = plane("blue", 2., 0., 4.);
  panel.blend_space = BlendSpace::Srgb;
  p.post = vec![Effect::Overlay {
    layer: Box::new(panel),
  }];
  near(capture(&p)?.pixel(9, 4), [127, 0, 174, 255]);
  Ok(())
}

#[test]
fn erase_reads_only_mask_alpha_and_stays_inside_a_filmed_picture() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let mut capture = |p: &Picture| -> Result<Pixels> {
    let output = renderer.render(p, p.size, &mut colors)?;
    renderer.capture(&output)
  };
  let mut matte = room();
  let Content::Scene { layers, .. } = &mut matte.content else {
    unreachable!()
  };
  layers[1].blend = BlendMode::Erase;
  let cut = capture(&matte)?;
  near(cut.pixel(9, 4), [255, 0, 0, 127]);
  near(cut.pixel(6, 4), [255, 0, 0, 255]);
  near(cut.pixel(0, 0), [0; 4]);
  let Content::Scene { layers, .. } = &mut matte.content else {
    unreachable!()
  };
  let mut second = layers[1].clone();
  second.blend_space = BlendSpace::Srgb;
  second.opacity = 0.5;
  matte.post.push(Effect::Overlay {
    layer: Box::new(second),
  });
  near(capture(&matte)?.pixel(9, 4), [255, 0, 0, 95]);
  let Content::Scene { layers, .. } = &mut matte.content else {
    unreachable!()
  };
  layers[1].content = image("opaque");
  let mut parent = room();
  let Content::Scene { layers, .. } = &mut parent.content else {
    unreachable!()
  };
  layers[0].content = image("background");
  layers[1] = plane("insert", 0., 1., 16.);
  layers[1].transform.height = 8.;
  layers[1].content = Content::Filmed {
    clip: id("window"),
    picture: Box::new(matte),
  };
  let isolated = capture(&parent)?;
  near(isolated.pixel(9, 4), [80, 160, 240, 255]);
  near(isolated.pixel(6, 4), [255, 0, 0, 255]);
  Ok(())
}

#[test]
fn screen_uses_premultiplied_light_and_independent_coverage() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let mut capture = |p: &Picture| -> Result<Pixels> {
    let output = renderer.render(p, p.size, &mut colors)?;
    renderer.capture(&output)
  };
  let mut p = room();
  let Content::Scene { layers, .. } = &mut p.content else {
    unreachable!()
  };
  layers[1].blend = BlendMode::Screen;
  let light = capture(&p)?;
  near(light.pixel(9, 4), [255, 0, 188, 255]);
  near(light.pixel(6, 4), [255, 0, 0, 255]);
  near(light.pixel(0, 0), [0; 4]);
  let Content::Scene { layers, .. } = &mut p.content else {
    unreachable!()
  };
  layers[0].opacity = 0.5;
  let half = capture(&p)?;
  near(half.pixel(9, 4), [213, 0, 213, 192]);
  let Content::Scene { layers, .. } = &mut p.content else {
    unreachable!()
  };
  let top = layers.pop().unwrap();
  p.post.push(Effect::Overlay {
    layer: Box::new(top),
  });
  near(capture(&p)?.pixel(9, 4), [213, 0, 213, 192]);
  // Returning to normal after the screen draw must restore source-over.
  let mut over = plane("red", 2., 0., 4.);
  over.opacity = 0.5;
  p.post.push(Effect::Overlay {
    layer: Box::new(over),
  });
  near(capture(&p)?.pixel(9, 4), [238, 0, 146, 223]);
  Ok(())
}

#[test]
fn composite_on_real_gpu_preserves_linear_light_alpha_camera_and_post_order() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut picture = room();
  let capture = |renderer: &mut Renderer, picture: &Picture| -> Result<Pixels> {
    let output = renderer.render(picture, picture.size, &mut colors)?;
    renderer.capture(&output)
  };
  let base = capture(&mut r, &picture)?;
  near(base.pixel(0, 0), [0, 0, 0, 0]);
  near(base.pixel(6, 4), [255, 0, 0, 255]);
  near(base.pixel(9, 4), [187, 0, 188, 255]);
  picture.camera.projection = Projection::Perspective { distance: 10. };
  let perspective = capture(&mut r, &picture)?;
  near(perspective.pixel(14, 4), [0, 0, 255, 128]);
  near(perspective.pixel(3, 4), [0, 0, 0, 0]);
  picture.camera = Camera {
    x: 2.,
    zoom: 2.,
    ..Default::default()
  };
  let close = capture(&mut r, &picture)?;
  near(close.pixel(0, 4), [255, 0, 0, 255]);
  near(close.pixel(6, 4), [187, 0, 188, 255]);
  picture.post = vec![
    Effect::Exposure { stops: -1. },
    Effect::Saturation { amount: 0. },
  ];
  let post = capture(&mut r, &picture)?;
  near(post.pixel(0, 4), [92, 92, 92, 255]);
  Ok(())
}

#[test]
fn post_order_and_premultiplied_edges_survive_a_nested_picture() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let mut shot = room();
  shot.content = image("red");
  let fade = Effect::Exposure { stops: -1. };
  let contrast = Effect::Contrast { amount: 0.5 };
  shot.post = vec![fade, contrast];
  let mut render = |shot: &Picture| -> Result<Pixels> {
    let output = renderer.render(shot, shot.size, &mut colors)?;
    renderer.capture(&output)
  };
  let a = render(&shot)?;
  shot.post.reverse();
  let b = render(&shot)?;
  near(a.pixel(4, 4), [158, 85, 85, 255]);
  near(b.pixel(4, 4), [148, 60, 60, 255]);
  let mut outer = room();
  outer.content = Content::Filmed {
    clip: id("clip"),
    picture: Box::new(shot),
  };
  assert_eq!(render(&outer)?.rgba, b.rgba);
  outer.content = image("alpha");
  let output = renderer.render(&outer, outer.size, &mut |gpu, _| {
    gpu.upload(
      Size {
        width: 2,
        height: 1,
      },
      &[255, 0, 0, 255, 0, 0, 255, 0],
    )
  })?;
  let edge = renderer.capture(&output)?;
  near(edge.pixel(7, 4), [255, 0, 0, 143]);
  near(edge.pixel(8, 4), [255, 0, 0, 112]);
  Ok(())
}

#[test]
fn graph_skips_hidden_space_and_reuses_identical_visible_inputs() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut shot = room();
  shot.camera.projection = Projection::Perspective { distance: 4. };
  if let Content::Scene { layers, .. } = &mut shot.content {
    layers.push(plane("red", 2., 0., 2.));
    layers.push(plane("green", 1000., 0., 6.));
  }
  let mut requests = Vec::new();
  let output = r.render(&shot, shot.size, &mut |gpu, sample| {
    requests.push(sample.media.clone());
    colors(gpu, sample)
  })?;
  assert_eq!(requests, [id("red")]);
  assert_eq!(output.passes, 1);
  let base = r.capture(&output)?;
  near(base.pixel(6, 4), [255, 0, 0, 255]);
  near(base.pixel(14, 4), [0, 0, 0, 0]);
  assert!(
    r.render(
      &shot,
      Size {
        width: u32::MAX,
        height: u32::MAX
      },
      &mut colors
    )
    .is_err()
  );
  Ok(())
}

#[test]
fn a_long_pass_chain_can_keep_two_comparison_results_alive() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let mut shot = room();
  shot.content = image("red");
  shot.post = vec![Effect::Saturation { amount: 1. }; 20];
  let left = renderer.render(&shot, shot.size, &mut colors)?;
  assert_eq!(renderer.target_allocations(), 2);
  shot.content = image("blue");
  let right = renderer.render(&shot, shot.size, &mut colors)?;
  assert_eq!(renderer.target_allocations(), 3);
  near(renderer.capture(&left)?.pixel(5, 4), [255, 0, 0, 255]);
  near(renderer.capture(&right)?.pixel(5, 4), [0, 0, 255, 128]);
  drop(left);
  drop(right);
  let _third = renderer.render(&shot, shot.size, &mut colors)?;
  assert_eq!(renderer.target_allocations(), 3);
  Ok(())
}

#[test]
fn a_change_of_canvas_preserves_the_camera_gate() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let mut shot = room();
  shot.content = image("red");
  shot.camera.zoom = 2.;
  let target = Size {
    width: 16,
    height: 16,
  };
  let frame = renderer.render(&shot, target, &mut colors)?;
  let output = renderer.capture(&frame)?;
  near(output.pixel(7, 3), [0, 0, 0, 0]);
  near(output.pixel(7, 4), [255, 0, 0, 255]);
  near(output.pixel(7, 11), [255, 0, 0, 255]);
  near(output.pixel(7, 12), [0, 0, 0, 0]);
  Ok(())
}

#[test]
fn a_grid_moves_translucent_pixels_without_moving_the_backdrop() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let mut shot = room();
  let render = |r: &mut Renderer, shot: &Picture| -> Result<Pixels> {
    let frame = r.render(shot, shot.size, &mut colors)?;
    r.capture(&frame)
  };
  let before = render(&mut renderer, &shot)?;
  if let Content::Scene { layers, .. } = &mut shot.content {
    layers[1].mesh = Some(Mesh {
      columns: 3,
      rows: 2,
      amount: 1.,
      offsets: vec![
        [0., -0.5],
        [0., -0.5],
        [0., -0.5],
        [0., 0.],
        [0., 0.],
        [0., 0.],
      ]
      .into(),
    });
  }
  let after = render(&mut renderer, &shot)?;
  near(before.pixel(9, 1), [0, 0, 0, 0]);
  near(after.pixel(9, 1), [0, 0, 255, 128]);
  assert_eq!(after.pixel(9, 4), before.pixel(9, 4));
  assert_eq!(after.pixel(4, 4), before.pixel(4, 4));
  Ok(())
}

#[test]
fn observing_depth_changes_quads_without_touching_the_taking_camera() -> Result<()> {
  let mut r = Renderer::new()?;
  let size = Size {
    width: 512,
    height: 256,
  };
  let mut shot = room();
  shot.camera.projection = Projection::Perspective { distance: 24. };
  let before = r.render(&shot, size, &mut colors)?;
  let left = Observer::default();
  let right = Observer {
    yaw: -left.yaw,
    ..left
  };
  let (a, ga) = r.observe(&shot, size, left, &mut colors)?;
  let (b, gb) = r.observe(&shot, size, right, &mut colors)?;
  assert!(ga.rear.is_none());
  assert_eq!(ga.planes.len(), 2);
  assert!(ga.eye[0] > ga.gate[1][0]);
  assert!(gb.eye[0] < gb.gate[0][0]);
  assert_ne!(r.capture(&a)?.rgba, r.capture(&b)?.rgba);
  // The first red plane has no depth or offset. Its center shares the
  // taking gate's center. The front plane moves as the observer orbits.
  let midpoint = |p: Outline| [(p[0][0] + p[2][0]) * 0.5, (p[0][1] + p[2][1]) * 0.5];
  for i in 0..2 {
    assert!((midpoint(ga.planes[0])[i] - midpoint(ga.gate)[i]).abs() < 0.00001);
  }
  assert!(midpoint(ga.planes[1])[0] > midpoint(ga.planes[0])[0]);
  assert!(midpoint(gb.planes[1])[0] < midpoint(gb.planes[0])[0]);
  let after = r.render(&shot, size, &mut colors)?;
  assert_eq!(r.capture(&before)?.rgba, r.capture(&after)?.rgba);
  shot.camera.projection = Projection::Orthographic;
  let (_, parallel) = r.observe(&shot, size, left, &mut colors)?;
  let rear = parallel.rear.unwrap();
  for i in 1..4 {
    assert!(
      ((rear[i][0] - parallel.gate[i][0]) - (rear[0][0] - parallel.gate[0][0])).abs() < 0.00001
    );
  }
  Ok(())
}

#[test]
fn dissolve_and_directional_wipes_sample_complete_filmed_pictures() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let shot = |name: &str| Picture {
    content: image(name),
    shot: id(name),
    ..room()
  };
  let incoming = shot("blue");
  let size = incoming.size;
  let mut join = Outgoing {
    placement: id("first"),
    picture: shot("red"),
    blend: Blend::Dissolve,
    duration: Time::seconds(1),
    progress: 0.,
  };
  let mut requested = vec![];
  let frame = renderer.compose_picture(&incoming, Some(&join), size, &mut |gpu, s| {
    requested.push(s.media.clone());
    colors(gpu, s)
  })?;
  assert_eq!(frame.passes, 1);
  assert_eq!(requested, [id("red")]);
  near(renderer.capture(&frame)?.pixel(8, 4), [255, 0, 0, 255]);
  drop(frame);
  let mut blend = |join: &Outgoing, incoming: &Picture| -> Result<_> {
    let frame = renderer.compose_picture(incoming, Some(join), size, &mut colors)?;
    renderer.capture(&frame)
  };
  join.progress = 0.5;
  near(blend(&join, &incoming)?.pixel(8, 4), [213, 0, 156, 192]);
  join.blend = Blend::DisplayDissolve;
  // Opaque red and half-covered blue contribute in a two-to-one ratio.
  near(blend(&join, &incoming)?.pixel(8, 4), [170, 0, 85, 192]);
  for (direction, x, y) in [
    (Direction::Left, 14, 4),
    (Direction::Right, 1, 4),
    (Direction::Up, 6, 7),
    (Direction::Down, 7, 0),
  ] {
    join.blend = Blend::Wipe {
      direction,
      feather: 0.,
    };
    let pixels = blend(&join, &incoming)?;
    near(pixels.pixel(x, y), [0, 0, 255, 128]);
    near(pixels.pixel(15 - x, 7 - y), [255, 0, 0, 255]);
  }
  join.blend = Blend::Wipe {
    direction: Direction::Right,
    feather: 0.5,
  };
  let pixels = blend(&join, &incoming)?;
  assert!((6..10).all(|x| pixels.pixel(x, 4)[0] < pixels.pixel(x + 1, 4)[0]));
  // Post is local to each shot and the narrower outgoing gate is fitted
  // before the dissolve. The transparent letterbox keeps the blue edge.
  join.blend = Blend::Dissolve;
  join.picture.post.push(Effect::Exposure { stops: -1. });
  join.picture.size.width = 8;
  let pixels = blend(&join, &incoming)?;
  near(pixels.pixel(0, 4), [0, 0, 255, 64]);
  near(pixels.pixel(8, 4), [156, 0, 156, 192]);
  join.blend = Blend::DisplayDissolve;
  let pixels = blend(&join, &incoming)?;
  near(pixels.pixel(0, 4), [0, 0, 255, 64]);
  near(pixels.pixel(8, 4), [125, 0, 85, 192]);
  let mut narrow = incoming;
  narrow.size.width = 8;
  near(blend(&join, &narrow)?.pixel(0, 4), [0, 0, 0, 0]);
  Ok(())
}

fn empty_frame() -> Picture {
  let mut p = room();
  let Content::Scene { layers, .. } = &mut p.content else {
    unreachable!()
  };
  layers.clear();
  p
}

fn mark(name: &str, x: f64) -> ResolvedEffect {
  Effect::Overlay {
    layer: Box::new(plane(name, x, 0., 4.)),
  }
}

#[test]
fn linear_blur_reads_coverage_and_respects_order_and_delivery_scale() -> Result<()> {
  let mut r = Renderer::new()?;
  let capture = |r: &mut Renderer, p: &Picture, target: Size| -> Result<_> {
    let image = r.render(p, target, &mut colors)?;
    Ok((image.passes, r.capture(&image)?))
  };
  let mut shot = empty_frame();
  shot.camera.zoom = 3.;
  shot.camera.x = 16.;
  let size = shot.size;
  shot.post = vec![Effect::Blur { sigma: 1. }, mark("red", 0.)];
  let (passes, hard) = capture(&mut r, &shot, size)?;
  assert_eq!(passes, 4);
  near(hard.pixel(5, 4), [0, 0, 0, 0]);
  near(hard.pixel(6, 4), [255, 0, 0, 255]);
  shot.post.reverse();
  let (_, soft) = capture(&mut r, &shot, size)?;
  // A unit Gaussian integrated over the four covered columns and rows.
  let column = |n: i32| -> f64 {
    let weight = |i: i32| (-0.5 * f64::from(i).powi(2)).exp();
    (-3..=3)
      .filter(|i| (6..10).contains(&(n + i)))
      .map(weight)
      .sum::<f64>()
      / (-3..=3).map(weight).sum::<f64>()
  };
  for x in 4..12 {
    near(
      soft.pixel(x, 4),
      [
        255,
        0,
        0,
        (255. * column(x as i32) * column(8)).round() as u8,
      ],
    );
  }
  let large = Size {
    width: 64,
    height: 32,
  };
  let (_, scaled) = capture(&mut r, &shot, large)?;
  for x in 4..12 {
    let avg = (0..16)
      .map(|i| u32::from(scaled.pixel(4 * x + i % 4, 16 + i / 4)[3]))
      .sum::<u32>()
      / 16;
    assert!((avg as u8).abs_diff(soft.pixel(x, 4)[3]) < 10);
  }
  shot.post = vec![
    mark("red", -4.),
    mark("blue", 4.),
    Effect::Blur { sigma: 0. },
  ];
  let (passes, neighbors) = capture(&mut r, &shot, size)?;
  assert_eq!(passes, 2);
  near(neighbors.pixel(4, 4), [255, 0, 0, 255]);
  near(neighbors.pixel(12, 4), [0, 0, 255, 128]);
  // A wide blur must keep a constant image constant through the reduced passes.
  shot.camera = Camera::default();
  shot.content = image("blue");
  shot.post = vec![Effect::Blur { sigma: 64. }];
  let (passes, wide) = capture(&mut r, &shot, large)?;
  assert!(passes < 12);
  near(wide.pixel(0, 0), [0, 0, 255, 128]);
  near(wide.pixel(30, 16), [0, 0, 255, 128]);
  Ok(())
}

#[test]
fn a_sequence_overlay_is_drawn_once_after_the_shot_transition() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut first = empty_frame();
  first.post.push(mark("red", 0.));
  let mut frame = Frame {
    sequence: id("cut"),
    placement: id("b"),
    at: Time::seconds(1),
    size: first.size,
    picture: empty_frame(),
    transition: Some(Outgoing {
      placement: id("a"),
      picture: first,
      blend: Blend::Dissolve,
      duration: Time::seconds(2),
      progress: 0.5,
    }),
    post: vec![mark("blue", 0.)],
    audio: vec![],
  };
  let draw = |r: &mut Renderer, frame: &Frame| -> Result<_> {
    let out = r.render_frame(frame, frame.size, &mut colors)?;
    r.capture(&out)
  };
  near(draw(&mut r, &frame)?.pixel(8, 4), [156, 0, 213, 192]);
  frame.transition.as_mut().unwrap().progress = 0.;
  near(draw(&mut r, &frame)?.pixel(8, 4), [187, 0, 188, 255]);
  frame.transition = None;
  near(draw(&mut r, &frame)?.pixel(8, 4), [0, 0, 255, 128]);
  Ok(())
}

#[test]
fn rendered_pose_matches_the_tracking_point_and_orbit_guides_across_aspects() -> Result<()> {
  let space = Size {
    width: 640,
    height: 360,
  };
  let gate = Size {
    width: 300,
    height: 400,
  };
  let duration = Time::seconds(2);
  let create = |name: &str, object| Edit::Create {
    id: id(name),
    name: name.into(),
    object,
  };
  let point = |layer: &str| Anchor {
    space: Default::default(),
    depth: 0.5,
    layer: id(layer),
    uv: [0.5; 2],
  };
  let mut root = Layer {
    controls: None,
    name: None,
    blend: Default::default(),
    blend_space: Default::default(),
    time_map: Default::default(),
    material: None,
    id: id("root"),
    source: id("red"),
    span: Span {
      start: Time::ZERO,
      duration,
    },
    offset: Time::ZERO,
    transform: Transform {
      x: 105.,
      y: -90.,
      z: 100.,
      width: 48.,
      height: 30.,
      rotation: 32.,
      ..Default::default()
    },
    opacity: 1.,
    visible: false,
    mesh: None,
    motion: None,
  };
  let mut dot = root.clone();
  dot.id = id("dot");
  dot.visible = true;
  dot.transform = Transform {
    x: 50.,
    y: 6.,
    z: 15.,
    width: 12.,
    height: 12.,
    rotation: 0.,
    ..Default::default()
  };
  root.motion = Some(Motion::Inline {
    animation: Animation {
      duration,
      channels: vec![Channel {
        target: None,
        property: Property::X,
        keys: [(0, -100.), (2, 170.)]
          .map(|(t, value)| Key {
            at: Time::seconds(t),
            value,
            easing: Easing::Linear,
          })
          .into(),
      }],
    },
  });
  let p = Project::default().edit(&[
    create(
      "red",
      Object::Media(Media {
        folder: None,
        path: "ink.png".into(),
        identity: None,
        media: MediaKind::Image { size: space },
      }),
    ),
    create(
      "stage",
      Object::Scene2D(Stage {
        size: space,
        duration,
        layers: vec![dot, root],
        rig: Rig {
          bindings: vec![],
          morphs: vec![],
          constraints: vec![Constraint::Parent {
            layer: id("dot"),
            target: point("root"),
            pivot: [0.5; 2],
          }],
        },
      }),
    ),
    create(
      "take",
      Object::from(Shot {
        time_map: Default::default(),
        focus_target: None,
        source: id("stage"),
        size: gate,
        duration,
        offset: Time::ZERO,
        motion: None,
        post: vec![],
        camera: Camera {
          zoom: 2.3,
          roll: 46.,
          projection: Projection::Perspective { distance: 435. },
          ..Default::default()
        },
        tracking: Some(Tracking {
          target: point("dot"),
          screen: [0.75, 0.25],
        }),
      }),
    ),
  ])?;
  let mut renderer = Renderer::new()?;
  let mut initial = None;
  for t in [0, 800, 1900, 0] {
    let picture = p.picture(&id("take"), Time::millis(t))?;
    let render = renderer.render(&picture, gate, &mut colors)?;
    let pixels = renderer.capture(&render)?;
    near(pixels.pixel(225, 100), [255, 0, 0, 255]);
    near(pixels.pixel(150, 200), [0; 4]);
    near(pixels.pixel(250, 100), [0; 4]);
    if let Some(first) = &initial {
      assert!(first == &pixels.rgba);
    } else {
      initial = Some(pixels.rgba);
    }
    let (_, guides) = renderer.observe(&picture, space, Observer::default(), &mut colors)?;
    let target = guides.target.unwrap();
    assert_eq!(guides.links.len(), 1);
    assert_eq!(guides.links[0].to, target);
    let plane = guides.planes[0];
    for i in 0..2 {
      assert!(((plane[0][i] + plane[2][i]) * 0.5 - target[i]).abs() < 1e-5);
    }
  }
  Ok(())
}

#[path = "pixels/artwork.rs"]
mod artwork;

#[path = "pixels/optics.rs"]
mod optics;

#[path = "pixels/spacing.rs"]
mod spacing;

#[path = "pixels/framing.rs"]
mod framing;

#[path = "pixels/picking.rs"]
mod picking;

#[path = "pixels/spatial.rs"]
mod spatial;

#[path = "pixels/color.rs"]
mod color;

#[test]
fn a_path_overview_keeps_still_art_still_across_the_entire_camera_move() -> Result<()> {
  let mut r = Renderer::new()?;
  let target = Size {
    width: 320,
    height: 184,
  };
  for projection in [
    Projection::Orthographic,
    Projection::Perspective { distance: 48. },
  ] {
    let mut shot = room();
    let cameras = [-38., 0., 69.].map(|x| Camera {
      x,
      y: -x / 3.,
      roll: x / 4.,
      zoom: if x < 0. { 0.72 } else { 1.3 },
      projection,
      ..Default::default()
    });
    let path = MotionPath {
      scope: PathScope::Source { id: id("room") },
      shot: Some(id("room")),
      source: id("stage"),
      span: Span {
        start: Time::ZERO,
        duration: Time::seconds(3),
      },
      step: Time::seconds(1),
      target: None,
      sparse: false,
      samples: cameras
        .into_iter()
        .enumerate()
        .map(|(i, camera)| PathSample {
          at: Time::seconds(i as u64),
          shot_at: Some(Time::seconds(i as u64)),
          timing: Timing {
            input: Time::seconds(i as u64),
            holding: false,
            speed: 1.,
            interval: None,
          },
          camera: Some(camera),
          tracked: Some([i as f64 * 6., 0., 0.]),
          eye: None,
          point: None,
        })
        .collect(),
      connect: vec![PathLinks::default(); 3],
    };
    for yaw in [-33., 0., 67.] {
      let mut pose = Observer {
        yaw,
        ..Default::default()
      };
      pose.overview = Some(pose.overview(&shot, &path));
      let mut stable = None;
      for sample in &path.samples {
        shot.at = sample.at;
        shot.camera = sample.camera.unwrap();
        shot.target = sample.tracked;
        let (rendered, guides) = r.observe(&shot, target, pose, &mut colors)?;
        for p in guides
          .gate
          .into_iter()
          .chain([guides.eye])
          .chain(guides.rear.into_iter().flatten())
        {
          assert!(
            p.iter().all(|v| (0.08..=0.92).contains(v)),
            "lost guide at {p:?}"
          );
        }
        let pixels = r.capture(&rendered)?.rgba;
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[0] > 120));
        if let Some((start, origin)) = &stable {
          assert!(start == &pixels);
          assert_eq!(origin, &guides.project([0.; 3]));
        } else {
          stable = Some((pixels, guides.project([0.; 3])));
        }
      }
      let mut zoomed = pose;
      zoomed.zoom = 2.;
      let (_, closer) = r.observe(&shot, target, zoomed, &mut colors)?;
      let (_, normal) = r.observe(&shot, target, pose, &mut colors)?;
      for i in 0..2 {
        assert!((closer.eye[i] - 0.5 - (normal.eye[i] - 0.5) * 2.).abs() < 1e-5);
      }
      zoomed.pitch = 44.;
      let (_, rotated) = r.observe(&shot, target, zoomed, &mut colors)?;
      zoomed.overview = None;
      let (_, clean) = r.observe(&shot, target, zoomed, &mut colors)?;
      assert_eq!(clean.gate, rotated.gate);
    }
  }
  Ok(())
}
