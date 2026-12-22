use super::*;

fn nested() -> Picture {
  let mut take = room();
  take.size = Size {
    width: 160,
    height: 80,
  };
  take.shot = id("insert");
  take.camera.x = 10.;
  let Content::Scene { size, layers, .. } = &mut take.content else {
    unreachable!()
  };
  *size = take.size;
  let mut subject = plane("red", 58., 0., 32.);
  subject.transform.y = -20.;
  subject.transform.height = 18.;
  let mut invisible = plane("blue", 0., 0., 160.);
  invisible.opacity = 0.;
  *layers = vec![subject, invisible, plane("blue", -100., 0., 20.)];
  take
}

fn frame(take: Picture) -> Plane {
  let mut p = plane("shot", 0., 0., 160.);
  p.transform.height = 80.;
  p.content = Content::Filmed {
    clip: id("card"),
    picture: Box::new(take),
  };
  p
}

fn check(actual: Transform, expected: [f64; 4]) {
  let values = [actual.x, actual.y, actual.width, actual.height];
  for (a, b) in values.into_iter().zip(expected) {
    assert!((a - b).abs() < 1e-8, "{values:?} vs {expected:?}");
  }
}

#[test]
fn inner_camera_crop_and_post_are_accounted_for_before_placing_the_card() {
  let mut take = nested();
  let bounds = |p: &Picture| Observer::artwork_bounds(&frame(p.clone()));
  check(bounds(&take), [48., -20., 32., 18.]);
  take.camera.x = -10.;
  check(bounds(&take), [66., -20., 28., 18.]);
  take.camera.x = 10.;
  take.post = vec![Effect::Blur { sigma: 2. }];
  check(bounds(&take), [48., -20., 44., 30.]);
  take.post.push(Effect::Overlay {
    layer: Box::new(plane("blue", -20., 0., 20.)),
  });
  check(bounds(&take), [20., -16.5, 100., 37.]);
  take.post.clear();
  take.camera.x = 400.;
  check(bounds(&take), [0., 0., 160., 80.]);
  take.camera.x = 10.;
  let mut f = frame(take);
  f.transform.rotation = 90.;
  f.transform.x = -7.;
  f.transform.width = 320.;
  check(Observer::artwork_bounds(&f), [13., 96., 64., 18.]);
}

#[test]
fn center_visible_film_art_through_a_tilted_panel_and_a_flat_stack() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let output = Size {
    width: 512,
    height: 288,
  };
  for spatial in [false, true] {
    let mut panel = frame(nested());
    let mut p = room();
    p.size = Size {
      width: 160,
      height: 80,
    };
    if spatial {
      panel.transform.yaw = 21.;
      panel.transform.pitch = -8.;
      panel.transform.z = 22.;
      p.camera.projection = Projection::Perspective { distance: 210. };
    }
    let bounds = Observer::artwork_bounds(&panel);
    let point = panel.transform.point3([0.8, 0.25, 0.5]);
    for (a, b) in bounds.position().into_iter().zip(point) {
      assert!((a - b).abs() < 1e-8);
    }
    let Content::Scene {
      lighting,
      size,
      layers,
      ..
    } = &mut p.content
    else {
      unreachable!()
    };
    *lighting = spatial.then(Lighting::default);
    *size = p.size;
    *layers = vec![panel];
    let pose = Observer {
      yaw: -23.,
      pitch: 10.,
      ..Default::default()
    };
    let (_, whole) = renderer.observe(&p, output, pose, &mut colors)?;
    let (img, detail) = renderer.observe(
      &p,
      output,
      Observer {
        focus: Some(bounds),
        ..pose
      },
      &mut colors,
    )?;
    assert_eq!(detail.project(point), [0.5, 0.5]);
    assert_eq!(detail.shot, p.shot);
    let [left, _, right, _] = detail.layers[0].artwork.unwrap();
    for i in 0..2 {
      assert!((left[i] + right[i] - 1.).abs() < 1e-5);
    }
    assert_ne!(detail.layers[0].artwork, Some(detail.layers[0].outline));
    let span = |g: &Guides| {
      let [a, b, ..] = g.layers[0].outline;
      (b[0] - a[0]).hypot(b[1] - a[1])
    };
    assert!(span(&detail) > 2. * span(&whole));
    let rgba = renderer.capture(&img)?;
    near(rgba.pixel(256, 144), [255, 0, 0, 255]);
    let (_, again) = renderer.observe(&p, output, pose, &mut colors)?;
    assert_eq!(whole.gate, again.gate);
  }
  Ok(())
}

#[test]
fn requesting_a_wide_layer_gives_a_closer_view_and_keeps_the_corners() -> Result<()> {
  let mut r = Renderer::new()?;
  let mut p = room();
  let Content::Scene { layers, .. } = &mut p.content else {
    unreachable!()
  };
  layers[0].transform.width = 16.;
  layers[0].transform.height = 8.;
  let focus = Some(Observer::artwork_bounds(&layers[0]));
  let target = Size {
    width: 400,
    height: 200,
  };
  let pose = Observer {
    yaw: -35.,
    pitch: 12.,
    ..Default::default()
  };
  let (_, overview) = r.observe(&p, target, pose, &mut colors)?;
  let (_, detail) = r.observe(&p, target, Observer { focus, ..pose }, &mut colors)?;
  let width = |g: &Guides| g.layers[0].outline[1][0] - g.layers[0].outline[0][0];
  assert!(width(&detail) > 1.12 * width(&overview));
  assert!(
    detail.layers[0]
      .outline
      .into_iter()
      .flatten()
      .all(|x| (0.08..0.92).contains(&x))
  );
  Ok(())
}
