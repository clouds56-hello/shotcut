use super::*;

fn midpoint(p: Outline) -> [f32; 2] {
  std::array::from_fn(|i| (p[0][i] + p[2][i]) * 0.5)
}

#[test]
fn spacing_moves_flat_cards_guides_and_samples_together_only_in_the_observer() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let mut scene = room();
  let Content::Scene { layers, .. } = &mut scene.content else {
    unreachable!()
  };
  layers[1].transform = layers[0].transform;
  let size = Size {
    width: 512,
    height: 288,
  };
  let filmed = renderer.render(&scene, size, &mut colors)?;
  let authored = scene.clone();
  for (yaw, pitch) in [(0., 0.), (-47., 8.), (61., -15.)] {
    let pose = Observer {
      yaw,
      pitch,
      ..Default::default()
    };
    let (closed, a) = renderer.observe(&scene, size, pose, &mut colors)?;
    let first = renderer.capture(&closed)?.rgba;
    assert_eq!(a.layers[0].outline, a.layers[1].outline);
    let (open, b) = renderer.observe(&scene, size, Observer { spread: 1., ..pose }, &mut colors)?;
    assert_eq!(b.spread_layers(), 2);
    assert_ne!(renderer.capture(&open)?.rgba, first);
    let centers = b
      .layers
      .iter()
      .map(|l| midpoint(l.outline))
      .collect::<Vec<_>>();
    assert!((centers[0][0] - centers[1][0]).abs() > 0.13);
    for (index, layer) in b.layers.iter().enumerate() {
      let original = a.layer_depth(&layer.scene, &layer.layer).unwrap();
      assert_eq!(original.world_z, 0.);
      assert_eq!(b.layer_depth(&layer.scene, &layer.layer), Some(original));
      assert!(!b.spatial);
      let projected = b.project_layer(&layer.layer, [0.; 3]);
      for k in 0..2 {
        assert!((centers[index][k] - projected[k]).abs() < 1e-5)
      }
      for point in layer.outline {
        assert!(point.iter().all(|n| (0.0..=1.0).contains(n)))
      }
      let expected = midpoint(b.planes[index]);
      assert!((centers[index][0] - expected[0]).abs() < 1e-5);
    }
    let (again, _) = renderer.observe(&scene, size, pose, &mut colors)?;
    assert_eq!(renderer.capture(&again)?.rgba, first);
  }
  assert_eq!(scene, authored);
  let after = renderer.render(&scene, size, &mut colors)?;
  assert_eq!(
    renderer.capture(&filmed)?.rgba,
    renderer.capture(&after)?.rgba
  );
  Ok(())
}

#[test]
fn lone_plates_and_invalid_spacing_are_unambiguous() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let mut scene = room();
  let Content::Scene { layers, .. } = &mut scene.content else {
    unreachable!()
  };
  layers.truncate(1);
  let size = Size {
    width: 256,
    height: 128,
  };
  let (a, ga) = renderer.observe(&scene, size, Observer::default(), &mut colors)?;
  let (b, gb) = renderer.observe(
    &scene,
    size,
    Observer {
      spread: 2.,
      ..Default::default()
    },
    &mut colors,
  )?;
  assert_eq!(ga.gate, gb.gate);
  assert_eq!(ga.planes, gb.planes);
  assert_eq!(renderer.capture(&a)?.rgba, renderer.capture(&b)?.rgba);
  for spread in [-0.01, 2.01, f32::NAN, f32::INFINITY] {
    assert!(
      renderer
        .observe(
          &scene,
          size,
          Observer {
            spread,
            ..Default::default()
          },
          &mut colors
        )
        .is_err()
    );
  }
  Ok(())
}
