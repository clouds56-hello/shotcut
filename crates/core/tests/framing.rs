use review_core::*;
use serde_json::{Value, json};

fn id(s: &str) -> Id {
  s.parse().unwrap()
}
fn t(sec: u64) -> Time {
  Time::seconds(sec)
}
fn ms(ms: u64) -> Time {
  Time::millis(ms)
}
fn edit(p: &Project, commands: Value) -> Result<Project, Error> {
  p.edit(&serde_json::from_value::<Vec<Edit>>(commands).unwrap())
}

fn fixture() -> Project {
  let size = json!({"width":640,"height":360});
  let ramp = json!([{"at":t(0),"input":t(0)},{"at":t(1),"input":t(2)},
    {"at":t(2),"input":t(2),"speed":0.},{"at":t(4),"input":t(4),"speed":2.}]);
  let span = json!({"start":t(0),"duration":t(4)});
  edit(&Project::default(),json!([
    {"op":"create","id":"video","name":"Slope","object":{"kind":"media","path":"slope.mp4","media":{"kind":"video","size":size,"duration":t(12),"has_audio":true}}},
    {"op":"create","id":"selection","name":"Two turns","object":{"kind":"clip","source":"video","span":{"start":t(2),"duration":t(8)}}},
    {"op":"create","id":"tracked","name":"Follow","object":{"kind":"shot","source":"selection","size":size,"duration":t(4),"time_map":ramp,"offset":t(1)}},
    {"op":"create","id":"wide","name":"Wide","object":{"kind":"shot","source":"selection","size":size,"duration":t(4)}},
    {"op":"create","id":"film","name":"Both views","object":{"kind":"sequence","size":size,"frame_duration":ms(40),
      "shots":[{"id":"one","shot":"tracked"},{"id":"two","shot":"wide"}]}},
    {"op":"create","id":"repeat","name":"Again","object":{"kind":"clip","source":"tracked","span":span}},
    {"op":"create","id":"photo","name":"Ridge","object":{"kind":"media","path":"ridge.png","media":{"kind":"image","size":size}}},
    {"op":"create","id":"still","name":"Detail","object":{"kind":"clip","source":"photo","span":span}},
    {"op":"create","id":"song","name":"Song","object":{"kind":"media","path":"song.wav","media":{"kind":"audio","duration":t(8)}}},
    {"op":"create","id":"sound","name":"Beat","object":{"kind":"clip","source":"song","span":span}}
  ])).unwrap()
}

fn proposal() -> Value {
  json!({
    "note":"Allow space for the second turn.",
    "keys":[
      {"at":t(1),"center":[0.3,0.4],"zoom":1.1,"roll":-4.,"easing":"smooth"},
      {"at":t(3),"center":[0.5,0.5],"zoom":1.5,"roll":6.,"easing":"hold"},
      {"at":t(4),"center":[0.6,0.55],"zoom":1.7}
    ],
    "guides":[
      {"at":t(1),"bounds":[0.1,0.2,0.3,0.5]},
      {"at":t(2),"bounds":[0.2,0.3,0.4,0.6]},
      {"at":t(3),"bounds":null},
      {"at":t(4),"bounds":[0.5,0.4,0.6,0.6]}
    ]
  })
}
fn attach(p: &Project, clip: &str, path: Value) -> Result<Project, Error> {
  edit(
    p,
    json!([{"op":"set_suggested_camera","id":clip,"suggestion":path}]),
  )
}
fn apply(p: &Project, shot: &str, clip: &str, replace: bool) -> Result<Project, Error> {
  edit(
    p,
    json!([{"op":"apply_suggested_camera","id":shot,"clip":clip,"replace":replace}]),
  )
}
fn near(a: f64, b: f64) {
  assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

#[test]
fn gates_round_trip_and_measurements_can_disappear() {
  let p = attach(&fixture(), "selection", proposal()).unwrap();
  let sample = |at| p.camera_suggestion_at(&id("selection"), at, None).unwrap();
  let leading = sample(t(0));
  assert_eq!(leading.subject, None);
  assert_eq!(leading.camera, sample(t(1)).camera);
  assert!(leading.outside);
  let focus = sample(ms(1500));
  assert_eq!(focus.source_at, ms(3500));
  assert_eq!(focus.size, focus.gate);
  let bounds = focus.subject.unwrap();
  for (v, target) in bounds.into_iter().zip([0.15, 0.25, 0.35, 0.55]) {
    near(v, target)
  }
  near(
    focus.projected_subject.unwrap()[0][0],
    focus
      .camera
      .project(
        [(bounds[0] - 0.5) * 640., (bounds[1] - 0.5) * 360., 0.],
        focus.size,
        focus.gate,
      )
      .unwrap()[0],
  );
  assert_eq!(sample(ms(2999)).subject, sample(t(2)).subject);
  assert_eq!(sample(t(3)).subject, None);
  assert_eq!(sample(ms(3999)).projected_subject, None);
  assert!(sample(t(4)).subject.is_some());
  assert_eq!(sample(t(3)).camera, sample(ms(3999)).camera);
  assert_eq!(sample(t(4)).camera, sample(t(7)).camera);
  assert!(!sample(t(3)).outside);
  let square = Size {
    width: 720,
    height: 720,
  };
  let square_frame = p
    .camera_suggestion_at(&id("selection"), t(3), Some(square))
    .unwrap();
  assert!(square_frame.outside);
  for frame in [focus, sample(t(3)), square_frame] {
    for ([u, v], [x, y]) in frame
      .corners
      .into_iter()
      .zip([[0., 0.], [1., 0.], [1., 1.], [0., 1.]])
    {
      let [actual_x, actual_y] = frame
        .camera
        .project(
          [(u - 0.5) * 640., (v - 0.5) * 360., 0.],
          frame.size,
          frame.gate,
        )
        .unwrap();
      near(actual_x, x);
      near(actual_y, y);
    }
  }
  assert!(
    p.camera_suggestion_at(&id("selection"), t(8), None)
      .is_err()
  );
  assert!(
    p.camera_suggestion_at(
      &id("selection"),
      t(0),
      Some(Size {
        width: 0,
        height: 480
      })
    )
    .is_err()
  );
}

#[test]
fn copied_motion_uses_clip_time_and_stays_independent() {
  let p = fixture();
  let q = attach(&p, "selection", proposal()).unwrap();
  let r = apply(&q, "tracked", "selection", false).unwrap();
  let cleared = attach(&r, "selection", Value::Null).unwrap();
  let path_only = attach(&q, "selection", Value::Null).unwrap();
  assert_eq!(p, path_only);
  let film = id("film");
  for at in [
    t(0),
    ms(375),
    t(1),
    ms(1999),
    t(2),
    ms(2650),
    ms(3750),
    ms(3999),
  ] {
    let source = r.shot(&id("tracked")).unwrap().timing(at).unwrap().input;
    let suggestion = q
      .camera_suggestion_at(&id("selection"), source, None)
      .unwrap();
    let copied = r.frame(&film, at).unwrap();
    assert_eq!(copied.picture.camera, suggestion.camera);
    assert_eq!(copied.sources()[0].at, suggestion.source_at);
    assert_eq!(
      cleared.frame(&film, at).unwrap().picture.camera,
      suggestion.camera
    );
    assert_eq!(
      p.frame(&film, at).unwrap().picture.camera,
      q.frame(&film, at).unwrap().picture.camera
    );
    assert_eq!(
      r.frame(&film, at.plus(t(4)).unwrap())
        .unwrap()
        .picture
        .camera,
      Camera::default()
    );
  }
  let before = serde_json::to_value(&r).unwrap();
  let roundtrip: Project = serde_json::from_value(before).unwrap();
  assert_eq!(roundtrip, r);
  assert!(matches!(
    r.shot(&id("tracked")).unwrap().motion,
    Some(Motion::Input { .. })
  ));
  assert!(apply(&r, "tracked", "selection", false).is_err());
  assert!(apply(&q, "tracked", "repeat", true).is_err());
  assert!(apply(&cleared, "tracked", "selection", true).is_err());
  let tilted=edit(&q,json!([{"op":"set_camera","id":"wide","camera":{"roll":2.,"projection":{"kind":"perspective","distance":640.}}}])).unwrap();
  assert!(apply(&tilted, "wide", "selection", false).is_err());
  let chosen = apply(&tilted, "wide", "selection", true).unwrap();
  let camera = chosen.frame(&film, t(7)).unwrap().picture.camera;
  near(camera.roll, 6.);
  assert_eq!(
    camera.projection,
    Projection::Perspective { distance: 640. }
  );
}

#[test]
fn an_image_is_required_and_a_bad_path_never_changes_the_project() {
  let p = fixture();
  for target in ["video", "tracked", "sound", "song"] {
    assert!(attach(&p, target, proposal()).is_err());
  }
  for target in ["repeat", "still"] {
    let mut v = proposal();
    v["gate"] = json!({"width":720,"height":720});
    let q = attach(&p, target, v).unwrap();
    let frame = q.camera_suggestion_at(&id(target), t(1), None).unwrap();
    assert_eq!(frame.gate.width, 720);
    assert_eq!(frame.size.width, 640);
  }
  assert!(
    serde_json::from_value::<Edit>(json!({"op":"set_suggested_camera","id":"selection"})).is_err()
  );
  for (key, val) in [
    ("/keys", json!([])),
    ("/keys/0/at", json!(t(3))),
    ("/keys/1/at", json!(t(0))),
    ("/keys/2/at", json!(t(9))),
    ("/keys/0/zoom", json!(0)),
    ("/keys/0/center", json!([-0.5, 0.])),
    ("/guides/0/at", json!(t(2))),
    ("/guides/1/bounds", json!([0., 0.2, 0.5, 0.1])),
    ("/guides/1/bounds", json!([0., 0.2, 1.2, 0.6])),
    ("/guides/3/at", json!(t(9))),
  ] {
    let mut invalid = proposal();
    *invalid.pointer_mut(key).unwrap() = val;
    assert!(attach(&p, "selection", invalid).is_err(), "accepted {key}");
  }
  let mut invalid: CameraSuggestion = serde_json::from_value(proposal()).unwrap();
  invalid.keys[0].roll = f64::NAN;
  assert!(
    p.edit(&[Edit::SetSuggestedCamera {
      id: id("selection"),
      suggestion: Some(invalid)
    }])
    .is_err()
  );
  assert_eq!(p.clip(&id("selection")).unwrap().suggested_camera, None);
}

#[test]
fn merge_keeps_clip_notes_and_surfaces_the_disagreeing_key() {
  let p = fixture();
  let mut selection = p.clip(&id("selection")).unwrap().clone();
  selection.description = "Watch the second turn".into();
  let notes = p
    .edit(&[Edit::Replace {
      id: id("selection"),
      object: Object::Clip(selection.clone()),
    }])
    .unwrap();
  let a = attach(&p, "selection", proposal()).unwrap();
  let merged = p.reconcile(&a, &notes, &[]).unwrap().preview.unwrap();
  let result = merged.clip(&id("selection")).unwrap();
  assert_eq!(result.description, selection.description);
  assert!(result.suggested_camera.is_some());
  let revise = |zoom| {
    let mut v = proposal();
    v["keys"][2]["zoom"] = json!(zoom);
    attach(&a, "selection", v).unwrap()
  };
  let plan = a.reconcile(&revise(1.63), &revise(1.82), &[]).unwrap();
  assert_eq!(plan.unresolved, 1);
  let change = &plan.changes[0];
  assert_eq!(change.at.part, Part::SuggestedCamera);
  assert!(change.working.as_ref().unwrap().contains("1.63"));
  assert!(change.published.as_ref().unwrap().contains("1.82"));
}

#[test]
fn monotone_camera_passes_through_keys_without_reversing_or_drifting() {
  let path = json!({"keys":[
    {"at":t(0),"center":[0.1,0.5],"zoom":1.3,"easing":"monotone"},
    {"at":t(1),"center":[0.2,0.5],"zoom":1.6,"easing":"monotone"},
    {"at":t(3),"center":[0.6,0.5],"zoom":1.8,"easing":"monotone"},
    {"at":t(4),"center":[0.7,0.5],"zoom":1.4,"easing":"monotone"},
    {"at":t(6),"center":[0.4,0.5],"zoom":1.4}
  ]});
  let p = attach(&fixture(), "selection", path).unwrap();
  let edited = apply(&p, "tracked", "selection", false).unwrap();
  let shot = edited.shot(&id("tracked")).unwrap();
  let proposal = |at| {
    p.camera_suggestion_at(&id("selection"), at, None)
      .unwrap()
      .camera
  };
  // Adjacent rates are 0.1 and 0.2 image widths/s. The shared
  // rate is their harmonic mean even at unequal spacing.
  near(proposal(ms(500)).x, (0.15 - 0.125 * 2. / 15. - 0.5) * 640.);
  let left = (proposal(t(1)).x - proposal(ms(999)).x) * 1000.;
  let right = (proposal(ms(1001)).x - proposal(t(1)).x) * 1000.;
  assert!((left - right).abs() < 0.2 && left > 85.);
  for i in 0..400 {
    let at = ms(i * 10);
    let input = shot.timing(at).unwrap().input;
    let camera = edited.camera_at(shot, at).unwrap();
    assert_eq!(edited.camera_zoom_at(shot, at).unwrap(), camera.zoom);
    assert_eq!(camera, proposal(input));
    assert!((1.3..=1.8).contains(&camera.zoom));
  }
  near(proposal(ms(4500)).zoom, 1.4);
  near(proposal(t(3)).zoom, 1.8);
  assert!(proposal(ms(3999)).x <= proposal(t(4)).x);
  assert!(proposal(ms(4001)).x <= proposal(t(4)).x);
}

#[test]
fn covering_a_rotating_crop_preserves_free_framing_and_the_authored_path() {
  let path = json!({"keys":[
    {"at":t(0),"center":[0.12,0.7],"zoom":1.2,"roll":3.,"easing":"monotone"},
    {"at":t(1),"center":[0.6,0.75],"zoom":1.05,"roll":-8.,"easing":"monotone"},
    {"at":t(4),"center":[0.9,0.2],"zoom":2.,"roll":10.}
  ]});
  let p = apply(
    &attach(&fixture(), "selection", path).unwrap(),
    "wide",
    "selection",
    false,
  )
  .unwrap();
  let q = edit(
    &p,
    json!([{"op":"set_camera","id":"wide","camera":{"keep_covered":true}}]),
  )
  .unwrap();
  let original = p.shot(&id("wide")).unwrap();
  let shot = q.shot(&id("wide")).unwrap();
  assert_eq!(original.motion, shot.motion);
  near(p.camera_at(original, t(0)).unwrap().x, -0.38 * 640.);
  for i in 0..120 {
    let at = Time::new(i, 30).unwrap();
    let c = q.camera_at(shot, at).unwrap();
    assert_eq!(q.camera_zoom_at(shot, at).unwrap(), c.zoom);
    let scale = c.fit(shot.size, shot.size);
    for x in [-320., 320.] {
      for y in [-180., 180.] {
        let corner = c.world([x / scale, y / scale, 0.]);
        assert!(corner[0].abs() <= 320.000001 && corner[1].abs() <= 180.000001);
      }
    }
  }
  let mut s = original.clone();
  s.size = Size {
    width: 360,
    height: 640,
  };
  s.camera = Camera {
    keep_covered: true,
    ..Default::default()
  };
  s.motion = None;
  near(
    q.camera_at(&s, t(0)).unwrap().fit(shot.size, s.size),
    640. / 360.,
  );
  assert!(
    edit(
      &p,
      json!([{"op":"set_camera","id":"wide","camera":{
        "keep_covered":true,"projection":{"kind":"perspective","distance":1500.}
      }}])
    )
    .is_err()
  );
}

#[test]
fn camera_cues_group_channels_and_resolve_the_hold_once() {
  let path = json!({"keys":(0..=7).map(|n|json!({
    "at":t(n),"center":[0.5,0.5],"zoom":1.+n as f64 / 100.
  })).collect::<Vec<_>>()});
  let p = apply(
    &attach(&fixture(), "selection", path).unwrap(),
    "tracked",
    "selection",
    false,
  )
  .unwrap();
  let cues = p.camera_keys(&id("tracked")).unwrap();
  assert_eq!(
    cues.iter().map(|c| c.authored_at).collect::<Vec<_>>(),
    (1..=5).map(t).collect::<Vec<_>>()
  );
  assert_eq!(cues[0].at, t(0));
  assert_eq!(cues[2].at, t(1));
  assert!(cues[3].at > t(2));
  assert_eq!(cues[4].at, t(4));
  assert!(
    cues
      .iter()
      .all(|k| k.properties == [Property::X, Property::Y, Property::Zoom, Property::Roll])
  );
  assert!(p.camera_keys(&id("wide")).unwrap().is_empty());
  assert!(p.camera_keys(&id("selection")).is_err());
  let direct = edit(
    &p,
    json!([{"op":"set_motion","id":"tracked","motion":{
      "kind":"inline","animation":{"duration":t(8),"channels":[{"property":"x","keys":[
        {"at":t(1),"value":0.},{"at":t(2),"value":10.},{"at":t(5),"value":5.}
      ]}]}
    }}]),
  )
  .unwrap();
  let now = direct.camera_keys(&id("tracked")).unwrap();
  assert_eq!(now.iter().map(|k| k.at).collect::<Vec<_>>(), [t(1), t(2)]);
}

#[test]
fn distinguish_source_clearance_from_guide_clearance_in_output_pixels() {
  let sample = |zoom: f64, roll: f64| {
    let p = attach(
      &fixture(),
      "selection",
      json!({
        "gate":{"width":1280,"height":720},
        "keys":[{"at":t(0),"center":[0.5,0.5],"zoom":zoom,"roll":roll}],
        "guides":[{"at":t(0),"bounds":[0.1,0.25,0.6,0.75]},{"at":t(1),"bounds":null}]
      }),
    )
    .unwrap();
    assert!(
      p.camera_suggestion_at(&id("selection"), t(1), None)
        .unwrap()
        .guide_margins_px
        .is_none()
    );
    p.camera_suggestion_at(&id("selection"), t(0), None)
      .unwrap()
  };
  let full = sample(1., 0.);
  assert!(!full.source_margins_px.outside());
  let guide = full.guide_margins_px.unwrap();
  near(guide.left, 128.);
  near(guide.right, 512.);
  near(guide.top, 180.);
  near(guide.bottom, 180.);
  let tight = sample(2., 0.);
  near(tight.source_margins_px.left, 160.);
  near(tight.source_margins_px.bottom, 90.);
  assert!(!tight.outside);
  let cropped = tight.guide_margins_px.unwrap();
  near(cropped.left, -384.);
  near(cropped.bottom, 0.);
  assert!(cropped.outside());
  let rotated = sample(1., 90.);
  assert!(rotated.outside);
  near(rotated.source_margins_px.top, -140.);
  near(rotated.source_margins_px.bottom, -140.);
  near(rotated.source_margins_px.left, 140.);
  let vertical = rotated.guide_margins_px.unwrap();
  near(vertical.top.min(vertical.bottom), -152.);
  near(vertical.left, 460.);
  near(vertical.right, 460.);
}

#[test]
fn shot_framing_samples_both_lenses_on_the_same_retimed_input() {
  let mut path = proposal();
  path["gate"] = json!({"width":360,"height":640});
  let p = attach(&fixture(), "selection", path).unwrap();
  let tracked = id("tracked");
  let original = p.clone();
  let inspect = |at| p.shot_framing_at(&tracked, at).unwrap().unwrap();
  let reading = inspect(ms(500));
  let shot = p.picture(&tracked, ms(500)).unwrap();
  assert_eq!(reading.authored, shot.camera);
  assert_eq!(reading.suggested.gate, shot.size);
  assert_eq!(reading.suggested.at, t(2));
  assert_eq!(reading.suggested.source_at, t(4));
  near(reading.authored_guide_margins_px.unwrap().left, 128.);
  let projected = reading.authored_projected_subject.unwrap();
  let left = projected
    .into_iter()
    .map(|uv| uv[0])
    .fold(f64::INFINITY, f64::min);
  near(left * f64::from(shot.size.width), 128.);
  assert_ne!(Some(projected), reading.suggested.projected_subject);
  assert_ne!(
    reading.authored_guide_margins_px,
    reading.suggested.guide_margins_px
  );
  assert_eq!(inspect(ms(1100)).suggested, inspect(ms(1900)).suggested);
  assert_eq!(inspect(ms(1500)).authored_guide_margins_px, None);
  assert_eq!(inspect(ms(1500)).authored_projected_subject, None);
  assert!(p.shot_framing_at(&tracked, t(4)).is_err());
  assert!(p.shot_framing_at(&id("selection"), ms(1)).is_err());
  let outer = edit(
    &p,
    json!([
      {"op":"create","id":"outer","name":"Window","object":{"kind":"shot","source":"repeat",
        "size":{"width":640,"height":360},"duration":t(4)}}
    ]),
  )
  .unwrap();
  assert_eq!(outer.shot_framing_at(&id("outer"), ms(500)).unwrap(), None);
  let copy = apply(&p, "tracked", "selection", false).unwrap();
  let copied = copy.shot_framing_at(&tracked, ms(500)).unwrap().unwrap();
  assert_eq!(copied.suggested, reading.suggested);
  assert_eq!(
    copied.authored_projected_subject,
    copied.suggested.projected_subject
  );
  assert_eq!(
    copied.authored_guide_margins_px,
    copied.suggested.guide_margins_px
  );
  assert_eq!(p, original);
}

fn cropped_pair() -> Project {
  let p = attach(
    &fixture(),
    "selection",
    json!({
      "keys":[{"at":t(0),"center":[0.5,0.5],"zoom":1.}],
      "guides":[{"at":t(0),"bounds":[0.1,0.35,0.2,0.6]}]
    }),
  )
  .unwrap();
  edit(&p,json!([
    {"op":"set_camera","id":"tracked","camera":{"zoom":2.}},
    {"op":"set_camera","id":"wide","camera":{"zoom":2.}},
    {"op":"set_transition","id":"film","placement":"two","transition":{"from":"one","duration":t(1)}}
  ])).unwrap()
}

#[test]
fn measured_ranges_preserve_both_placements_and_the_output_clock() {
  let p = cropped_pair();
  let film = id("film");
  let before = p.clone();
  let all = p.framing_ranges(&film, 0, 4096).unwrap();
  assert_eq!(all.total_frames, 175);
  assert_eq!(all.frames, 175);
  assert_eq!(all.next_frame, None);
  // Twenty-five frames overlap. The incoming picture has zero weight
  // at exactly the first sample of the transition.
  assert_eq!(all.pictures, 199);
  assert_eq!(all.measured, 199);
  assert_eq!(all.ranges.len(), 2);
  let first = &all.ranges[0];
  assert_eq!(first.placement, Some(id("one")));
  assert_eq!((first.start, first.peak_at, first.end), (t(0), t(0), t(4)));
  assert_eq!(first.clip_at, t(1));
  assert_eq!(first.edge, "left");
  near(first.pixels, 192.);
  let pair = p
    .shot_framing_at(&first.shot, first.shot_at)
    .unwrap()
    .unwrap();
  near(pair.authored_projected_subject.unwrap()[0][0], -0.3);
  let second = &all.ranges[1];
  assert_eq!(second.placement, Some(id("two")));
  assert_eq!(second.start, ms(3040));
  assert_eq!(second.end, t(7));
  for hit in &all.ranges {
    let frame = p.frame(&film, hit.peak_at).unwrap();
    let (_, picture) = frame
      .pictures()
      .find(|(pid, _)| Some(*pid) == hit.placement.as_ref())
      .unwrap();
    assert_eq!(picture.at, hit.shot_at);
    let pair = p.shot_framing_at(&hit.shot, picture.at).unwrap().unwrap();
    assert_eq!(hit.clip_at, pair.suggested.at);
  }
  let page = p.framing_ranges(&film, 76, 4).unwrap();
  assert_eq!(page.pictures, 8);
  assert_eq!(page.next_frame, Some(80));
  assert_eq!(page.ranges.len(), 2);
  assert_eq!(page.ranges[0].peak_at, page.ranges[1].peak_at);
  assert_eq!(page.ranges[0].end, ms(3200));
  assert_eq!(page.ranges[0].placement, first.placement);
  let tail = p.framing_ranges(&film, 174, 2).unwrap();
  assert_eq!(tail.frames, 1);
  assert_eq!(tail.ranges[0].end, t(7));
  assert!(p.framing_ranges(&film, 176, 2).is_err());
  assert!(p.framing_ranges(&film, 0, 0).is_err());
  assert!(p.framing_ranges(&film, 0, 4097).is_err());
  assert!(p.framing_ranges(&id("selection"), 0, 2).is_err());
  assert_eq!(
    p.framing_ranges_while(&film, 76, |r| r.frames < 4).unwrap(),
    page
  );
  assert_eq!(p, before);
}

#[test]
fn gaps_are_unmeasured_and_a_held_peak_is_visited_once() {
  let p = attach(
    &cropped_pair(),
    "selection",
    json!({
      "keys":[{"at":t(0),"center":[0.5,0.5],"zoom":1.}],
      "guides":[
        {"at":ms(1500),"bounds":[0.2,0.3,0.4,0.7]},
        {"at":t(3),"bounds":[0.1,0.3,0.4,0.7]},
        {"at":ms(3100),"bounds":null},
        {"at":t(4),"bounds":[0.31,0.3,0.9,0.7]}
      ]
    }),
  )
  .unwrap();
  let result = p.framing_ranges(&id("tracked"), 0, 180).unwrap();
  assert_eq!(result.frame_duration, Time::new(1, 30).unwrap());
  assert_eq!(result.frames, 120);
  assert!(result.measured < result.frames);
  assert_eq!(result.ranges.len(), 2);
  assert_eq!(result.ranges[0].placement, None);
  assert_eq!(result.ranges[0].peak_at, t(1));
  assert_eq!(result.ranges[0].clip_at, t(3));
  assert!(result.ranges[0].end > t(2));
  assert!(result.ranges[0].end < result.ranges[1].start);
  assert_eq!(result.ranges[1].edge, "right");
  let plain = fixture().framing_ranges(&id("film"), 0, 4096).unwrap();
  assert_eq!(plain.measured, 0);
  assert!(plain.ranges.is_empty());
}

#[test]
fn a_repeated_shot_keeps_its_own_partial_last_sample() {
  let p = edit(
    &cropped_pair(),
    json!([
      {"op":"create","id":"short","name":"Insert","object":{"kind":"shot","source":"selection",
        "size":{"width":640,"height":360},"duration":ms(105),"camera":{"zoom":2.}}},
      {"op":"create","id":"twice","name":"Back to back","object":{"kind":"sequence",
        "size":{"width":640,"height":360},"frame_duration":ms(40),
        "shots":[{"id":"in","shot":"short"},{"id":"out","shot":"short"}]}}
    ]),
  )
  .unwrap();
  let result = p.framing_ranges(&id("twice"), 0, 4096).unwrap();
  assert_eq!(result.frames, 6);
  assert_eq!(result.ranges.len(), 2);
  assert_eq!(result.ranges[0].end, ms(105));
  assert_eq!(result.ranges[1].start, ms(120));
  assert_eq!(result.ranges[1].shot_at, ms(15));
  assert_eq!(result.ranges[1].end, ms(210));
}

#[test]
fn source_gate_returns_to_the_four_output_corners() {
  let source = Size {
    width: 1440,
    height: 1080,
  };
  let gate = Size {
    width: 1920,
    height: 1080,
  };
  let full = Camera::default().source_gate(source, gate).unwrap();
  assert!((full.source_margins_px.left + 240.).abs() < 1e-9);
  assert_eq!(full.source_margins_px.bottom, 0.);
  assert!(full.source_margins_px.outside());
  for projection in [
    Projection::Orthographic,
    Projection::Perspective { distance: 2100. },
  ] {
    let camera = Camera {
      projection,
      x: 74.,
      y: -59.,
      z: 120.,
      zoom: 1.7,
      roll: -14.,
      yaw: 12.,
      pitch: 9.,
      ..Default::default()
    };
    let outline = camera.source_gate(source, gate).unwrap();
    for ([x, y], uv) in outline
      .corners
      .into_iter()
      .zip([[0., 0.], [1., 0.], [1., 1.], [0., 1.]])
    {
      let p = [(x - 0.5) * 1440., (y - 0.5) * 1080., 0.];
      let actual = camera.project(p, source, gate).unwrap();
      for (coord, wanted) in actual.into_iter().zip(uv) {
        assert!((coord - wanted).abs() < 1e-10);
      }
    }
  }
}

#[test]
fn source_gate_omits_a_crossing_horizon_and_points_behind_the_eye() {
  let size = Size {
    width: 640,
    height: 360,
  };
  let tilted = Camera {
    yaw: 90.,
    ..Default::default()
  };
  assert!(tilted.source_gate(size, size).is_none());
  let camera = Camera {
    projection: Projection::Perspective { distance: 300. },
    ..Default::default()
  };
  assert!(
    Camera { yaw: 55., ..camera }
      .source_gate(size, size)
      .is_none()
  );
  assert!(
    Camera { z: -301., ..camera }
      .source_gate(size, size)
      .is_none()
  );
  assert!(
    Camera { yaw: 15., ..camera }
      .source_gate(size, size)
      .is_some()
  );
}

#[test]
fn shot_original_follows_a_selection_but_stops_at_a_filmed_clip() {
  let p = edit(&fixture(),json!([
    {"op":"create","id":"nested","name":"Second pass","object":{"kind":"shot","source":"repeat","size":{"width":640,"height":360},"duration":t(4)}},
    {"op":"create","id":"direct","name":"Still","object":{"kind":"shot","source":"photo","size":{"width":640,"height":360},"duration":t(4)}}
  ])).unwrap();
  assert_eq!(p.shot_original(&id("tracked")), Some(&id("video")));
  assert_eq!(p.shot_original(&id("direct")), Some(&id("photo")));
  for key in ["nested", "repeat", "selection", "sound", "film"] {
    assert_eq!(p.shot_original(&id(key)), None);
  }
}
