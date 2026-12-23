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
