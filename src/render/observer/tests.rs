use super::*;
use crate::scene::Pose;
use geometry::{ASPECT, GATE, gate, line, xy};

fn close<const N: usize>(a: [f32; N], b: [f32; N]) {
  assert!(
    a.iter().zip(b).all(|(l, r)| (*l - r).abs() < 0.00002),
    "{a:?} versus {b:?}"
  );
}

#[test]
fn camera_ray_round_trip_matches_the_renderers_rotated_world_plane() {
  let camera = Camera {
    x: 0.08,
    y: 0.98,
    rotation: [-35., 18., -20.],
    z: 1.4,
    zoom: 1.7,
    ..Default::default()
  };
  let plane = Pose {
    x: 0.2,
    y: 0.8,
    z: 0.03,
    rotation: [-25., 80., 32.],
    width: 1.7,
    height: 0.6,
    ..Default::default()
  };
  let projected = plane.project(camera, true, ASPECT);
  let neutral = plane.project(Camera::default(), true, ASPECT);
  for (p, n) in projected.corners.into_iter().zip(neutral.corners) {
    let xyz = Camera::default().world_point(n, ASPECT);
    close(camera.clip_point(xyz, ASPECT), p);
    close(camera.world_point(p, ASPECT), xyz);
  }
  for (p, g) in gate(camera, 2.).into_iter().zip(GATE) {
    let actual = xy(camera.clip_point(p, ASPECT)).unwrap();
    close(actual, xy(g).unwrap());
  }
}

#[test]
fn canvas_gate_preserves_the_real_crop_roll_and_fit_for_portrait_and_wide_sources() {
  for aspect in [0.5625, 1., 16. / 9., 2.5] {
    let crop = crate::compositor::Camera {
      center_x: 0.42,
      center_y: 0.63,
      zoom: 2.8,
      roll_deg: 21.,
    }
    .constrained(aspect);
    let [w, h] = geometry::fit(aspect);
    let c = v1_camera(crop, aspect);
    let s = Space::new(
      c,
      true,
      Lens {
        perspective: Perspective::Canvas,
        ..Default::default()
      },
      &Orbit::default(),
    );
    let corners = crop.corners(aspect);
    let projected = s.plane(Pose::default(), false, 1.);
    for (i, p) in gate(c, 1.).into_iter().enumerate() {
      let [x, y] = corners[[0, 1, 3, 2][i]];
      // The gate includes the letterbox. Only the fitted aperture maps to
      // source pixels, exactly as in the compositor's sampling shader.
      let [u, v, _, _] = GATE[i];
      let image = c.world_point([u * w, v * h, 0.01, 1.], ASPECT);
      close(
        image,
        [0.5 + (x as f32 - 0.5) * w, 0.5 + (y as f32 - 0.5) * h, 0.],
      );
      close(projected.corners[i], s.point(p));
    }
  }
}

#[test]
fn scene_orbit_preserves_true_world_geometry_and_spreads_only_camera_locked_layers() {
  let c = Camera {
    z: 1.5,
    rotation: [6., 9., 0.],
    zoom: 1.3,
    ..Default::default()
  };
  let s = Space::new(
    c,
    false,
    Lens {
      perspective: Perspective::Scene,
      ..Default::default()
    },
    &Orbit::default(),
  );
  let p = Pose {
    z: 0.2,
    rotation: [0., 15., 0.],
    ..Default::default()
  };
  let first = s.plane(p, true, 0.3);
  assert_eq!(first.corners, s.plane(p, true, 1.4).corners);
  assert_ne!(
    s.plane(p, false, 0.3).corners,
    s.plane(p, false, 1.4).corners
  );
  for (g, o) in p
    .project(c, true, ASPECT)
    .corners
    .into_iter()
    .zip(first.corners)
  {
    close(s.point(c.world_point(g, ASPECT)), o);
  }
}

#[test]
fn guide_edges_are_clipped_before_projection() {
  assert!(line([1., 0., 0., -1.], [-1., 0., 0., -2.]).is_none());
  let [a, b] = line([-2., 0., 0., 1.], [3., 0., 0., 1.]).unwrap();
  close(a, [0., 0.5]);
  close(b, [1., 0.5]);
  let [a, b] = line([-0.08, 0.1, 0., -0.8], [0., 0., 0., 1.]).unwrap();
  assert!(
    a.into_iter()
      .chain(b)
      .all(|x| x.is_finite() && (-0.00001..1.00001).contains(&x))
  );
}

#[test]
fn a_camera_returning_to_neutral_keeps_its_stage_until_the_cut() {
  let neutral = Camera::default();
  let mut stage = Stage::default();
  for (time_ms, z) in [(100, 1.), (200, -3.), (300, 1.)] {
    stage.camera_keys.push(crate::scene::CameraKey {
      time_ms,
      camera: Camera { z, ..neutral },
    });
  }
  assert!(ShotSpace::source_space(&stage, 0..100));
  assert!(!ShotSpace::source_space(&stage, 100..400));
  assert!(!ShotSpace::source_space(&stage, 250..300));
  assert!(ShotSpace::source_space(&stage, 400..500));
}

#[test]
fn zoom_only_shots_show_the_endpoint_framing_even_when_the_center_stays_put() {
  let draw = |perspective, flat, zoom, end| {
    let camera = Camera {
      zoom,
      ..Default::default()
    };
    let shot = ShotSpace {
      at: 500,
      row: 0,
      camera,
      flat,
      source_space: flat,
      aspect: 16. / 9.,
      reveal: false,
      screen_slots: Vec::new(),
      path: vec![
        Camera::default(),
        Camera {
          zoom: end,
          ..Default::default()
        },
      ],
      orbit: Orbit::default(),
    };
    let lens = Lens {
      perspective,
      ..Default::default()
    };
    Drawing::new(&Space::new(camera, flat, lens, &shot.orbit), &shot)
  };
  let count = |d: &Drawing, ink| d.lines.iter().filter(|l| l.ink == ink).count();
  for perspective in [Perspective::Canvas, Perspective::Scene] {
    let d = draw(perspective, true, 1.5, 2.);
    assert_eq!(count(&d, Ink::Motion), 0);
    assert_eq!(count(&d, Ink::Start), 8);
    assert_eq!(count(&d, Ink::End), 8);
    assert_eq!(count(&d, Ink::Frame), 4);
    let d = draw(perspective, true, 1., 2.);
    assert_eq!(count(&d, Ink::Start), 0);
    assert_eq!(count(&d, Ink::End), 8);
    let d = draw(perspective, true, 1., 1.);
    assert_eq!(count(&d, Ink::Start) + count(&d, Ink::End), 0);
  }
  let d = draw(Perspective::Canvas, false, 1.5, 2.);
  assert_eq!(count(&d, Ink::Start) + count(&d, Ink::End), 0);
}
