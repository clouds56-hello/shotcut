use anyhow::Result;
use review_core::*;
use review_render::{Capture, Fisheye, Input, Renderer};
use std::f32::consts::FRAC_1_SQRT_2 as H;

const IDENTITY: [f32; 4] = [1., 0., 0., 0.];

fn capture() -> Capture {
  let front = Fisheye {
    focal: [0.27; 2],
    center: [0.5; 2],
    radial: [0.; 5],
    tangential: [0.; 2],
    rotation: [H, H, 0., 0.],
  };
  Capture {
    rear: Fisheye {
      rotation: [0., 0., H, -H],
      ..front
    },
    front,
    initial: IDENTITY,
    current: IDENTITY,
    level_offset: 0.,
  }
}

fn shot() -> Picture {
  Picture {
    at: Time::ZERO,
    shot: "turn".parse().unwrap(),
    target: None,
    size: Size {
      width: 161,
      height: 91,
    },
    camera: Camera {
      projection: Projection::Panorama(Panorama {
        horizontal_fov: 90.,
        ..Default::default()
      }),
      ..Default::default()
    },
    content: Content::Panorama {
      water: None,
      readout: None,
      tracking: None,
      input: Sample {
        media: "pair".parse().unwrap(),
        clip: None,
        at: Time::ZERO,
      },
    },
    post: vec![],
  }
}

#[test]
fn wide_inspection_samples_the_same_rays_as_the_pointer_on_both_eyes() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let size = Size {
    width: 256,
    height: 256,
  };
  let ramp = |blue| {
    let rgba: Vec<_> = (0..=255u8)
      .flat_map(|y| (0..=255u8).flat_map(move |x| [x, y, blue, 255]))
      .collect();
    renderer.gpu().upload(size, &rgba)
  };
  let data =
    Input::dual_fisheye_with_readout(ramp(0)?, ramp(255)?, capture(), Some([IDENTITY; 9]))?;
  let mut p = shot();
  let mut draw = |p: &Picture| -> Result<_> {
    let frame = renderer.render(p, p.size, &mut |_, _| Ok(data.clone()))?;
    Ok((
      frame.panorama_gate(p).unwrap(),
      renderer.capture(&frame)?,
      frame.passes,
    ))
  };
  for fov in [65., 80., 100., 136., 150.] {
    p.camera.projection = Projection::Panorama(Panorama {
      correction: Some(PanoramaCorrection::Perspective),
      horizontal_fov: fov,
      ..Default::default()
    });
    for yaw in [0., 180.] {
      p.camera.yaw = yaw;
      let (_, original, passes) = draw(&p)?;
      let mut free = p.clone();
      free.camera = free.camera.with_correction(PanoramaCorrection::Auto);
      let (gate, pixels, work) = draw(&free)?;
      let mut fixed = free.clone();
      fixed.camera = fixed
        .camera
        .with_correction(PanoramaCorrection::Panini(0.74));
      let (pinned, manual, cost) = draw(&fixed)?;
      assert_eq!(cost, work);
      assert_eq!(pinned.angles().panini, 0.74);
      if fov >= 135. {
        assert_eq!(pixels.rgba, manual.rgba);
      } else {
        assert_ne!(pixels.rgba, manual.rgba);
      }
      assert_eq!(passes, work);
      assert_eq!(gate.angles().panini > 0., fov > 80.);
      assert_eq!(original.pixel(80, 45), pixels.pixel(80, 45));
      if fov <= 80. {
        assert_eq!(original.rgba, pixels.rgba);
      } else {
        assert_ne!(original.rgba, pixels.rgba);
      }
      let map = free.panorama_mapping().unwrap();
      for x in [0, 20, 80, 132, 160] {
        for y in [0, 23, 45, 90] {
          let ray = map.ray([(f64::from(x) - 80.) / 161., (f64::from(y) - 45.) / 161.]);
          let bearing = yaw + ray.y.atan2(ray.x).to_degrees();
          let elevation = (-ray.z).atan2(ray.x.hypot(ray.y)).to_degrees();
          let [u, v] = gate.project(bearing, elevation).unwrap();
          assert!((u * 161. - x as f32 - 0.5).abs() < 1e-4);
          assert!((v * 91. - y as f32 - 0.5).abs() < 1e-4);
          // An equidistant sensor encodes its physical pixel address
          // directly in red and green. Include the air parallax offset.
          let radial = ray.y.hypot(ray.z);
          let theta = radial.atan2(ray.x) - 0.4_f64.to_radians() * radial;
          let scale = 256. * 0.27 * theta / radial.max(1e-9);
          let [r, g, b, _]: [u8; 4] = pixels.pixel(x, y).try_into().unwrap();
          assert_eq!(b, if yaw == 0. { 255 } else { 0 });
          for (value, axis) in [(r, ray.y), (g, ray.z)] {
            let expected = 127.5 + axis * scale;
            assert!(
              (f64::from(value) - expected).abs() < 1.5,
              "{fov} {yaw} ({x},{y}) got {value}, expected {expected}"
            );
          }
        }
      }
      assert_eq!(draw(&p)?.1.rgba, original.rgba);
    }
  }
  Ok(())
}

#[test]
fn a_single_clock_drives_both_eyes_through_a_turn_and_a_roll() -> Result<()> {
  let mut r = Renderer::new()?;
  let size = Size {
    width: 128,
    height: 128,
  };
  let eye = |v: u8| {
    r.gpu().upload(
      size,
      &(0..128)
        .flat_map(|y| (0..128).flat_map(move |x| [x * 2, y * 2, v, 255]))
        .collect::<Vec<_>>(),
    )
  };
  let rear = eye(0)?;
  let front = eye(255)?;
  let mut p = shot();
  let mut c = capture();
  let show = |r: &mut Renderer, p: &Picture, c: Capture| {
    let source = Input::dual_fisheye(rear.clone(), front.clone(), c)?;
    assert_eq!(source.bytes(), 2 * rear.bytes());
    let raw = r.render(p, p.size, &mut |_, _| Ok(source.clone()))?;
    r.capture(&raw)
  };
  let a = show(&mut r, &p, c)?;
  assert_eq!(a.pixel(80, 45)[2], 255);
  assert!(a.pixel(158, 45)[0] > 175 && a.pixel(1, 45)[0] < 80);
  assert!(a.pixel(80, 1)[1] < 100 && a.pixel(80, 89)[1] > 155);
  p.camera.zoom = 2.;
  assert!(show(&mut r, &p, c)?.pixel(158, 45)[0] < 165);
  p.camera.zoom = 1.;
  p.camera.yaw = 90.;
  let s = show(&mut r, &p, c)?;
  assert_eq!(s.pixel(0, 45)[2], 255);
  assert_eq!(s.pixel(160, 45)[2], 0);
  assert!((184..=192).contains(&s.pixel(80, 45)[2]));
  p.camera.yaw = 180.;
  let b = show(&mut r, &p, c)?;
  assert_eq!(b.pixel(80, 45)[2], 0);
  assert!(b.pixel(158, 45)[0] > 175 && b.pixel(1, 45)[0] < 80);
  p.camera.yaw = 540.;
  assert_eq!(b.rgba, show(&mut r, &p, c)?.rgba);
  p.camera.yaw = 0.;
  c.current = [0., 1., 0., 0.];
  assert!(show(&mut r, &p, c)?.pixel(80, 1)[1] > 155);
  let set = |p: &mut Picture, horizon| {
    p.camera.projection = Projection::Panorama(Panorama {
      horizon,
      ..Default::default()
    })
  };
  set(&mut p, Horizon::Body);
  assert!(show(&mut r, &p, c)?.pixel(80, 1)[1] < 100);
  c.current = [0., 0., 0., 1.];
  set(&mut p, Horizon::Level);
  assert_eq!(show(&mut r, &p, c)?.pixel(80, 45)[2], 255);
  c.level_offset = std::f32::consts::PI;
  assert_eq!(show(&mut r, &p, c)?.pixel(80, 45)[2], 0);
  set(&mut p, Horizon::Body);
  assert_eq!(show(&mut r, &p, c)?.pixel(80, 45)[2], 255);
  set(&mut p, Horizon::Locked);
  assert_eq!(show(&mut r, &p, c)?.pixel(80, 45)[2], 0);
  assert!(r.render(&p, p.size, &mut |_, _| Ok(front.clone())).is_err());
  assert!(
    Input::dual_fisheye(
      front.clone(),
      rear,
      Capture {
        current: [0.; 4],
        ..c
      }
    )
    .is_err()
  );
  Ok(())
}

#[test]
fn uncovered_directions_follow_each_optical_axis_and_never_crossfade() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let eye = |pixel: [u8; 4]| {
    renderer.gpu().upload(
      Size {
        width: 16,
        height: 16,
      },
      &pixel.repeat(256),
    )
  };
  const FRONT: [u8; 4] = [255, 0, 0, 255];
  const REAR: [u8; 4] = [0, 0, 255, 255];
  const GAP: [u8; 4] = [0, 0, 0, 255];
  let source = Input::dual_fisheye(eye(REAR)?, eye(FRONT)?, capture())?;
  let mut show = |yaw, stitch, fit| {
    let mut p = shot();
    let Content::Panorama { water, .. } = &mut p.content else {
      unreachable!()
    };
    *water = fit;
    p.camera.yaw = yaw;
    p.camera.projection = Projection::Panorama(Panorama {
      horizontal_fov: 90.,
      stitch,
      ..Default::default()
    });
    let frame = renderer.render(&p, p.size, &mut |_, _| Ok(source.clone()))?;
    renderer.capture(&frame)
  };
  let mut fit = WaterCalibration::default();
  fit.front.edge_degrees = 60.;
  fit.rear.edge_degrees = 75.;
  let side = show(90., Stitch::Water, Some(fit))?;
  assert_eq!(side.pixel(0, 45), FRONT);
  assert_eq!(side.pixel(160, 45), REAR);
  for x in [40, 80, 100] {
    assert_eq!(side.pixel(x, 45), GAP);
  }
  assert_eq!(side.pixel(105, 45), REAR);
  assert_eq!(show(-90., Stitch::Water, None)?.pixel(80, 45), GAP);
  assert_eq!(show(59., Stitch::Water, Some(fit))?.pixel(80, 45), FRONT);
  fit.margin_degrees = 2.;
  assert_eq!(show(59., Stitch::Water, Some(fit))?.pixel(80, 45), GAP);
  assert_eq!(show(180., Stitch::Water, Some(fit))?.pixel(80, 45), REAR);
  let air = show(90., Stitch::Air, Some(fit))?;
  assert_ne!(air.pixel(80, 45), GAP);
  assert_eq!(air.rgba, show(90., Stitch::Air, None)?.rgba);
  Ok(())
}

#[test]
fn the_corner_of_a_sensor_only_recovers_real_pixels() -> Result<()> {
  let mut renderer = Renderer::new()?;
  let eye = renderer.gpu().upload(
    Size {
      width: 64,
      height: 64,
    },
    &[255; 64 * 64 * 4],
  )?;
  let mut rig = capture();
  rig.front.focal = [0.3; 2];
  let source = Input::dual_fisheye(eye.clone(), eye, rig)?;
  let mut fit = WaterCalibration::default();
  let mut p = shot();
  let mut center = |yaw, pitch, fit| {
    let Content::Panorama { water, .. } = &mut p.content else {
      unreachable!()
    };
    *water = Some(fit);
    p.camera.yaw = yaw;
    p.camera.pitch = pitch;
    p.camera.projection = Projection::Panorama(Panorama {
      stitch: Stitch::Water,
      ..Default::default()
    });
    let image = renderer.render(&p, p.size, &mut |_, _| Ok(source.clone()))?;
    Ok::<_, anyhow::Error>(renderer.capture(&image)?.pixel(80, 45).to_vec())
  };
  // Equal off-axis angles hit different parts of the square image.
  // The diagonal ray below fits where its horizontal counterpart clips.
  let t = 80_f64.to_radians();
  let yaw = (t.sin() / 2_f64.sqrt()).atan2(t.cos()).to_degrees();
  let pitch = (t.sin() / 2_f64.sqrt()).asin().to_degrees();
  let gap = [0, 0, 0, 255];
  assert_eq!(center(yaw, pitch, fit)?, gap);
  fit.front.rim = Some(WaterRim {
    sensor_degrees: 105.,
    water_degrees: 84.,
  });
  assert_eq!(center(yaw, pitch, fit)?, [255; 4]);
  assert_eq!(center(80., 0., fit)?, gap);
  assert_eq!(center(74., 0., fit)?, [255; 4]);
  fit.margin_degrees = 5.;
  assert_eq!(center(yaw, pitch, fit)?, gap);
  Ok(())
}

#[test]
fn a_person_projects_back_through_roll_body_pose_and_fitted_bars() -> Result<()> {
  let mut r = Renderer::new()?;
  let square = Size {
    width: 32,
    height: 32,
  };
  let eye = r.gpu().upload(square, &[200; 32 * 32 * 4])?;
  let mut picture = shot();
  let size = Size {
    width: 320,
    height: 320,
  };
  let mut pose = capture();
  pose.current = [H, 0., 0., H];
  let mut point = |view: Horizon,
                   yaw: f64,
                   pitch: f64,
                   roll: f64,
                   subject: [f64; 2]|
   -> Result<Option<[f32; 2]>> {
    picture.camera.projection = Projection::Panorama(Panorama {
      horizontal_fov: 90.,
      // This test uses analytic rectilinear ray coordinates below.
      correction: Some(PanoramaCorrection::Perspective),
      horizon: view,
      ..Default::default()
    });
    picture.camera.yaw = yaw;
    picture.camera.pitch = pitch;
    picture.camera.roll = roll;
    let data = Input::dual_fisheye(eye.clone(), eye.clone(), pose)?;
    let rendered = r.render(&picture, size, &mut |_, _| Ok(data.clone()))?;
    let gate = rendered.panorama_gate(&picture).unwrap();
    assert_eq!(gate.half_extent[0], 0.5);
    assert!(gate.half_extent[1] < 0.3);
    let person = TrackedPerson {
      id: 1,
      yaw: subject[0],
      pitch: subject[1],
      width: 5.,
      height: 8.,
      aim_yaw: 0.,
      aim_pitch: 0.,
      visible: true,
    };
    let projection = gate.framing(Some(&person));
    if subject == [180., 0.] {
      assert_eq!(projection, SubjectFraming::Outside)
    } else if subject == [45., 0.] {
      assert!(matches!(projection, SubjectFraming::Clipped { .. }))
    } else {
      let SubjectFraming::Inside { height, .. } = projection else {
        panic!("expected a complete box at {subject:?}")
      };
      let mut top = f32::INFINITY;
      let mut bottom = f32::NEG_INFINITY;
      for dx in [-2.5, 0., 2.5] {
        for dy in [-4., 4.] {
          let y = gate.project(person.yaw + dx, person.pitch + dy).unwrap()[1];
          top = top.min(y);
          bottom = bottom.max(y);
        }
      }
      let visible_height = (bottom - top) / (2. * gate.half_extent[1]);
      assert!((height - f64::from(visible_height)).abs() < 1e-6);
    }
    Ok(gate.project(subject[0], subject[1]))
  };
  let check = |p: Option<[f32; 2]>, expected: [f32; 2]| {
    let p = p.unwrap();
    assert!(
      p.into_iter()
        .zip(expected)
        .all(|(a, b)| (a - b).abs() < 0.001),
      "{p:?} != {expected:?}"
    );
  };
  check(
    point(Horizon::Locked, 12., -13., 0., [12., -13.])?,
    [0.5, 0.5],
  );
  check(point(Horizon::Body, 0., 0., 0., [90., 0.])?, [0.5, 0.5]);
  check(point(Horizon::Level, 0., 0., 0., [90., 0.])?, [0.5, 0.5]);
  check(point(Horizon::Locked, 0., 0., 0., [45., 0.])?, [1., 0.5]);
  check(
    point(Horizon::Locked, 0., 0., 90., [20., 0.])?,
    [0.5, 0.5 - 0.5 * 20_f32.to_radians().tan()],
  );
  check(
    point(Horizon::Locked, 179., 0., 0., [-179., 0.])?,
    [0.5 + 0.5 * 2_f32.to_radians().tan(), 0.5],
  );
  assert!(point(Horizon::Locked, 0., 0., 0., [180., 0.])?.is_none());
  Ok(())
}

#[test]
fn row_correction_uses_the_physical_ordinate_of_each_eye() -> Result<()> {
  let mut r = Renderer::new()?;
  let size = Size {
    width: 128,
    height: 128,
  };
  let ramp = (0..128)
    .flat_map(|y| (0..128).flat_map(move |x| [x * 2, y * 2, 0, 255]))
    .collect::<Vec<_>>();
  let eye = r.gpu().upload(size, &ramp)?;
  let pose = |degrees: f32| {
    let (s, c) = (degrees.to_radians() * 0.5).sin_cos();
    [c, 0., 0., s]
  };
  let draw = |r: &mut Renderer, yaw: f64, current, rows| {
    let mut p = shot();
    p.camera.yaw = yaw;
    p.camera.projection = Projection::Panorama(Panorama {
      horizon: Horizon::Locked,
      ..Default::default()
    });
    let c = Capture {
      current,
      ..capture()
    };
    let source = Input::dual_fisheye_with_readout(eye.clone(), eye.clone(), c, rows)?;
    let frame = r.render(&p, p.size, &mut |_, _| Ok(source.clone()))?;
    r.capture(&frame)
  };
  for yaw in [0., 180.] {
    let a = draw(&mut r, yaw, IDENTITY, None)?;
    let fixed = draw(&mut r, yaw, pose(12.), None)?;
    let corrected = draw(&mut r, yaw, IDENTITY, Some([pose(12.); 9]))?;
    let moving = draw(
      &mut r,
      yaw,
      IDENTITY,
      Some(std::array::from_fn(|i| pose(6. * (i as f32 - 4.)))),
    )?;
    for y in [4, 45, 86] {
      let x = |v: &review_render::Pixels| i32::from(v.pixel(80, y)[0]);
      assert!((x(&fixed) - x(&corrected)).abs() <= 1);
      assert!((x(&a) - x(&fixed)).abs() > 8);
      let delta = x(&moving) - x(&a);
      match y {
        45 => assert!(delta.abs() <= 1),
        4 => assert!(delta > 3, "{yaw} top {delta}"),
        _ => assert!(delta < -3, "{yaw} bottom {delta}"),
      }
    }
  }
  assert!(draw(&mut r, 0., IDENTITY, Some([[0.; 4]; 9])).is_err());
  Ok(())
}
