use review_core::*;
use serde_json::{Value, json};

fn id(name: &str) -> Id {
  name.parse().unwrap()
}
fn keys(values: Value) -> Vec<PanoramaKey> {
  serde_json::from_value(values).unwrap()
}
fn plan(project: &Project, values: Value) -> PanoramaPlan {
  project.plan_panorama(&id("pan"), &keys(values)).unwrap()
}
fn close(a: f64, b: f64) {
  assert!((a - b).abs() < 1e-7, "{a} versus {b}");
}

fn setup(width: u32, height: u32) -> Project {
  let t = Time::seconds;
  let size = json!({"width":width,"height":height});
  let step = Time::new(1, 30).unwrap();
  let person = |n: u32, yaw: f64, pitch: f64| {
    json!({
      "id":n,"yaw":yaw,"pitch":pitch,"width":5.,"height":12.,
      "aim_yaw":yaw-20.,"aim_pitch":pitch+4.,"visible":true
    })
  };
  let frames: Vec<Value> = (0..8)
    .map(|n| {
      let people = match n {
        3 => vec![person(4, 177., -18.)],
        4 => vec![person(4, 179., -14.)],
        5 => vec![person(9, -176., -12.)],
        6 => vec![person(9, -150., 2.)],
        7 => vec![person(9, -120., 24.)],
        _ => vec![],
      };
      json!({"at":t(n),"heading":15.,"yaw":35.,"pitch":-1.,"people":people})
    })
    .collect();
  let edits: Vec<Edit>=serde_json::from_value(json!([
    {"op":"create","id":"sphere","name":"Hill","object":{"kind":"media","path":"hill.osv",
      "media":{"kind":"panorama","eye_size":3840,"duration":t(8),"frame_duration":step,"has_audio":true,
        "tracking":{"span":{"start":t(0),"duration":t(8)},"subjects":[[4,9]],"frames":frames}}}},
    {"op":"create","id":"trim","name":"Pass","object":{"kind":"clip","source":"sphere",
      "span":{"start":t(2),"duration":t(6)}}},
    {"op":"create","id":"pan","name":"First","object":{"kind":"shot","source":"trim","size":size,
      "duration":t(4),"offset":t(1),"time_map":[{"at":t(0),"input":t(0)},{"at":t(1),"input":t(2)},
        {"at":t(2),"input":t(2)},{"at":t(4),"input":t(5)}],
      "camera":{"projection":{"kind":"panorama","horizontal_fov":90,"horizon":"locked","stitch":"water",
        "follow":{"person":4},"auto_zoom":{}}}}},
    {"op":"create","id":"film","name":"Take","object":{"kind":"sequence","size":size,"frame_duration":step,
      "shots":[{"id":"start","shot":"pan"}]}}
  ])).unwrap();
  Project::default().edit(&edits).unwrap()
}

fn project(camera: Camera, gate: Size, yaw: f64, pitch: f64) -> [f64; 2] {
  let lens = camera.panorama().unwrap();
  let view = Panorama::rotation(camera.yaw, camera.pitch, camera.roll).inverse();
  let map = lens.mapping(camera.zoom);
  let [x, y] = map.project(view, yaw, pitch).unwrap();
  let scale = 2. * map.half_width();
  [
    0.5 + x / scale,
    0.5 + y * f64::from(gate.width) / f64::from(gate.height) / scale,
  ]
}

#[test]
fn automatic_fixed_and_linear_lenses_agree_between_planning_and_the_cut() {
  let p = setup(1920, 1080);
  let t = Time::seconds;
  let shot = id("pan");
  let at = Time::millis(500);
  for correction in [
    PanoramaCorrection::Auto,
    PanoramaCorrection::Panini(0.64),
    PanoramaCorrection::Perspective,
  ] {
    let profile = PanoramaProfile {
      correction,
      ..PanoramaProfile::edit()
    };
    for size in [
      json!({"target_height":0.28}),
      json!({"horizontal_fov":130}),
      json!({}),
    ] {
      let mut aim = size;
      aim["kind"] = json!("person");
      aim["person"] = json!(4);
      aim["roll"] = json!(-12);
      aim["anchor"] = json!([0.32, 0.48]);
      let plan = p
        .plan_panorama_with(&shot, &keys(json!([{"at":at,"aim":aim}])), profile)
        .unwrap();
      let q = p.edit(&plan.edits).unwrap();
      let result = plan.keys[0];
      let person = result.subject.unwrap();
      close(person.center[0], 0.32);
      close(person.center[1], 0.48);
      let picture = q.frame(&id("film"), at).unwrap().picture;
      assert_eq!(picture.camera.panorama().unwrap().correction(), correction);
      let map = picture.panorama_mapping().unwrap();
      close(result.panorama_angles.panini, map.compression());
      let v = q.panorama_framing(&shot, 4, &[at]).unwrap();
      let SubjectFraming::Inside { height, .. } = v.samples[0].framing else {
        panic!("unexpected clipping")
      };
      close(height, person.height);
      if aim.get("horizontal_fov").is_none() {
        close(height, aim["target_height"].as_f64().unwrap_or(0.225));
      }
    }
  }
  let k = keys(json!([{"at":t(0),"aim":{"kind":"angle","yaw":4.,"pitch":0.}}]));
  let wide = p
    .plan_panorama_with(&shot, &k, PanoramaPreset::WideLandscape.profile())
    .unwrap();
  close(wide.keys[0].horizontal_fov, 125.);
  close(
    p.plan_panorama(&shot, &k).unwrap().keys[0].horizontal_fov,
    96.,
  );
}

#[test]
fn compose_measured_bearings_and_apparent_size_in_the_taking_gate() {
  for [w, h] in [[1920, 1080], [800, 800], [720, 1280]] {
    let p = setup(w, h);
    for (anchor, roll) in [([0.27, 0.61], 11.), ([0.75, 0.48], -23.), ([0.5, 0.5], 0.)] {
      let at = Time::millis(500);
      let before = p.picture(&id("pan"), at).unwrap();
      let choice = plan(
        &p,
        json!([{"at":at,"aim":{"kind":"person","person":9,"anchor":anchor,"target_height":0.33,"roll":roll}}]),
      );
      assert!(choice.releases_follow && !choice.replaces_motion);
      assert_eq!(choice.source, id("sphere"));
      assert_eq!(choice.keys[0].source_at, Time::seconds(4));
      let subject = choice.keys[0].subject.unwrap();
      assert_eq!(subject.person, 4);
      assert_eq!(subject.observed_at, Time::seconds(4));
      close(subject.height, 0.33);
      close(subject.bounds[3] - subject.bounds[1], 0.33);
      let applied = p.edit(&choice.edits).unwrap();
      let shot = applied.shot(&id("pan")).unwrap();
      assert!(shot.motion.is_none());
      let frame = applied.frame(&id("film"), at).unwrap();
      assert_eq!(frame.picture.at, at);
      let camera = frame.picture.camera;
      let view = camera.panorama().unwrap();
      assert_eq!(view.stitch, Stitch::Water);
      assert_eq!(view.horizon, Horizon::Locked);
      assert_eq!(view.horizontal_fov, 90.);
      assert!(view.auto_zoom.is_none() && view.follow.is_none());
      close(camera.roll, roll);
      let center = project(camera, shot.size, 179., -14.);
      close(center[0], anchor[0]);
      close(center[1], anchor[1]);
      let ys = [-2.5, 0., 2.5]
        .into_iter()
        .flat_map(|dx| {
          [-6., 6.]
            .into_iter()
            .map(move |dy| project(camera, shot.size, 179. + dx, -14. + dy)[1])
        })
        .collect::<Vec<_>>();
      let (min, max) = ys
        .into_iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, r), y| {
          (l.min(y), r.max(y))
        });
      close(max - min, 0.33);
      let report = applied.panorama_framing(&id("pan"), 9, &[at]).unwrap();
      let SubjectFraming::Inside { height, bounds } = report.samples[0].framing else {
        panic!("expected the requested composition")
      };
      close(height, subject.height);
      for (a, b) in bounds.into_iter().zip(subject.bounds) {
        close(a, b)
      }
      assert_eq!(p.picture(&id("pan"), at).unwrap().camera, before.camera);
    }
  }
}

#[test]
fn anticipate_a_turn_across_the_seam_then_release_the_subject() {
  let p = setup(1920, 1080);
  let t = Time::seconds;
  let half = Time::millis(500);
  let path = json!([
    {"at":t(0),"aim":{"kind":"person","person":4,"anchor":[0.5,0.5],"sample_at":half,"horizontal_fov":70}},
    {"at":t(1),"aim":{"kind":"person","person":4,"anchor":[0.5,0.5],"horizontal_fov":70}},
    {"at":t(2),"aim":{"kind":"angle","yaw":-165,"pitch":-8,"roll":1,"horizontal_fov":64}},
    {"at":t(3),"aim":{"kind":"person","person":9,"anchor":[0.5,0.5],"sample_at":t(2),"horizontal_fov":82}},
    {"at":t(4),"aim":{"kind":"hold"}}
  ]);
  let proposal = plan(&p, path.clone());
  assert_eq!(proposal.keys[0].source_at, t(3));
  assert_eq!(proposal.keys[0].subject.unwrap().observed_at, t(4));
  assert_eq!(proposal.keys[1].source_at, t(5));
  assert_eq!(proposal.keys[2].source_at, t(5));
  assert_eq!(proposal.keys[3].subject.unwrap().observed_at, t(5));
  for (key, angle) in proposal.keys.iter().zip([179., 184., 195., 184., 184.]) {
    close(key.yaw, angle)
  }
  let q = p.edit(&proposal.edits).unwrap();
  assert!(plan(&q, path).edits.is_empty());
  let lens = |time| q.picture(&id("pan"), time).unwrap().camera;
  assert!((179.0..184.).contains(&lens(half).yaw));
  assert_ne!(lens(t(1)), lens(t(2)));
  assert_eq!(lens(t(3)), lens(Time::millis(3999)));
  let shot = q.shot(&id("pan")).unwrap();
  let Motion::Inline { animation } = shot.motion.as_ref().unwrap() else {
    panic!("expected editable keys")
  };
  assert_eq!(animation.duration, t(4));
  assert_eq!(animation.channels.len(), 4);
  assert!(
    animation
      .channels
      .iter()
      .all(|c| c.keys.len() == 5 && c.keys[0].easing == Easing::Monotone)
  );
  let release = q
    .edit(&[Edit::SetPanoramaTracking {
      id: id("sphere"),
      tracking: None,
    }])
    .unwrap();
  assert_eq!(
    release.picture(&id("pan"), half).unwrap().camera,
    lens(half)
  );
  let angle = json!([{"at":t(0),"aim":{"kind":"angle","yaw":30,"pitch":5,"horizontal_fov":96}}]);
  let replace = plan(&release, angle);
  assert!(replace.replaces_motion && !replace.releases_follow);
  assert!(
    release
      .edit(&replace.edits)
      .unwrap()
      .shot(&id("pan"))
      .unwrap()
      .motion
      .is_none()
  );
}

#[test]
fn inspection_uses_the_real_sample_even_when_the_camera_is_anticipating_a_turn() {
  let base = setup(1920, 1080);
  let t = Time::seconds;
  let keys = json!([
    {"at":t(0),"aim":{"kind":"person","person":4,"sample_at":t(3),"target_height":0.35}},
    {"at":t(4),"aim":{"kind":"hold"}}
  ]);
  let planned = plan(&base, keys);
  let p = base.edit(&planned.edits).unwrap();
  let shot = id("pan");
  let result = p
    .panorama_framing(&shot, 9, &[t(3), t(0), t(2), t(1), t(3)])
    .unwrap();
  assert_eq!(result.person, 4);
  assert_eq!(result.source, id("sphere"));
  let samples = &result.samples;
  assert_eq!(samples[0].at, t(3));
  assert_eq!(samples[0].source_at, Time::millis(6500));
  let SubjectFraming::Inside { height, .. } = samples[0].framing else {
    panic!("full subject at observation time")
  };
  close(height, 0.35);
  assert_eq!(samples[1].source_at, t(3));
  assert_ne!(samples[1].framing, samples[0].framing);
  assert_eq!(samples[0].framing, samples[4].framing);
  assert_eq!(samples[2].source_at, t(5));
  assert_eq!(samples[2].framing, samples[3].framing);

  for (person, times) in [
    (4, vec![]),
    (4, vec![t(4)]),
    (1, vec![t(0)]),
    (4, vec![t(0); 4097]),
  ] {
    assert!(p.panorama_framing(&shot, person, &times).is_err());
  }
  assert!(p.panorama_framing(&id("film"), 4, &[t(1)]).is_err());
  for horizon in [Horizon::Body, Horizon::Level] {
    let mut camera = p.shot(&shot).unwrap().camera;
    let Projection::Panorama(ref mut lens) = camera.projection else {
      unreachable!()
    };
    lens.horizon = horizon;
    let q = p
      .edit(&[Edit::SetCamera {
        id: shot.clone(),
        camera,
      }])
      .unwrap();
    assert!(q.panorama_framing(&shot, 4, &[t(1)]).is_err());
  }
}

#[test]
fn a_clipped_or_hidden_body_cannot_report_a_smaller_apparent_height() {
  let body = TrackedPerson {
    id: 1,
    yaw: 0.,
    pitch: 0.,
    aim_yaw: 0.,
    aim_pitch: 0.,
    width: 12.,
    height: 14.,
    visible: true,
  };
  let measure = |yaw, visible, fov| {
    SubjectFraming::measure(
      Some(&TrackedPerson {
        yaw,
        visible,
        ..body
      }),
      Panorama::rotation(0., 0., 0.),
      Panorama::GATE,
      fov,
    )
  };
  assert!(matches!(
    measure(0., true, 90.),
    SubjectFraming::Inside { .. }
  ));
  for sign in [-1., 1.] {
    assert!(matches!(
      measure(sign * 42., true, 90.),
      SubjectFraming::Clipped { bounds: Some(_) }
    ));
    assert_eq!(measure(sign * 55., true, 90.), SubjectFraming::Outside);
    assert_eq!(measure(sign * 90., true, 90.), SubjectFraming::Outside);
    assert!(matches!(
      measure(sign * 88., true, 170.),
      SubjectFraming::Clipped { bounds: None }
    ));
    assert_eq!(measure(sign * 177., true, 90.), SubjectFraming::Outside);
  }
  assert_eq!(measure(0., false, 90.), SubjectFraming::Gap);
  assert_eq!(measure(180., false, 90.), SubjectFraming::Gap);
}

#[test]
fn reject_missing_people_and_ambiguous_or_unsupported_camera_keys() {
  let p = setup(1920, 1080);
  let t = Time::seconds;
  let valid = json!({"at":t(0),"aim":{"kind":"angle","yaw":0,"pitch":0,"horizontal_fov":84}});
  for aim in [
    json!({"kind":"person","person":1,"horizontal_fov":60}),
    json!({"kind":"person","person":4,"sample_at":t(4),"horizontal_fov":60}),
    json!({"kind":"person","person":4,"anchor":[1.1,0.5],"horizontal_fov":60}),
    json!({"kind":"person","person":4,"target_height":0.3,"horizontal_fov":60}),
    json!({"kind":"person","person":4,"target_height":0.000001}),
    json!({"kind":"person","person":4,"anchor":[0.,0.5],"horizontal_fov":170}),
    json!({"kind":"person","person":4,"target_height":0.}),
    json!({"kind":"angle","yaw":0,"pitch":91,"horizontal_fov":84}),
    json!({"kind":"angle","yaw":0,"pitch":-28,"horizontal_fov":180}),
    json!({"kind":"hold"}),
  ] {
    let values = keys(json!([{"at":t(0),"aim":aim}]));
    assert!(p.plan_panorama(&id("pan"), &values).is_err(), "{aim}");
  }
  for values in [
    json!([]),
    json!([valid, valid]),
    json!([valid,{"at":t(5),"aim":{"kind":"hold"}}]),
  ] {
    assert!(p.plan_panorama(&id("pan"), &keys(values)).is_err());
  }
  assert!(
    p.plan_panorama(&id("sphere"), &keys(json!([valid])))
      .is_err()
  );
  assert!(
    serde_json::from_value::<PanoramaKey>(json!({"at":t(1),"aim":{"kind":"hold","person":7}}))
      .is_err()
  );
}
