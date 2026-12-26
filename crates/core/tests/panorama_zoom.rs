use review_core::*;
use std::sync::Arc;

fn tracked(count: usize, mut edit: impl FnMut(usize, &mut TrackedPerson)) -> PanoramaTracking {
  let frames = (0..count)
    .map(|i| {
      // The observation and its framing straddle the rear seam.
      let mut body = TrackedPerson {
        id: 1,
        yaw: -180.,
        pitch: 0.,
        width: 4.,
        height: 10.,
        aim_yaw: 180.,
        aim_pitch: 0.,
        visible: true,
      };
      edit(i, &mut body);
      FollowFrame {
        at: Time::millis(i as u64 * 200),
        heading: 0.,
        travel_yaw: None,
        yaw: 180.,
        pitch: 0.,
        leader: body.visible.then_some(body.id),
        people: vec![body],
      }
    })
    .collect();
  PanoramaTracking {
    span: Span {
      start: Time::ZERO,
      duration: Time::millis(count as u64 * 200),
    },
    frames,
    subjects: vec![],
    easing: Easing::Monotone,
  }
}

fn camera(follow: PanoramaFollow) -> Camera {
  Camera::default()
    .for_panorama(false)
    .with_follow(Some(follow))
    .with_auto_zoom(Some(PanoramaZoom::default()))
}
fn zoom(pass: &PanoramaTracking, cam: Camera, ms: u64) -> f64 {
  pass.camera_at(cam, Time::millis(ms)).unwrap().zoom
}

// A tiny person at the center is an independent scale reference. For
// perspective this ratio equals camera.zoom. A nonlinear lens must
// bound the visible movement rather than the underlying tangent.
fn visible_zoom(cam: Camera) -> f64 {
  let scale = |camera: Camera| {
    let map = camera.panorama_mapping().unwrap();
    let p = map
      .project(Panorama::rotation(0., 0., 0.), 0., -1.)
      .unwrap();
    p[1] / map.half_width()
  };
  scale(cam) / scale(Camera { zoom: 1., ..cam })
}

fn near(a: f64, b: f64) {
  assert!((a - b).abs() < 1e-8, "{a} != {b}");
}

fn quicker(cam: Camera) -> Camera {
  let config = cam.panorama().unwrap().auto_zoom.unwrap();
  cam.with_auto_zoom(Some(PanoramaZoom {
    response: ZoomResponse::Quick,
    ..config
  }))
}

#[test]
fn a_subject_keeps_the_requested_height_when_the_lens_changes_projection() {
  let pass = tracked(10, |_, body| body.height = 18.);
  let configs = [
    PanoramaCorrection::Auto,
    PanoramaCorrection::Perspective,
    PanoramaCorrection::Panini(0.58),
    PanoramaCorrection::Auto,
  ];
  let mut zooms = vec![];
  for correction in configs {
    let cam = camera(PanoramaFollow::Person(1)).with_correction(correction);
    let resolved = pass.camera_at(cam, Time::ZERO).unwrap();
    near(screen_height(resolved, pass.frames[0].people[0]), 0.225);
    zooms.push(resolved.zoom);
  }
  assert_ne!(zooms[0], zooms[1]);
  assert_ne!(zooms[1], zooms[2]);
  assert_eq!(zooms[0], zooms[3]);
}

#[test]
fn a_quick_response_requires_an_explicit_lens_choice() {
  use serde_json::{from_value, json, to_value};
  let defaults = PanoramaZoom::default();
  assert_eq!(defaults.response, ZoomResponse::Smooth);
  for request in [json!({}), json!({"response":"smooth"})] {
    assert_eq!(from_value::<PanoramaZoom>(request).unwrap(), defaults);
  }
  assert_eq!(
    to_value(defaults).unwrap(),
    json!({"target_height":0.225, "min_fov":35., "max_fov":148.})
  );
  let requested = from_value::<PanoramaZoom>(json!({"response":"quick"})).unwrap();
  assert_eq!(requested.response, ZoomResponse::Quick);
  assert_eq!(to_value(requested).unwrap()["response"], "quick");
  assert!(from_value::<PanoramaZoom>(json!({"response":"instant"})).is_err());
}

#[test]
fn a_quick_lens_follows_a_close_pass_with_one_pull_and_one_push() {
  for rule in [PanoramaCorrection::Perspective, PanoramaCorrection::Auto] {
    close_pass(rule);
  }
}

fn close_pass(rule: PanoramaCorrection) {
  let pass = tracked(91, |i, body| {
    let u = (1. - (i as f64 - 45.).abs() / 20.).max(0.);
    body.height = 7. * (1.28 * u).exp();
    body.width = 0.4 * body.height;
  });
  let smooth = camera(PanoramaFollow::Person(1)).with_correction(rule);
  let quick = quicker(smooth);
  let errors = |cam| {
    let mut in_band = 0;
    let mut error = 0.;
    for f in &pass.frames[21..=69] {
      let lens = pass.camera_at(cam, f.at).unwrap();
      let height = screen_height(lens, f.people[0]);
      in_band += usize::from((0.2..=0.25).contains(&height));
      error += (height - 0.225).abs();
    }
    (in_band, error)
  };
  let original = errors(smooth);
  let fit = errors(quick);
  assert!(
    fit.0 > original.0 + 15 && fit.1 < original.1 * 0.65,
    "{fit:?} {original:?}"
  );
  assert_eq!(original, errors(smooth));
  let z: Vec<_> = (0..=540)
    .map(|i| {
      let at = Time::new(i, 30).unwrap();
      let a = pass.camera_at(smooth, at).unwrap();
      let b = pass.camera_at(quick, at).unwrap();
      assert_eq!((a.yaw, a.pitch, a.roll), (b.yaw, b.pitch, b.roll));
      let fov = b.panorama().unwrap().fov_at(b.zoom);
      assert!((34.99..148.01).contains(&fov));
      b.zoom
    })
    .collect();
  let turn = z
    .iter()
    .enumerate()
    .min_by(|a, b| a.1.total_cmp(b.1))
    .unwrap()
    .0;
  assert!((252..=288).contains(&turn), "{turn}");
  assert!(z[..=turn].windows(2).all(|a| a[0] >= a[1] - 1e-8));
  assert!(z[turn..].windows(2).all(|a| a[0] <= a[1] + 1e-8));
  let scale: Vec<_> = z
    .iter()
    .map(|&zoom| visible_zoom(Camera { zoom, ..quick }))
    .collect();
  assert!(scale.windows(2).all(|a| (a[1] / a[0]).ln().abs() < 0.015));
  if rule == PanoramaCorrection::Perspective {
    assert!(z.windows(2).all(|a| (a[1] / a[0]).ln().abs() < 0.015));
  }
  for i in (0..z.len()).rev() {
    near(
      z[i],
      pass
        .camera_at(quick, Time::new(i as u64, 30).unwrap())
        .unwrap()
        .zoom,
    );
  }
}

#[test]
fn a_quick_lens_does_not_chase_a_smaller_box_mid_approach() {
  let pass = tracked(131, |i, p| {
    p.height = match i {
      0..=19 => 12.,
      20..=44 => 29.,
      45..=57 => 21.,
      58..=95 => 48.,
      _ => 14.,
    };
  });
  let cam = quicker(camera(PanoramaFollow::Person(1)));
  let path: Vec<_> = (0..=26000)
    .step_by(40)
    .map(|ms| zoom(&pass, cam, ms))
    .collect();
  assert!(path[0] > path[400] * 3.);
  assert!(path[650] > path[400] * 2.);
  assert!(path[..=400].windows(2).all(|w| w[0] + 1e-8 >= w[1]));
  assert!(path[400..].windows(2).all(|w| w[0] <= w[1] + 1e-8));
}

#[test]
fn projected_height_drives_the_actual_gate_across_the_seam() {
  let pass = tracked(10, |_, p| p.height = 20.);
  let cfg = PanoramaZoom {
    target_height: 0.25,
    min_fov: 10.,
    max_fov: 140.,
    ..Default::default()
  };
  let cam = camera(PanoramaFollow::Person(1))
    .with_auto_zoom(Some(cfg))
    .with_correction(PanoramaCorrection::Perspective);
  let focal = (48_f64.to_radians()).tan();
  for (width, height) in [(1920, 1080), (320, 180), (1080, 1920), (720, 720)] {
    let gate = Size { width, height };
    let picture = pass.camera_in(cam, Time::millis(400), gate).unwrap();
    let h = 10_f64.to_radians().tan() / 2_f64.to_radians().cos();
    let fraction = picture.zoom / focal * h * f64::from(width) / f64::from(height);
    near(fraction, 0.25);
    assert_eq!(picture.yaw, 180.);
    assert_eq!(
      pass.camera_in(picture, Time::millis(400), gate),
      Some(picture)
    );
  }
  let rolled = Camera { roll: 90., ..cam };
  let fitted = pass.camera_at(rolled, Time::ZERO).unwrap();
  assert!(fitted.zoom > zoom(&pass, cam, 0));
  near(fitted.roll, 90.);
}

fn screen_height(cam: Camera, body: TrackedPerson) -> f64 {
  let (w, h) = (body.width.to_radians() / 2., body.height.to_radians() / 2.);
  let map = cam.panorama_mapping().unwrap();
  h.tan() / (w.cos() + map.compression()) * (16. / 9.) / map.half_width()
}

#[test]
fn the_default_lens_reaches_a_distant_skier_and_keeps_the_turn_in_view() {
  let pass = tracked(140, |i, p| {
    p.height = 9. - 0.14 * (i as f64 - 20.).clamp(0., 35.);
    p.width = 0.4 * p.height;
  });
  for follow in [PanoramaFollow::Ahead, PanoramaFollow::Person(1)] {
    let cam = camera(follow);
    for frame in &pass.frames[75..] {
      let picture = pass.camera_at(cam, frame.at).unwrap();
      let height = screen_height(picture, frame.people[0]);
      assert!((0.20..=0.25).contains(&height), "{height}");
      assert!(picture.panorama().unwrap().fov_at(picture.zoom) >= 34.99);
    }
  }
}

#[test]
fn a_crouch_and_oscillating_bounds_do_not_make_the_lens_breathe() {
  let pass = tracked(70, |i, p| {
    p.height = match i {
      18..=19 => 4.,
      27 => 21.,
      i if i % 2 == 0 => 9.8,
      _ => 10.2,
    };
  });
  for follow in [PanoramaFollow::Ahead, PanoramaFollow::Person(1)] {
    let cam = camera(follow);
    for lens in [cam, quicker(cam)] {
      let first = zoom(&pass, lens, 0);
      assert!(first > 1.);
      for ms in (0..13800).step_by(33) {
        near(zoom(&pass, lens, ms), first);
      }
    }
  }
}

#[test]
fn a_single_bad_scale_estimate_cannot_drive_a_long_push_and_pull() {
  let pass = tracked(66, |i, p| {
    if i == 32 {
      p.height = 100.;
      p.width = 78.;
    }
  });
  let cam = camera(PanoramaFollow::Person(1));
  let baseline = zoom(&pass, cam, 0);
  assert!(baseline > 1.5);
  assert_eq!(
    pass.sample(Time::millis(6400)).unwrap().people[0].height,
    100.
  );
  for ms in (0..13000).step_by(50) {
    near(zoom(&pass, cam, ms), baseline);
  }
}

#[test]
fn sustained_distance_changes_ease_both_ways_without_jumps() {
  for rule in [PanoramaCorrection::Perspective, PanoramaCorrection::Auto] {
    change_distance(rule);
  }
}

fn change_distance(rule: PanoramaCorrection) {
  let pass = tracked(151, |i, p| {
    p.height = match i {
      0..=20 | 131.. => 25.,
      21..=55 => 25. - (i as f64 - 20.) * 0.6,
      56..=95 => 4.,
      _ => 4. + (i as f64 - 95.) * 0.6,
    }
  });
  let cam = camera(PanoramaFollow::Ahead).with_correction(rule);
  let limits = cam.panorama().unwrap().auto_zoom.unwrap();
  let z: Vec<_> = (0..=900)
    .map(|i| pass.camera_at(cam, Time::new(i, 30).unwrap()).unwrap().zoom)
    .collect();
  assert!(z[450] > z[0] * 2.4);
  near(z[0], z[900]);
  assert!(z[..450].windows(2).all(|w| w[0] <= w[1] + 1e-8));
  assert!(z[450..].windows(2).all(|w| w[0] + 1e-8 >= w[1]));
  for i in (0..z.len()).rev() {
    let p = pass
      .camera_at(cam, Time::new(i as u64, 30).unwrap())
      .unwrap();
    near(z[i], p.zoom);
    let fov = p.panorama().unwrap().fov_at(z[i]);
    assert!((limits.min_fov - 1e-7..=limits.max_fov + 1e-7).contains(&fov));
    if i > 0 {
      let previous = visible_zoom(Camera {
        zoom: z[i - 1],
        ..cam
      });
      assert!((visible_zoom(p) / previous).ln().abs() < 0.0075);
      if rule == PanoramaCorrection::Perspective {
        assert!((z[i] / z[i - 1]).ln().abs() < 0.0075);
      }
    }
  }
}

#[test]
fn missed_leaders_do_not_cause_an_unnecessary_pullback() {
  let pass = tracked(140, |i, p| {
    p.height = 5.;
    p.visible = !matches!(i, 0..=4 | 48..=60 | 135..);
  });
  let cam = camera(PanoramaFollow::Ahead);
  let baseline = zoom(&pass, cam, 5000);
  assert!(baseline > 3.);
  for ms in (0..28000).step_by(33) {
    near(zoom(&pass, cam, ms), baseline);
  }
}

#[test]
fn a_long_empty_run_widens_then_prepares_for_the_next_skier() {
  for rule in [PanoramaCorrection::Perspective, PanoramaCorrection::Auto] {
    empty_run(rule);
  }
}

fn empty_run(rule: PanoramaCorrection) {
  let pass = tracked(220, |i, p| {
    p.height = 5.;
    p.visible = !(50..=159).contains(&i);
  });
  let cam = camera(PanoramaFollow::Ahead).with_correction(rule);
  let baseline = zoom(&pass, cam, 8000);
  let open = visible_zoom(pass.camera_at(cam, Time::seconds(21)).unwrap());
  assert!((1.0..1.15).contains(&open), "{open}");
  assert!(zoom(&pass, cam, 32000) > 0.9 * baseline);
  let sampled: Vec<_> = (0..44000)
    .step_by(50)
    .map(|t| zoom(&pass, cam, t))
    .collect();
  assert!(sampled[..=420].windows(2).all(|p| p[1] < p[0] + 1e-8));
  assert!(sampled[420..].windows(2).all(|p| p[1] > p[0] - 1e-8));
}

#[test]
fn a_long_loss_holds_the_lens_and_does_not_follow_a_foreground_rider() {
  let mut pass = tracked(90, |i, p| {
    p.visible = !(28..=55).contains(&i);
    if i >= 56 {
      p.height = 28.;
    }
  });
  for f in &mut Arc::make_mut(&mut pass.frames)[28..=55] {
    let near = TrackedPerson {
      id: 2,
      height: 37.,
      visible: true,
      ..f.people[0]
    };
    f.leader = Some(2);
    f.people.push(near);
  }
  let lock = camera(PanoramaFollow::Person(1));
  for lens in [lock, quicker(lock)] {
    let held = zoom(&pass, lens, 5400);
    for ms in (5400..11200).rev().step_by(63) {
      near(zoom(&pass, lens, ms), held);
    }
    assert!(zoom(&pass, camera(PanoramaFollow::Ahead), 8000) < held);
    assert!(zoom(&pass, lens, 17000) < held);
  }
  // The last observation is at 17.8 s. The lens still eases until then.
  near(zoom(&pass, lock, 17800), zoom(&pass, lock, 32000));
  assert!(
    pass
      .camera_at(lock, Time::seconds(32))
      .unwrap()
      .panorama()
      .unwrap()
      .auto_zoom
      .is_some()
  );
  let outside = pass
    .camera_at(camera(PanoramaFollow::Ahead), Time::seconds(32))
    .unwrap();
  assert_eq!(outside.zoom, 1.);
  assert_eq!(outside.panorama().unwrap().auto_zoom, None);
}

#[test]
fn a_changed_pass_or_reviewed_group_replaces_only_its_own_zoom_curve() {
  let mut pass = tracked(100, |i, p| {
    if i >= 50 {
      p.id = 9;
      p.height = 26.;
    }
  });
  let cam = camera(PanoramaFollow::Person(1));
  let older = pass.clone();
  let before = zoom(&pass, cam, 19000);
  pass.subjects = vec![vec![1, 9]];
  let joined = zoom(&pass, cam, 19000);
  assert!(joined < before * 0.55);
  near(
    zoom(&pass, camera(PanoramaFollow::Person(9)), 19000),
    joined,
  );
  near(zoom(&older, cam, 19000), before);
  for f in Arc::make_mut(&mut pass.frames) {
    f.people[0].height = 6.;
  }
  assert!(zoom(&pass, cam, 19000) > before);
  near(zoom(&older, cam, 19000), before);
  let narrow = PanoramaZoom {
    min_fov: 72.,
    ..Default::default()
  };
  let lens = cam.with_auto_zoom(Some(narrow));
  near(
    lens.panorama().unwrap().fov_at(zoom(&pass, lens, 19000)),
    72.,
  );
}

#[test]
fn a_distant_next_leader_does_not_pull_in_on_an_approaching_skier() {
  let pass = tracked(100, |i, p| match i {
    0..=29 => p.height = 14.,
    30..=44 => p.height = 9. + (i - 30) as f64 * 3. / 14.,
    _ => {
      p.id = 2;
      p.height = 4.;
    }
  });
  let cam = camera(PanoramaFollow::Ahead);
  for frame in &pass.frames[34..=42] {
    let picture = pass.camera_at(cam, frame.at).unwrap();
    let height = screen_height(picture, frame.people[0]);
    assert!((0.18..=0.28).contains(&height), "{height}");
  }
  // The push should still happen once, smoothly, for the next leader.
  let mut last = zoom(&pass, cam, 8600);
  for t in (8633..19000).step_by(33) {
    let z = zoom(&pass, cam, t);
    assert!(z >= last - 1e-8 && (z / last).ln() < 0.0075);
    last = z;
  }
  assert!(last > 3.4);
}

#[test]
fn lead_changes_widen_in_advance_and_a_short_loss_does_not_zoom_out() {
  let mut pass = tracked(100, |i, p| {
    if (39..=52).contains(&i) {
      p.id = 2;
      p.yaw = 218.;
    }
  });
  let ahead = camera(PanoramaFollow::Ahead);
  assert!(zoom(&pass, ahead, 7000) < zoom(&pass, ahead, 0));
  let z = zoom(&pass, ahead, 7800);
  let right = 40_f64.to_radians().tan() * z / 48_f64.to_radians().tan();
  assert!(right < 0.94, "{right}");
  for f in Arc::make_mut(&mut pass.frames) {
    f.people[0].id = 1;
    f.people[0].yaw = 180.;
    f.leader = Some(1);
  }
  for f in &mut Arc::make_mut(&mut pass.frames)[12..=16] {
    f.leader = None;
    f.people.clear();
  }
  near(zoom(&pass, ahead, 0), zoom(&pass, ahead, 2800));
  for f in Arc::make_mut(&mut pass.frames) {
    f.leader = None;
  }
  near(zoom(&pass, ahead, 9000), 1.);
}
