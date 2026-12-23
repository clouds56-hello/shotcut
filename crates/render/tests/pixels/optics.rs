use super::*;

fn stage() -> Picture {
  let mut shot = empty_frame();
  shot.size = Size {
    width: 320,
    height: 180,
  };
  let Content::Scene { layers, size, .. } = &mut shot.content else {
    panic!()
  };
  *size = shot.size;
  let mut red = plane("red", -62., 0., 36.);
  red.transform.height = 80.;
  let mut blue = plane("blue", 31., 80., 18.);
  blue.transform.height = 40.;
  *layers = vec![red, blue];
  shot.camera.projection = Projection::Perspective { distance: 160. };
  shot
}

fn render(r: &mut Renderer, shot: &Picture, size: Size) -> Result<(usize, Pixels)> {
  let out = r.render(shot, size, &mut colors)?;
  Ok((out.passes, r.capture(&out)?))
}

fn focus(p: &mut Picture, depth: f64) {
  p.camera.lens = Some(Lens {
    focus_distance: depth,
    aperture: 24.,
  });
}

#[test]
fn refocus_planes_independently_before_titles_and_keep_the_lens_out_of_scene_view() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = stage();
  let size = p.size;
  let (n, original) = render(&mut r, &p, size)?;
  assert_eq!(n, 1);
  near(original.pixel(79, 90), [0; 4]);
  near(original.pixel(80, 90), [255, 0, 0, 255]);
  near(original.pixel(204, 90), [0, 0, 255, 128]);
  near(original.pixel(203, 90), [0; 4]);
  let (raw, views) = r.observe(&p, size, Observer::default(), &mut colors)?;
  assert!(views.focal_plane.is_none());
  focus(&mut p, 160.);
  let (n, far) = render(&mut r, &p, size)?;
  assert!(n > 1);
  near(far.pixel(79, 90), [0; 4]);
  near(far.pixel(80, 90), [255, 0, 0, 255]);
  near(far.pixel(203, 90), [0, 0, 255, 60]);
  near(far.pixel(204, 90), [0, 0, 255, 68]);
  // A half-scale preview halves the sample footprint as well.
  let (_, preview) = render(
    &mut r,
    &p,
    Size {
      width: 160,
      height: 90,
    },
  )?;
  let average = (u16::from(far.pixel(198, 90)[3]) + u16::from(far.pixel(199, 90)[3])) / 2;
  near(preview.pixel(99, 45), [0, 0, 255, average as u8]);
  focus(&mut p, 80.);
  p.post = vec![mark("red", 0.)];
  let (_, close) = render(&mut r, &p, size)?;
  near(close.pixel(79, 90), [255, 0, 0, 119]);
  near(close.pixel(80, 90), [255, 0, 0, 136]);
  near(close.pixel(203, 90), [0; 4]);
  near(close.pixel(204, 90), [0, 0, 255, 128]);
  near(close.pixel(157, 90), [0; 4]);
  near(close.pixel(158, 90), [255, 0, 0, 255]);
  let (observer, guides) = r.observe(&p, size, Observer::default(), &mut colors)?;
  assert!(r.capture(&observer)?.rgba == r.capture(&raw)?.rgba);
  for (corner, gate) in guides.focal_plane.unwrap().into_iter().zip(guides.gate) {
    for i in 0..2 {
      assert!((corner[i] - 0.5 * (guides.eye[i] + gate[i])).abs() < 0.00001);
    }
  }
  p.post.clear();
  p.camera.lens.as_mut().unwrap().aperture = 0.;
  let (n, off) = render(&mut r, &p, size)?;
  assert_eq!(n, 1);
  assert!(off.rgba == original.rgba);
  Ok(())
}

#[test]
fn soft_foreground_contributes_from_outside_the_gate_without_bleeding_black() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = stage();
  let Content::Scene { layers, .. } = &mut p.content else {
    panic!()
  };
  layers.remove(0);
  layers[0].transform.x = -90.;
  let (_, clear) = render(&mut r, &p, p.size)?;
  near(clear.pixel(0, 90), [0; 4]);
  focus(&mut p, 160.);
  let (_, soft) = render(&mut r, &p, p.size)?;
  let edge = soft.pixel(0, 90);
  assert!((35..55).contains(&edge[3]), "{edge:?}");
  assert_eq!(edge[..3], [0, 0, 255]);
  near(soft.pixel(24, 90), [0; 4]);
  let outside = match &mut p.content {
    Content::Scene { layers, .. } => layers,
    _ => unreachable!(),
  };
  // Both cutouts occupy the same plane. The opaque top cutout should
  // occlude its partner before the shared soft edge is formed.
  let mut top = outside[0].clone();
  top.content = image("red");
  top.layer = id("red");
  outside.push(top);
  let (_, stacked) = render(&mut r, &p, p.size)?;
  near(stacked.pixel(0, 90), [255, 0, 0, edge[3].saturating_mul(2)]);
  Ok(())
}

#[test]
fn spatial_nesting_orders_by_composed_depth_instead_of_parent_list_position() -> Result<()> {
  let mut p = stage();
  let mut r = Renderer::new()?;
  let Content::Scene { layers, .. } = &mut p.content else {
    panic!()
  };
  let mut inner = plane("red", 0., 60., 120.);
  inner.transform.height = 80.;
  let mut group = plane("group", 0., -20., 320.);
  group.transform.height = 180.;
  group.content = Content::Scene {
    lighting: None,
    scene: id("sub"),
    at: Time::ZERO,
    size: p.size,
    layers: vec![inner],
    links: vec![],
  };
  let mut blue = plane("blue", 0., 0., 72.);
  blue.transform.height = 80.;
  *layers = vec![group, blue];
  let (_, a) = render(&mut r, &p, p.size)?;
  near(a.pixel(160, 90), [255, 0, 0, 255]);
  let Content::Scene { layers, .. } = &mut p.content else {
    panic!()
  };
  layers[0].transform.z = -80.;
  let (_, b) = render(&mut r, &p, p.size)?;
  near(b.pixel(160, 90), [187, 0, 188, 255]);
  Ok(())
}

#[test]
fn many_planes_share_scratch_targets_and_a_wide_aperture_only_upsamples_once() -> Result<()> {
  let mut p = stage();
  let mut r = Renderer::new()?;
  focus(&mut p, 160.);
  let Content::Scene { layers, .. } = &mut p.content else {
    panic!()
  };
  *layers = (0..64)
    .map(|i| {
      let mut plane = plane("red", 0., 80. + i as f64 * 0.01, 70.);
      plane.transform.height = 90.;
      plane
    })
    .collect();
  let (_, stack) = render(&mut r, &p, p.size)?;
  near(stack.pixel(160, 90), [255, 0, 0, 255]);
  let targets = r.target_allocations();
  assert!(
    targets <= 6,
    "scratch allocations grew with depth count: {targets}"
  );
  let (_, again) = render(&mut r, &p, p.size)?;
  assert!(stack.rgba == again.rgba);
  assert_eq!(r.target_allocations(), targets);

  let Content::Scene { layers, .. } = &mut p.content else {
    panic!()
  };
  layers.truncate(1);
  p.camera.lens.as_mut().unwrap().aperture = 120.;
  let (passes, wide) = render(&mut r, &p, p.size)?;
  // Draw, two reductions, two filter passes and the final gate.
  assert_eq!(passes, 6);
  let edge = wide.pixel(90, 90);
  assert_eq!(edge[..3], [255, 0, 0]);
  assert!((115..135).contains(&edge[3]), "{edge:?}");
  Ok(())
}

#[test]
fn defocus_softens_the_union_of_two_masks_before_erasing_the_picture() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = stage();
  let Content::Scene { layers, .. } = &mut p.content else {
    unreachable!()
  };
  layers[0].transform.x = 62.;
  layers[0].transform.width = 150.;
  layers[1].blend = BlendMode::Erase;
  layers.push(layers[1].clone());
  focus(&mut p, 160.);
  let (_, image) = render(&mut r, &p, p.size)?;
  // Two identical half-covered planes leave a quarter of the backdrop.
  near(image.pixel(222, 90), [255, 0, 0, 64]);
  near(image.pixel(175, 90), [255, 0, 0, 255]);
  let edge = image.pixel(203, 90);
  assert!((145..183).contains(&edge[3]), "{edge:?}");
  assert_eq!(&edge[..3], &[255, 0, 0]);
  Ok(())
}
