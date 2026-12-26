use review_core::{Camera, Panorama, PanoramaCorrection, PanoramaFollow, Projection, Size};

fn camera(fov: f64) -> Camera {
  Camera {
    projection: Projection::Panorama(Panorama {
      horizontal_fov: fov,
      ..Default::default()
    }),
    ..Default::default()
  }
}

#[test]
fn free_look_preserves_bearings_and_has_one_inverse_across_the_whole_picture() {
  let orientation = Panorama::rotation(179., -34., 27.);
  for fov in [1., 55., 80., 96., 110., 135., 150., 170.] {
    let map = camera(fov).panorama_mapping().unwrap();
    for gate in [
      Panorama::GATE,
      Size {
        width: 900,
        height: 1600,
      },
      Size {
        width: 1000,
        height: 1000,
      },
      Size {
        width: 2560,
        height: 720,
      },
    ] {
      let angles = map.angles(gate);
      assert!((angles.horizontal_fov - fov).abs() < 1e-10);
      assert!((0. ..180.).contains(&angles.vertical_fov));
      for i in -10..=10 {
        for j in -5..=5 {
          let offset = [
            f64::from(i) / 20.,
            f64::from(j) / 10. * f64::from(gate.height) / f64::from(gate.width),
          ];
          let ray = orientation.transform_vector3d(map.ray(offset));
          let yaw = ray.y.atan2(ray.x).to_degrees();
          let pitch = (-ray.z).atan2(ray.x.hypot(ray.y)).to_degrees();
          let plane = map.project(orientation.inverse(), yaw, pitch).unwrap();
          for k in 0..2 {
            assert!((plane[k] / (2. * map.half_width()) - offset[k]).abs() < 1e-10);
          }
        }
      }
    }
  }
}

#[test]
fn fixed_panini_is_independent_of_zoom_and_has_an_inverse_at_the_limits() {
  for fixed in [0., 0.2, 0.74, 1.] {
    let projection = PanoramaCorrection::Panini(fixed);
    for fov in [1., 60., 80., 96., 135., 160., 170.] {
      let map = projection.at_fov(fov);
      assert_eq!(map.compression(), fixed);
      for offset in [[-0.5, 0.5], [0., -0.27], [0.31, 0.11], [0.5, -0.7]] {
        let ray = map.ray(offset);
        let xy = map
          .project(
            Panorama::rotation(0., 0., 0.),
            ray.y.atan2(ray.x).to_degrees(),
            (-ray.z).atan2(ray.x.hypot(ray.y)).to_degrees(),
          )
          .unwrap();
        for i in 0..2 {
          assert!((xy[i] / (2. * map.half_width()) - offset[i]).abs() < 1e-10);
        }
      }
    }
  }
}

#[test]
fn zoom_out_never_reverses_at_the_center_or_sides_and_depends_only_on_effective_fov() {
  let view = PanoramaCorrection::Auto;
  let mut previous = [0.; 5];
  let mut last_d = 0.;
  for tenth in 10..=1700 {
    let fov = f64::from(tenth) * 0.1;
    let map = view.at_fov(fov);
    let mut adjusted = camera(96.);
    adjusted.zoom = 48_f64.to_radians().tan() / (0.5 * fov.to_radians()).tan();
    let other = adjusted.panorama_mapping().unwrap();
    assert!((other.half_width() - map.half_width()).abs() < 1e-12);
    assert!((other.compression() - map.compression()).abs() < 1e-12);
    let d = map.compression();
    assert!((last_d..=last_d + 0.0021).contains(&d));
    last_d = d;
    if fov <= 80. {
      assert_eq!(map, PanoramaCorrection::Perspective.at_fov(fov));
    } else if fov >= 135. {
      assert_eq!(d, 0.74);
    }
    for (before, offset) in previous.iter_mut().zip([
      [0.01, 0.],
      [0., 0.28],
      [0.25, 0.28],
      [0.49, 0.],
      [0.5, 0.28],
    ]) {
      let r = map.ray(offset);
      let distance = r.y.hypot(r.z).atan2(r.x);
      assert!(distance > *before && distance - *before < 0.002 || tenth == 10);
      *before = distance;
    }
  }
}

#[test]
fn wide_views_reduce_edge_stretch_independently_of_who_is_followed() {
  let wide = camera(136.);
  let original = PanoramaCorrection::Perspective.at_fov(136.);
  let corrected = wide.panorama_mapping().unwrap();
  let ratio = |map: review_core::PanoramaMapping| {
    let plane = |yaw, pitch| {
      map
        .project(Panorama::rotation(0., 0., 0.), yaw, pitch)
        .unwrap()
    };
    let center = plane(68., 0.);
    (plane(68.001, 0.)[0] - center[0]) / (plane(68., -0.001)[1] - center[1])
  };
  assert!(ratio(original) > 2.6);
  assert!((1.14..1.16).contains(&ratio(corrected)));
  assert!((78. ..79.).contains(&corrected.angles(Panorama::GATE).vertical_fov));
  for follow in [PanoramaFollow::Ahead, PanoramaFollow::Person(1)] {
    assert_eq!(
      wide.with_follow(Some(follow)).panorama_mapping(),
      Some(corrected)
    );
    assert_eq!(
      wide
        .with_follow(Some(follow))
        .with_correction(PanoramaCorrection::Perspective)
        .panorama_mapping(),
      Some(original)
    );
  }
}
