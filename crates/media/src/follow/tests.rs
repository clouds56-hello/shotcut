use super::*;
use review_core::{Camera, PanoramaFollow, PanoramaTracking, Span};

fn skier(yaw: f64, color: [u8; 3]) -> Detection {
  Detection {
    yaw,
    pitch: -10.,
    width: 4.,
    height: 10.,
    score: 0.8,
    color,
  }
}

fn take(n: usize, mut f: impl FnMut(usize) -> (f64, Vec<Detection>)) -> PanoramaTracking {
  let samples: Vec<_> = (0..n)
    .map(|i| {
      let (heading, people) = f(i);
      Observation {
        at: Time::millis(i as u64 * 200),
        heading,
        people,
      }
    })
    .collect();
  let span = Span {
    start: Time::ZERO,
    duration: Time::millis(n as u64 * 200),
  };
  framing::direct(
    span,
    framing::people(&samples, 0.2),
    0.2,
    &vec![None; samples.len()],
    None,
  )
}

#[test]
fn a_crossing_and_a_short_miss_do_not_exchange_people() {
  let pass = take(30, |i| {
    let mut bodies = vec![skier(29. - i as f64, [27, 85, 190])];
    if !(13..=15).contains(&i) {
      bodies.push(skier(i as f64, [177; 3]));
    }
    if i % 2 == 1 {
      bodies.reverse();
    }
    ((i as f64 * 2.).sin() * 4., bodies)
  });
  let id = pass.frames[0].leader.unwrap();
  for (i, f) in pass.frames.iter().enumerate() {
    if (14..=15).contains(&i) {
      // The foreground rider covers the predicted position at these
      // two instants. Do not offer a second region or change subjects.
      assert_eq!(f.leader, None);
      assert_eq!(f.people.len(), 1);
      assert_ne!(f.people[0].id, id);
      let frame = pass.sample(f.at).unwrap();
      let hidden = frame.people.iter().find(|p| p.id == id).unwrap();
      assert!(!hidden.visible);
      assert!((hidden.aim_yaw - i as f64).abs() < 0.01);
    } else {
      let p = f.people.iter().find(|p| p.id == id).unwrap();
      assert!(p.visible && (p.yaw - i as f64).abs() < 0.01);
      assert_eq!(f.leader, Some(id));
    }
    assert!((f.yaw - i as f64).abs() < 2.);
  }
}

#[test]
fn a_turn_near_the_rear_seam_ignores_the_mount_and_an_isolated_outlier() {
  let pass = take(45, |i| {
    let turn = 164. + i as f64 * 0.7;
    let jitter = if i % 2 == 0 { 1. } else { -1. };
    let mut mount = skier(turn + 110., [60; 3]);
    mount.height = 50.;
    let mut people = vec![mount, skier(delta(0., turn + jitter), [140; 3])];
    if i == 21 {
      people.push(skier(turn - 13., [30; 3]));
    }
    (turn + 20. * jitter, people)
  });
  let id = pass.frames[0].leader.unwrap();
  for (i, f) in pass.frames.iter().enumerate() {
    assert_eq!(f.leader, Some(id));
    assert_eq!(f.people.len(), 2);
    assert!(delta(f.yaw, 164. + i as f64 * 0.7).abs() < 2.);
    if i > 0 {
      assert!(delta(pass.frames[i - 1].yaw, f.yaw).abs() < 1.1);
    }
  }
}

#[test]
fn a_missing_selection_holds_while_auto_can_follow_someone_else() {
  let pass = take(45, |i| {
    let people = if i < 10 {
      vec![skier(39., [140; 3])]
    } else {
      vec![]
    };
    (0., people)
  });
  let id = pass.frames[3].people[0].id;
  let cam = Camera::default()
    .for_panorama(false)
    .with_follow(Some(PanoramaFollow::Person(id)));
  for i in [5, 44, 10, 7, 23] {
    let aim = pass.camera_at(cam, pass.frames[i].at).unwrap();
    assert!((aim.yaw - 39.).abs() < 1e-6);
    assert_eq!(
      aim.panorama().unwrap().follow,
      Some(PanoramaFollow::Person(id))
    );
  }
  assert!(pass.frames[10..].iter().all(|f| f.people.is_empty()));
  assert!(pass.frames[44].yaw.abs() < 1e-6);
}

#[test]
fn a_blank_run_suppresses_pole_shake_without_inventing_a_subject() {
  let pass = take(70, |i| (if i % 2 == 0 { 25. } else { -25. }, vec![]));
  for f in &pass.frames[8..62] {
    assert!(f.leader.is_none() && f.people.is_empty());
    assert!(f.yaw.abs() < 0.1);
  }
  let ray = ray(0.5, 0.5, PITCH, FOV);
  assert!(ray[0].abs() < 1e-8 && (ray[1] - PITCH).abs() < 1e-8);
}

#[test]
fn rotating_the_mount_cannot_discard_a_skier_still_travelling_downhill() {
  let pass = take(95, |i| {
    let turn = ((i as f64 - 16.) * 14.).clamp(0., 182.);
    let yaw = 174. + i as f64 * 0.16;
    (174. + turn, vec![skier(delta(0., yaw), [120; 3])])
  });
  let id = pass.frames[0].leader.unwrap();
  assert_eq!(pass.easing, review_core::Easing::Monotone);
  for (i, f) in pass.frames.iter().enumerate() {
    assert_eq!(f.leader, Some(id));
    assert!(delta(f.yaw, 174. + i as f64 * 0.16).abs() < 1.);
  }
}

#[test]
fn a_skier_passing_behind_the_mount_does_not_lock_the_automatic_camera() {
  let pass = take(65, |i| {
    let angle = ((i as f64 - 10.) * 4.).clamp(0., 150.);
    (0., vec![skier(angle, [60; 3])])
  });
  assert!(pass.frames[0].leader.is_some());
  assert!(pass.frames[42..].iter().all(|f| f.leader.is_none()));
  assert!(pass.frames[62].yaw.abs() < 1.);
}

#[test]
fn travel_beats_a_backwards_mount_but_never_overrides_an_explicit_pick() {
  let n = 64;
  let old = take(n, |i| {
    let progress = i as f64 * 0.25;
    (
      progress,
      vec![
        skier(progress, [180; 3]),
        skier(178. + progress, [10, 90, 160]),
      ],
    )
  });
  let back = old.frames[0].leader.unwrap();
  let front = old.frames[0]
    .people
    .iter()
    .find(|p| p.id != back)
    .unwrap()
    .id;
  let mut frames = old.frames.to_vec();
  // A prior pass can have nonconsecutive IDs or a stored release.
  for frame in &mut frames {
    for p in &mut frame.people {
      p.id += 70;
    }
    frame.leader = None;
  }
  let movement: Vec<_> = (0..n)
    .map(|i| {
      Some(travel::Motion {
        heading: delta(0., 178. + i as f64 * 0.25),
        strength: 0.8,
      })
    })
    .collect();
  let new = framing::direct(old.span, frames, 0.2, &movement, None);
  let camera = Camera::default().for_panorama(false);
  for i in [0, 2, 22, 28, 45, 63, 1] {
    let f = &new.frames[i];
    assert_eq!(f.leader, Some(front + 70));
    assert!(delta(f.travel_yaw.unwrap(), f.yaw).abs() < 2.);
    assert!(delta(f.heading, f.yaw).abs() > 170.);
    let picked = new
      .camera_at(
        camera.with_follow(Some(PanoramaFollow::Person(back + 70))),
        f.at,
      )
      .unwrap();
    assert!(delta(f.heading, picked.yaw).abs() < 1.);
    assert_eq!(
      picked.panorama().unwrap().follow,
      Some(PanoramaFollow::Person(back + 70))
    );
  }
}

#[test]
fn an_empty_run_stays_downhill_when_the_only_person_is_behind() {
  let old = take(35, |i| (170. + i as f64 * 0.3, vec![skier(179., [60; 3])]));
  let travel = vec![
    Some(travel::Motion {
      heading: 7.,
      strength: 0.7
    });
    old.frames.len()
  ];
  let new = framing::direct(old.span, old.frames.to_vec(), 0.2, &travel, None);
  assert!(
    new
      .frames
      .iter()
      .all(|f| f.leader.is_none() && (f.yaw - 7.).abs() < 1e-6)
  );
  assert_eq!(new.frames[5].people, old.frames[5].people);
}

#[test]
fn fitting_a_large_nearby_skier_leaves_headroom_but_does_not_shift_a_distant_one() {
  let pass = take(40, |i| {
    let mut near = skier(-44., [88; 3]);
    near.height = if i == 21 { 28. } else { 54. };
    near.pitch = -19.;
    (0., vec![near, skier(3., [130; 3])])
  });
  for f in pass.frames.iter() {
    let close = f.people.iter().find(|p| p.height > 24.).unwrap();
    assert_eq!(close.pitch, -19.);
    assert!((5.8..=8.1).contains(&(close.aim_pitch - close.pitch)));
    let other = f.people.iter().find(|p| p.id != close.id).unwrap();
    assert_eq!(other.aim_pitch, other.pitch);
    assert_eq!(f.leader, Some(other.id));
  }
}

#[test]
fn an_overhead_turn_slows_azimuth_while_preserving_the_original_bounds() {
  let paths = |pitch| {
    let mut line: Vec<_> = (0..35)
      .map(|i| {
        let yaw = if i < 17 { 145. } else { -128. };
        review_core::TrackedPerson {
          id: 12,
          visible: true,
          pitch,
          yaw,
          width: 32.,
          height: 26.,
          aim_yaw: 0.,
          aim_pitch: 0.,
        }
      })
      .collect();
    framing::fit_person(&mut line, 0.2);
    let max = line
      .windows(2)
      .map(|p| (p[0].aim_yaw - p[1].aim_yaw).abs())
      .fold(0_f64, f64::max);
    (line, max)
  };
  let (level, fast) = paths(-15.);
  let (down, soft) = paths(-68.);
  assert!(soft < 0.80 * fast);
  assert_eq!(down[17].yaw, level[17].yaw);
  assert_eq!(down[17].pitch, -68.);
  assert!(down.windows(2).all(|w| w[1].aim_yaw >= w[0].aim_yaw - 1e-8));
  assert!(delta(-128., down.last().unwrap().aim_yaw).abs() < 1e-6);
}

fn downhill(pass: &PanoramaTracking) -> PanoramaTracking {
  let course = vec![
    Some(travel::Motion {
      heading: 0.,
      strength: 0.8
    });
    pass.frames.len()
  ];
  framing::direct(pass.span, pass.frames.to_vec(), 0.2, &course, Some(pass))
}

#[test]
fn prefer_a_sustained_skier_to_a_rider_who_crosses_the_course() {
  let pass = take(30, |i| {
    let crossing = skier((i as f64 * 13.).min(150.), [193; 3]);
    let along = skier(17., [10, 70, 140]);
    (0., vec![crossing, along])
  });
  let direct = downhill(&pass);
  let picked = pass.frames[0].people[0].id;
  let skier = pass.frames[0].people[1].id;
  let camera = Camera::default()
    .for_panorama(false)
    .with_follow(Some(PanoramaFollow::Person(picked)));
  for f in direct.frames.iter() {
    assert_eq!(f.leader, Some(skier));
    assert!((f.yaw - 17.).abs() < 0.1);
  }
  assert!(direct.camera_at(camera, Time::seconds(4)).unwrap().yaw > 140.);
}

#[test]
fn reusing_subjects_survives_a_short_size_dip_and_a_change_of_local_number() {
  let mut pass = take(38, |_| {
    (0., vec![skier(1., [150; 3]), skier(-25., [120, 60, 10])])
  });
  let old = pass.frames[0].people[0].id;
  let next = 93;
  pass.subjects = vec![vec![old, next]];
  for (i, f) in std::sync::Arc::make_mut(&mut pass.frames)
    .iter_mut()
    .enumerate()
  {
    f.people[0].height = if i == 10 { 2.35 } else { 4. };
    if i >= 11 {
      f.people[0].id = next;
      f.leader = Some(next);
    }
  }
  let result = downhill(&pass);
  assert_eq!(result.subjects, pass.subjects);
  for (i, f) in result.frames.iter().enumerate() {
    assert_eq!(f.people, pass.frames[i].people);
    assert_eq!(f.leader, Some(if i < 11 { old } else { next }));
    assert_eq!(result.sample(f.at).unwrap().leader, Some(old));
  }
}

#[test]
fn a_travel_update_preserves_manual_precision_and_the_chosen_curve() {
  let mut original = take(25, |_| (42.718, vec![skier(9., [66; 3])]));
  original.easing = review_core::Easing::Linear;
  for f in std::sync::Arc::make_mut(&mut original.frames) {
    f.heading += 0.00013;
    let p = &mut f.people[0];
    p.width = 4.80041;
    p.height = 9.87654;
    p.pitch = -5.40372;
    p.yaw = 8.92371;
    p.aim_yaw = 9.12345;
    p.aim_pitch = -7.83991;
  }
  let updated = downhill(&original);
  assert_eq!(updated.easing, original.easing);
  for (a, b) in original.frames.iter().zip(updated.frames.iter()) {
    assert_eq!(a.at, b.at);
    assert_eq!(a.heading, b.heading);
    assert_eq!(a.people, b.people);
    assert_ne!(a.travel_yaw, b.travel_yaw);
  }
}
