use super::*;
use review_core::{PanoramaFollow, PanoramaTracking};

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
  framing::solve(span, &samples, 0.2)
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
    let p = f.people.iter().find(|p| p.id == id).unwrap();
    assert!(p.visible && (p.yaw - i as f64).abs() < 0.01);
    assert_eq!(f.leader, Some(id));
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
fn an_absent_skier_releases_gradually_and_can_no_longer_be_picked() {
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
  let yaws = pass
    .frames
    .iter()
    .map(|f| cam.resolve_follow(Some(f)).yaw)
    .collect::<Vec<_>>();
  assert_eq!(yaws[5], 39.);
  assert_eq!(yaws[44], 0.);
  assert!(yaws.windows(2).all(|p| (p[0] - p[1]).abs() < 15.));
  assert!(
    pass.frames[10..]
      .iter()
      .all(|f| f.people.iter().all(|p| !p.visible))
  );
  assert!(pass.frames[44].people.is_empty());
}

#[test]
fn a_blank_run_suppresses_pole_shake_without_inventing_a_subject() {
  let pass = take(70, |i| (if i % 2 == 0 { 25. } else { -25. }, vec![]));
  for f in &pass.frames[8..62] {
    assert!(f.leader.is_none() && f.people.is_empty());
    assert!(f.yaw.abs() < 0.1);
  }
  let ray = ray(0.5, 0.5);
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
