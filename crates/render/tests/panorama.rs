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
