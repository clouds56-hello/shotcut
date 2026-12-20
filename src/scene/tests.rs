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
  assert_eq!(
    s.validate().unwrap_err(),
    "Overlap on track 'a' between placements 'first' (0..400 ms) and 'second' (399..900 ms)."
  );
  let other = s.tracks[0].placements.pop().unwrap();
  s.tracks.push(Track {
    id: "b".into(),
    name: String::new(),
    hidden: false,
    placements: vec![other],
  });
  assert!(s.validate().is_ok());
  s.tracks[1].placements[0].surface.pose.crop = [0., 0., 0., 0.5];
  assert_eq!(
    s.validate().unwrap_err(),
    "Placement 'second' on track 'b'. Invalid surface pose."
  );
}

fn two_planes() -> Stage {
  serde_json::from_value(json!({"tracks":[
    {"id":"art","placements":[
      {"id":"leaf","start_ms":0,"end_ms":800,"source":{"kind":"solid","color":[1,1,1,1]}}
    ]},
    {"id":"light","placements":[
      {"id":"sun","start_ms":900,"end_ms":1000,"source":{"kind":"light","color":[1,1,1,1]}}
    ]}
  ]}))
  .unwrap()
}

#[test]
fn the_viewer_and_shot_list_share_exact_edges_gaps_and_spanning_placements() {
  let mut stage = two_planes();
  let mut track = stage.tracks.remove(0);
  track.placements.append(&mut stage.tracks[0].placements);
  track.placements[1].surface.hidden = true;
  assert_eq!(track.overlapping_indices(&(0..800)), 0..1);
  assert_eq!(track.overlapping_indices(&(799..901)), 0..2);
  assert!(track.overlapping(&(550..550)).is_empty());
  assert!(track.overlapping(&(800..900)).is_empty());
  assert!(track.overlapping(&(1000..1100)).is_empty());
  assert_eq!(track.overlapping(&(860..990))[0].id, "sun");
  assert!(track.active_at(900).is_none());
  track.placements[1].start_ms = 800;
  assert_eq!(track.overlapping_indices(&(800..801)), 1..2);
  assert_eq!(track.overlapping_indices(&(0..800)), 0..1);
}

#[test]
fn placement_conflicts_distinguish_global_names_from_track_time() {
  let mut stage = two_planes();
  stage.tracks[1].placements[0].id = "leaf".into();
  assert_eq!(
    stage.validate().unwrap_err(),
    "Duplicate placement ID 'leaf' on track 'light' (900..1000 ms). First used on track 'art' (0..800 ms)."
  );
  for reserved in ["camera", "primary"] {
    stage.tracks[1].placements[0].id = reserved.into();
    assert!(stage.validate().unwrap_err().contains("reserved ID"));
  }
  let mut stage = two_planes();
  let later = stage.tracks.remove(1).placements.remove(0);
  stage.tracks[0].placements.insert(0, later);
  assert!(stage.validate().unwrap_err().contains("Out of order"));
  stage.tracks[0].placements[1].end_ms = 0;
  assert!(stage.validate().unwrap_err().contains("Invalid range"));
}

#[test]
fn placement_validation_locates_the_source_mask_and_clock_separately() {
  let mut stage = two_planes();
  let check = |s: &Stage, reason: &str| {
    let message = s.check_inputs(None, &[]).unwrap_err();
    assert!(
      message.contains("Placement 'sun' on track 'light'"),
      "{message}"
    );
    assert!(message.contains(reason), "{message}");
  };
  stage.tracks[1].placements[0].surface.mask = Some(Mask {
    feather: -1.,
    ..Mask::default()
  });
  check(&stage, "surface mask");
  let p = &mut stage.tracks[1].placements[0];
  p.surface.mask = None;
  p.source = Source::Frames {
    files: vec![],
    fps: 10,
  };
  check(&stage, "Invalid source");
  let p = &mut stage.tracks[1].placements[0];
  p.source = Source::Frames {
    files: vec!["a".repeat(64)],
    fps: 10,
  };
  p.time.out_ms = Some(101);
  check(&stage, "source trim 0..101 ms");
  let p = &mut stage.tracks[1].placements[0];
  p.time.out_ms = Some(90);
  p.time.keys.push(TimeKey {
    time_ms: 20,
    source_ms: 91,
  });
  check(&stage, "91 ms outside");
  stage.tracks[1].placements[0].time.rate = 0.5;
  check(&stage, "rate to 1");
}

#[test]
fn imported_identifiers_use_positions_when_unsafe_to_display() {
  let mut stage = two_planes();
  stage.tracks[0].id = "private/path".into();
  let p = &mut stage.tracks[0].placements[0];
  p.id = "another/path".into();
  p.source = Source::Clip {
    clip_id: "bad/path".into(),
  };
  assert_eq!(
    stage.check_inputs(None, &[]).unwrap_err(),
    "Placement #1 on track #1. Missing layer clip."
  );
  stage.tracks[1].id = "art\nwarning".into();
  assert_eq!(stage.validate().unwrap_err(), "Invalid ID for track #2.");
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
