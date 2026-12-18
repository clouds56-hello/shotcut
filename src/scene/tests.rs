use super::*;
use serde_json::json;

#[test]
fn neutral_camera_preserves_screen_and_near_planes_travel_further() {
  let p = Pose::default();
  let s = p.project(Camera::default(), true, 16. / 9.);
  assert_eq!(s.corners[0], [-1., 1., 0.01, 1.]);
  let c = Camera {
    x: 0.6,
    aperture: 4.,
    ..Default::default()
  };
  let near = Pose { z: 0.5, ..p }.project(c, true, 16. / 9.);
  assert_eq!(near.depth, 0.5);
  assert!((near.blur - 4.).abs() < 0.001);
  let center = |corners: [[f32; 4]; 4]| (corners[0][0] + corners[1][0]) / (2. * corners[0][3]);
  assert!((center(near.corners) + 0.4).abs() < 0.001);
  assert!((center(p.project(c, true, 16. / 9.).corners) + 0.2).abs() < 0.001);
  assert_eq!(p.project(c, false, 16. / 9.).corners, s.corners);
}

#[test]
fn separate_placement_clocks_support_holds_loops_and_reverse() {
  let mut time = Playback {
    in_ms: 200,
    out_ms: Some(800),
    rate: 2.,
    repeat: true,
    ..Default::default()
  };
  assert_eq!(time.source_ms(300, 900), 200.);
  time.repeat = false;
  assert!(time.source_ms(300, 900) < 800.);
  time.rate = 1.;
  time.keys = vec![
    TimeKey {
      time_ms: 100,
      source_ms: 700,
    },
    TimeKey {
      time_ms: 200,
      source_ms: 300,
    },
  ];
  assert_eq!(time.source_ms(150, 900), 500.);
  assert_eq!(time.source_ms(300, 900), 300.);
  assert!(time.validate(700).is_err());
}

#[test]
fn adjacent_placements_share_a_track_but_overlapping_ones_need_distinct_tracks() {
  let mut s: Stage = serde_json::from_value(json!({"tracks":[{"id":"a","placements":[
    {"id":"first","start_ms":0,"end_ms":400,"source":{"kind":"solid","color":[1,1,1,1]}},
    {"id":"second","start_ms":400,"end_ms":900,"source":{"kind":"light","color":[1,1,1,1]}}
  ]}]}))
  .unwrap();
  assert!(s.check_inputs(None, &[]).is_ok());
  s.tracks[0].placements[1].start_ms = 399;
  assert!(s.validate().is_err());
  let other = s.tracks[0].placements.pop().unwrap();
  s.tracks.push(Track {
    id: "b".into(),
    name: String::new(),
    hidden: false,
    placements: vec![other],
  });
  assert!(s.validate().is_ok());
  s.tracks[1].placements[0].surface.pose.crop = [0., 0., 0., 0.5];
  assert!(s.validate().is_err());
}

#[test]
fn layer_inputs_compare_assets_independently_of_their_playback() {
  let frames = |files: [&str; 2], fps| Source::Frames {
    files: files.map(str::to_owned).to_vec(),
    fps,
  };
  let art = frames(["a", "b"], 24);
  assert_eq!(art.asset(), frames(["a", "b"], 60).asset());
  assert_ne!(art.asset(), frames(["b", "a"], 24).asset());
  assert_ne!(art.asset(), frames(["a", "c"], 24).asset());
  let motion = |strength, image: &str| Source::Animation {
    animation: Animation {
      id: "owl".into(),
      label: "Owl".into(),
      manifest: "mesh".into(),
      images: vec![image.into()],
      frames: 12,
      fps: 24,
      strengths: [("wing".into(), strength)].into(),
      hidden: vec![],
      solo: None,
    },
  };
  assert_eq!(motion(0., "a").asset(), motion(1., "a").asset());
  assert_ne!(motion(0., "a").asset(), motion(0., "b").asset());
  let pin = |revision, content: &str| Source::Sequence {
    snapshot: Box::new(Snapshot {
      sequence_id: "a".into(),
      revision,
      content_id: content.into(),
      shots: vec![],
      effects: Default::default(),
    }),
  };
  assert_ne!(pin(1, "a").asset(), pin(2, "a").asset());
  assert_ne!(pin(1, "a").asset(), pin(1, "b").asset());
  assert_eq!(Source::Solid { color: [0.; 4] }.asset(), None);
}
