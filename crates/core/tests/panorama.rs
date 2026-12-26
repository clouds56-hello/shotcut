use review_core::*;
use serde_json::{Value, json};

fn id(s: &str) -> Id {
  s.parse().unwrap()
}
fn edits(x: Value) -> Vec<Edit> {
  serde_json::from_value(x).unwrap()
}

fn setup() -> Project {
  let t = Time::seconds;
  let size = json!({"width":640,"height":360});
  Project::default().edit(&edits(json!([
   {"op":"create","id":"pair","name":"Ski pole","object":{"kind":"media","path":"pole.OSV","media":{"kind":"panorama","eye_size":3840,"duration":t(8),"frame_duration":{"ticks":1001,"scale":30000},"has_audio":true}}},
   {"op":"create","id":"section","name":"Crossing","object":{"kind":"clip","source":"pair","span":{"start":t(2),"duration":t(5)}}},
   {"op":"create","id":"look","name":"Other side","object":{"kind":"shot","source":"section","size":size,"offset":t(1),"duration":t(2),
     "camera":{"projection":{"kind":"panorama","horizontal_fov":90,"horizon":"locked","stitch":"water"},"pitch":12,"zoom":2},
     "time_map":[{"at":t(0),"input":t(0)},{"at":t(2),"input":t(4)}],
     "motion":{"kind":"inline","animation":{"duration":t(2),"channels":[{"property":"yaw","keys":[{"at":t(0),"value":170},{"at":t(2),"value":190}]}]}}}},
   {"op":"create","id":"insert","name":"Flat","object":{"kind":"clip","source":"look","span":{"start":t(0),"duration":t(1)}}},
   {"op":"create","id":"edit","name":"Ski trip","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":30},"shots":[{"id":"first","shot":"look"}],
    "audio":[{"id":"sound","source":"section","span":{"start":t(0),"duration":t(2)},"offset":t(1)}]}}
 ]))).unwrap()
}

#[test]
fn a_panorama_is_a_recording_even_behind_a_filmed_clip() -> Result<(), Error> {
  let p = setup();
  assert_eq!(
    p.picture_inputs(&id("insert"))?[&id("pair")],
    SourceType::Video
  );
  let overview = p.shot_overview(&id("edit"))?;
  assert_eq!(overview.indices(ShotFeature::Video), [0]);
  assert!(overview.indices(ShotFeature::Artwork).is_empty());
  Ok(())
}

#[test]
fn a_turn_crosses_the_back_seam_on_the_shot_clock_while_the_recording_runs_faster()
-> Result<(), Error> {
  let project = setup();
  let p: Project = serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
  assert_eq!(project, p);
  let frame = p.frame(&id("edit"), Time::seconds(1))?;
  let camera = frame.picture.camera;
  assert_eq!((camera.yaw, camera.pitch), (180., 12.));
  let view = camera.panorama().unwrap();
  assert_eq!(view.horizon, Horizon::Locked);
  assert_eq!(view.stitch, Stitch::Water);
  assert!((view.fov_at(camera.zoom) - 53.13010235).abs() < 1e-6);
  assert_eq!(frame.audio[0].input.at, Time::seconds(4));
  assert_eq!(frame.sources()[0].at, Time::seconds(5));
  assert_eq!(
    p.source_sound(&id("section"))?.unwrap().source.at,
    Time::seconds(2)
  );
  for s in ["pair", "section"] {
    assert!(p.is_panorama(&id(s)));
    let pic = p.source_picture(&id(s), Time::ZERO)?;
    assert!(matches!(pic.content, Content::Panorama { .. }));
    assert_eq!(pic.camera.panorama(), Some(Panorama::default()));
  }
  assert!(!p.is_panorama(&id("insert")));
  assert!(matches!(
    p.source_picture(&id("insert"), Time::ZERO)?.content,
    Content::Filmed { .. }
  ));
  assert_eq!(p.shot_original(&id("look")), Some(&id("pair")));
  Ok(())
}

#[test]
fn saved_unmarked_lenses_keep_perspective_and_new_requests_use_auto() -> Result<(), Error> {
  let p = setup();
  let mut old = serde_json::to_value(&p).unwrap();
  let lens = &mut old["objects"]["look"]["object"]["camera"]["projection"];
  assert_eq!(lens["correction"], "auto");
  lens.as_object_mut().unwrap().remove("correction");
  lens["horizontal_fov"] = json!(165.);
  let shot = id("look");
  let tmp: Project = serde_json::from_value(old.clone()).unwrap();
  let show = |p: &Project| {
    p.picture(&shot, Time::ZERO)
      .unwrap()
      .panorama_mapping()
      .unwrap()
      .compression()
  };
  assert_eq!(show(&tmp), 0.);
  let applied = tmp.edit(&[Edit::SetPanoramaCorrection {
    id: shot.clone(),
    correction: PanoramaCorrection::Auto,
  }])?;
  assert_eq!(show(&applied), 0.74);
  assert_eq!(tmp.shot(&shot)?.motion, applied.shot(&shot)?.motion);
  assert_eq!(tmp.shot(&shot)?.time_map, applied.shot(&shot)?.time_map);
  let restored = applied.replay(&applied.restore(&shot, Some(tmp.get(&shot)?)))?;
  assert_eq!(tmp, restored);
  let old_entry = &mut old["objects"]["look"]["object"];
  old_entry["camera"] = json!({"roll":12.});
  let legacy: Project = serde_json::from_value(old).unwrap();
  assert_eq!(show(&legacy), 0.);
  let new = legacy.edit(&[Edit::SetCamera {
    id: shot.clone(),
    camera: legacy.shot(&shot)?.camera,
  }])?;
  assert!(show(&new) > 0.);
  assert_eq!(
    new.replay(&new.restore(&shot, Some(legacy.get(&shot)?)))?,
    legacy
  );
  let layer = new.edit(&edits(json!([
    {"op":"set_camera","id":"look","camera":{"projection":{"kind":"panorama","horizontal_fov":115}}},
    {"op":"set_panorama_correction","id":"look","correction":{"panini":0.35}}
  ])))?;
  assert_eq!(show(&layer), 0.35);
  let next = layer.edit(&edits(json!([
    {"op":"set_camera","id":"look","camera":{"projection":{"kind":"panorama","horizontal_fov":140}}}
  ])))?;
  assert_eq!(show(&next), 0.74);
  assert!(
    next
      .edit(&[Edit::SetPanoramaCorrection {
        id: shot.clone(),
        correction: PanoramaCorrection::Panini(f64::NAN)
      }])
      .is_err()
  );
  assert!(
    next
      .edit(&[Edit::SetPanoramaCorrection {
        id: id("pair"),
        correction: PanoramaCorrection::Auto
      }])
      .is_err()
  );
  let reloaded: Project = serde_json::from_value(serde_json::to_value(&next).unwrap()).unwrap();
  assert_eq!(reloaded, next);
  Ok(())
}

#[test]
fn spherical_cameras_validate_the_source_and_angular_motion() {
  let project = setup();
  let good=project.edit(&edits(json!([
   {"op":"create","id":"framed","name":"Framed","object":{"kind":"shot","source":"insert","size":{"width":480,"height":480},"duration":Time::seconds(1)}}
 ]))).unwrap();
  for op in [
    json!({"op":"set_camera","id":"look","camera":{"x":1}}),
    json!({"op":"set_camera","id":"look","camera":{"projection":{"kind":"panorama","horizontal_fov":180}}}),
    json!({"op":"set_camera","id":"framed","camera":{"projection":{"kind":"panorama"}}}),
    json!({"op":"set_motion","id":"look","motion":{"kind":"inline","animation":{"duration":Time::seconds(1),"channels":[{"property":"x","keys":[{"at":Time::ZERO,"value":2}]}]}}}),
  ] {
    let err = good.edit(&edits(json!([op]))).unwrap_err().to_string();
    assert!(err.contains("panorama"), "{err}");
  }
}

#[test]
fn a_recording_fit_follows_trims_and_can_be_inspected_in_air() -> Result<(), Error> {
  let project = setup();
  let edit = |target, water: Option<WaterCalibration>| Edit::SetPanoramaCalibration {
    id: id(target),
    water,
  };
  let mut fit = WaterCalibration::default();
  fit.front.edge_degrees = 69.;
  fit.margin_degrees = 2.;
  assert_eq!(fit.gap_degrees(), 43.);
  let saved = project.edit(&[edit("pair", Some(fit))])?;
  let saved: Project = serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
  for target in ["section", "pair"] {
    let pic = saved.source_picture(&id(target), Time::ZERO)?;
    assert!(matches!(pic.content,Content::Panorama {water:Some(w),..} if w==fit));
    assert_eq!(pic.camera.panorama().unwrap().stitch, Stitch::Water);
    let look = Camera {
      yaw: 90.,
      ..Default::default()
    }
    .checked_panorama(&pic.shot, pic.camera.projection)?;
    assert_eq!(look.panorama().unwrap().stitch, Stitch::Water);
  }
  let air = saved.edit(&[Edit::SetCamera {
    id: id("look"),
    camera: Camera {
      projection: Projection::Panorama(Panorama::default()),
      ..Default::default()
    },
  }])?;
  let pic = air.frame(&id("edit"), Time::ZERO)?.picture;
  assert!(matches!(pic.content,Content::Panorama {water:Some(w),..} if w==fit));
  assert_eq!(pic.camera.panorama().unwrap().stitch, Stitch::Air);
  assert_eq!(saved.edit(&[edit("pair", None)])?, project);
  for target in ["section", "look", "insert"] {
    assert!(saved.edit(&[edit(target, Some(fit))]).is_err());
  }
  {
    let mut invalid = fit;
    invalid.margin_degrees = fit.front.edge_degrees;
    assert!(saved.edit(&[edit("pair", Some(invalid))]).is_err());
    invalid = fit;
    invalid.front.center_scale = 1.1;
    invalid.front.edge_degrees = 45.;
    assert!(saved.edit(&[edit("pair", Some(invalid))]).is_err());
  }
  Ok(())
}

#[test]
fn extended_lenses_interpolate_both_measured_angles_without_folding() {
  let mut fit = WaterCalibration::default();
  fit.front.rim = Some(WaterRim {
    sensor_degrees: 110.,
    water_degrees: 83.,
  });
  assert!(fit.valid());
  let [a, b, c] = fit.front.coefficients();
  let curve = |dry: f64| {
    let x = (dry / 90.).powi(2);
    dry * (a + x * (b + c * x))
  };
  assert!((curve(90.) - 72.).abs() < 1e-10);
  assert!((curve(110.) - 83.).abs() < 1e-10);
  assert_eq!(fit.gap_degrees(), 25.);
  for (dry, water) in [
    (90., 80.),
    (91., 86.),
    (109., 71.),
    (115., 73.),
    (180., 85.),
  ] {
    fit.front.rim = Some(WaterRim {
      sensor_degrees: dry,
      water_degrees: water,
    });
    assert!(!fit.valid(), "invalid outer ray {dry} to {water}");
  }
  fit.front.rim = None;
  assert_eq!(fit, WaterCalibration::default());
  assert!(
    serde_json::to_value(fit.front)
      .unwrap()
      .get("rim")
      .is_none()
  );
}

// Camera integration exercises the recording, its trim and a retimed
// placement using the same on-disk shot operations as the direct agent.
#[test]
fn automatic_zoom_is_optional_on_shots_and_uses_the_recording_clock() -> Result<(), Error> {
  let mut pass = tracking();
  let frames = std::sync::Arc::make_mut(&mut pass.frames);
  frames[0].people[0].height = 24.;
  frames[1].people[0].height = 14.;
  frames[2].people[0].height = 6.;
  let project = setup().edit(&[set_tracking(Some(pass))])?;
  let lens = json!({"kind":"panorama","horizon":"locked","follow":"ahead","auto_zoom":{}});
  let camera = json!({"projection":lens});
  let fixed = project.frame(&id("edit"), Time::seconds(1))?;
  assert_eq!(fixed.picture.camera.zoom, 2.);
  let with_zoom = project.edit(&edits(json!([
    {"op":"set_motion","id":"look","motion":null},
    {"op":"set_camera","id":"look","camera":camera}
  ])))?;
  let saved: Project = serde_json::from_slice(&serde_json::to_vec(&with_zoom).unwrap()).unwrap();
  let shot = saved.shot(&id("look"))?;
  assert_eq!(shot.camera.zoom, 1.);
  assert!(saved.camera_keys(&id("look"))?.is_empty());
  let mut values = vec![];
  for ms in [1000, 0, 1920, 1000] {
    let at = Time::millis(ms);
    let original_at = Time::millis(3000 + ms * 2);
    let frame = saved.frame(&id("edit"), at)?;
    let recording = saved.source_picture(&id("pair"), original_at)?;
    let trim = saved.source_picture(&id("section"), Time::millis(1000 + ms * 2))?;
    assert_eq!(frame.picture.camera, recording.camera);
    assert_eq!(trim.camera, recording.camera);
    assert_eq!(frame.picture.camera.zoom, saved.camera_zoom_at(shot, at)?);
    assert_eq!(
      frame.picture.camera.panorama().unwrap().auto_zoom,
      Some(PanoramaZoom::default())
    );
    let repeated = saved.panorama_view(frame.picture.camera, &trim.content)?;
    assert_eq!(repeated, frame.picture.camera);
    values.push(repeated.zoom);
  }
  assert!(values[2] > values[0] && values[0] > values[1]);
  assert_eq!(values[0], values[3]);
  assert_eq!(
    saved.frame(&id("edit"), Time::seconds(1))?.audio,
    fixed.audio
  );
  let manual = shot.camera.with_auto_zoom(None);
  let fixed = saved.edit(&[Edit::SetCamera {
    id: id("look"),
    camera: Camera {
      zoom: 1.25,
      ..manual
    },
  }])?;
  assert_eq!(
    fixed
      .frame(&id("edit"), Time::seconds(1))?
      .picture
      .camera
      .zoom,
    1.25
  );
  Ok(())
}

#[test]
fn invalid_auto_zoom_or_competing_focal_drivers_are_rejected_together() -> Result<(), Error> {
  let p = setup().edit(&[set_tracking(Some(tracking()))])?;
  let base = json!({"kind":"panorama","horizon":"locked","follow":{"person":3},"auto_zoom":{}});
  let save = |camera: Value, motion: Value| {
    p.edit(&edits(json!([
      {"op":"set_camera","id":"look","camera":camera},
      {"op":"set_motion","id":"look","motion":motion}
    ])))
  };
  let manual = json!({"kind":"inline","animation":{"duration":Time::seconds(2),"channels":[
    {"property":"zoom","keys":[{"at":Time::ZERO,"value":1.4}]}
  ]}});
  for bad in [
    json!({"target_height":0}),
    json!({"target_height":1}),
    json!({"min_fov":0}),
    json!({"max_fov":171}),
    json!({"min_fov":100,"max_fov":90}),
  ] {
    let mut view = base.clone();
    view["auto_zoom"] = bad;
    assert!(save(json!({"projection":view}), Value::Null).is_err());
    let invalid: Camera = serde_json::from_value(json!({"projection":view})).unwrap();
    assert!(
      invalid
        .checked_panorama(&id("pair"), Projection::Orthographic)
        .is_err()
    );
  }
  let mut missing = base.clone();
  missing["follow"] = Value::Null;
  assert!(save(json!({"projection":missing}), Value::Null).is_err());
  assert!(save(json!({"projection":base,"zoom":1.2}), Value::Null).is_err());
  assert!(save(json!({"projection":base}), manual.clone()).is_err());
  let mut fixed = base.clone();
  fixed["auto_zoom"] = Value::Null;
  let previous = save(json!({"projection":fixed}), manual)?;
  let z = previous
    .frame(&id("edit"), Time::seconds(1))?
    .picture
    .camera
    .zoom;
  assert_eq!(z, 1.4);
  let roll = json!({"kind":"inline","animation":{"duration":Time::seconds(2),"channels":[
    {"property":"roll","keys":[{"at":Time::ZERO,"value":9.0}]}
  ]}});
  let ok = save(json!({"projection":base}), roll)?;
  let camera = ok.frame(&id("edit"), Time::ZERO)?.picture.camera;
  assert_eq!(camera.roll, 9.);
  assert!(camera.zoom > 1.);
  Ok(())
}

fn tracking() -> PanoramaTracking {
  let frame = |t, yaw: f64| FollowFrame {
    at: Time::seconds(t),
    heading: 170.,
    travel_yaw: None,
    yaw,
    pitch: -12.,
    leader: Some(3),
    people: vec![
      TrackedPerson {
        id: 3,
        yaw,
        pitch: -12.,
        width: 4.,
        height: 10.,
        aim_yaw: yaw,
        aim_pitch: -12.,
        visible: true,
      },
      TrackedPerson {
        id: 7,
        yaw: yaw + 26.,
        pitch: -8.,
        width: 5.,
        height: 9.,
        aim_yaw: yaw + 24.,
        aim_pitch: -9.,
        visible: true,
      },
    ],
  };
  let mut end = frame(6, 182.);
  end.people.reverse();
  PanoramaTracking {
    easing: Easing::Linear,
    span: Span {
      start: Time::ZERO,
      duration: Time::seconds(8),
    },
    subjects: vec![],
    frames: [frame(0, 145.), frame(4, 178.), end].into(),
  }
}

#[test]
fn reviewed_numbers_share_one_seekable_subject_without_changing_raw_boxes() -> Result<(), Error> {
  let mut pass = tracking();
  pass.easing = Easing::Monotone;
  let frames = std::sync::Arc::make_mut(&mut pass.frames);
  let mut old = frames[0].people[1];
  old.visible = false;
  old.aim_yaw = -60.;
  frames[1].people[1].id = 18;
  frames[1].people.push(old);
  frames[2].people[0].id = 23;
  let original = pass.clone();
  pass.subjects = vec![vec![7, 18, 23]];
  let p = setup().edit(&[set_tracking(Some(pass.clone()))])?;
  assert_ne!(original, pass);
  assert_eq!(original.frames, pass.frames);
  let pick = |number| {
    Camera::default()
      .for_panorama(false)
      .with_follow(Some(PanoramaFollow::Person(number)))
  };
  for t in [6, 0, 3, 4, 5, 2, 6] {
    let at = Time::seconds(t);
    let sample = pass.sample(at).unwrap();
    assert_eq!(sample.people.len(), 2);
    let body = sample.people.iter().find(|p| p.id == 7).unwrap();
    let expected = tracking().sample(at).unwrap();
    let reference = expected.people.iter().find(|p| p.id == 7).unwrap();
    assert_eq!(body.yaw, reference.yaw);
    let a = pass.camera_at(pick(7), at).unwrap();
    assert_eq!(a.yaw, body.aim_yaw);
    for id in [18, 23] {
      assert_eq!(Some(a), pass.camera_at(pick(id), at));
    }
  }
  let pic = p.source_picture(&id("section"), Time::seconds(3))?;
  let selected = p.panorama_view(pick(23), &pic.content)?;
  assert_eq!(selected, pass.camera_at(pick(7), Time::seconds(5)).unwrap());
  let saved = p.edit(&edits(json!([
    {"op":"set_motion","id":"look","motion":null},
    {"op":"set_camera","id":"look","camera":pick(18)}
  ])))?;
  let movie = saved.frame(&id("edit"), Time::seconds(1))?;
  assert_eq!(movie.picture.camera, selected);
  Ok(())
}

#[test]
fn subjects_require_distinct_visible_runs_with_no_time_overlap() {
  for bad in [
    vec![vec![]],
    vec![vec![7]],
    vec![vec![7, 8]],
    vec![vec![7, 7]],
    vec![vec![3, 7]],
    vec![vec![23, 7]],
    vec![vec![7, 23], vec![7, 23]],
  ] {
    let mut t = tracking();
    std::sync::Arc::make_mut(&mut t.frames)[2].people[0].id = 23;
    t.subjects = bad;
    assert!(setup().edit(&[set_tracking(Some(t))]).is_err());
  }
}

fn set_tracking(t: Option<PanoramaTracking>) -> Edit {
  Edit::SetPanoramaTracking {
    id: id("pair"),
    tracking: t,
  }
}

#[test]
fn a_selected_subject_stays_on_recording_time_across_a_retimed_trim_and_seeks() -> Result<(), Error>
{
  let p = setup().edit(&[set_tracking(Some(tracking()))])?;
  for (source, at) in [("pair", 5), ("section", 3)] {
    let pic = p.source_picture(&id(source), Time::seconds(at))?;
    assert_eq!(
      pic.camera.panorama().unwrap().follow,
      Some(PanoramaFollow::Ahead)
    );
    assert_eq!(pic.camera.yaw, 180.);
    let manual = Camera {
      yaw: 23.,
      ..Default::default()
    }
    .checked_panorama(&pic.shot, pic.camera.projection)?;
    assert_eq!(manual.panorama().unwrap().follow, None);
    assert_eq!(p.panorama_view(manual, &pic.content)?.yaw, 23.);
  }
  // An authored turn does not acquire a subject when its source is analyzed.
  let cut = id("edit");
  let middle = Time::seconds(1);
  let original = p.frame(&cut, middle)?;
  assert_eq!(original.picture.camera.pitch, 12.);
  assert_eq!(original.picture.camera.panorama().unwrap().follow, None);
  let set = |follow| {
    edits(json!([
      {"op":"set_motion","id":"look","motion":null},
      {"op":"set_camera","id":"look","camera":{"zoom":1.4,"roll":4.0,
        "projection":{"kind":"panorama","horizon":"locked","follow":follow}}}
    ]))
  };
  let follow = set(PanoramaFollow::Person(7));
  assert!(p.edit(&follow[1..]).is_err());
  assert!(p.edit(&set(PanoramaFollow::Person(8))).is_err());
  let tracked = p.edit(&follow)?;
  let tracked: Project = serde_json::from_slice(&serde_json::to_vec(&tracked).unwrap()).unwrap();
  let frame = tracked.frame(&cut, middle)?;
  let camera = frame.picture.camera;
  assert_eq!(
    (camera.yaw, camera.pitch, camera.zoom, camera.roll),
    (204., -9., 1.4, 4.)
  );
  assert_eq!(
    frame.picture.content.panorama_frame().unwrap().at,
    Time::seconds(5)
  );
  assert_eq!(frame.audio, original.audio);
  let _ = tracked.frame(&cut, Time::ZERO)?;
  assert_eq!(tracked.frame(&cut, middle)?, frame);
  assert!(tracked.edit(&[set_tracking(None)]).is_err());
  assert_eq!(p.edit(&[set_tracking(None)])?, setup());
  Ok(())
}

#[test]
fn tracking_validation_rejects_ambiguous_or_out_of_range_data() {
  let p = setup();
  for k in 0..8 {
    let mut t = tracking();
    let frames = std::sync::Arc::make_mut(&mut t.frames);
    match k {
      0 => frames[1].at = Time::ZERO,
      1 => frames[0].at = Time::seconds(1),
      2 => frames[2].people[1].id = 7,
      3 => frames[1].people[0].visible = false,
      4 => frames[2].people[0].width = 0.,
      5 => frames[0].yaw = f64::NAN,
      6 => frames[0].travel_yaw = Some(f64::NAN),
      _ => t.span.duration = Time::seconds(10),
    }
    assert!(p.edit(&[set_tracking(Some(t))]).is_err(), "{k}");
  }
  let mut t = tracking();
  let frames = std::sync::Arc::make_mut(&mut t.frames);
  frames[2].yaw = -178.;
  frames[2].people[1].yaw = -178.;
  let mid = t.sample(Time::seconds(5)).unwrap();
  assert_eq!(mid.yaw.abs(), 180.);
  assert_eq!(
    mid.people.iter().find(|p| p.id == 3).unwrap().yaw.abs(),
    180.
  );
  assert!(t.sample(Time::seconds(8)).is_none());
  assert!(
    p.edit(&[Edit::SetPanoramaTracking {
      id: id("section"),
      tracking: Some(t)
    }])
    .is_err()
  );
  assert!(
    p.edit(&edits(json!([{"op":"set_camera","id":"look","camera":{
      "projection":{"kind":"panorama","horizon":"level","follow":"ahead"}
    }}])))
    .is_err()
  );
}

#[test]
fn readout_is_explicit_per_recording_and_preserves_the_camera_and_tracking() -> Result<(), Error> {
  let project = setup().edit(&[set_tracking(Some(tracking()))])?;
  let timing = PanoramaReadout {
    first_row_ms: 1.,
    last_row_ms: 18.,
  };
  let edit = |target, readout| Edit::SetPanoramaReadout {
    id: id(target),
    readout,
  };
  let op = edits(json!([{"op":"set_panorama_readout","id":"pair","readout":timing}]));
  let saved = project.edit(&op)?;
  let saved: Project = serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
  let pics = |p: &Project| -> Result<_, Error> {
    Ok([
      p.source_picture(&id("pair"), Time::seconds(3))?,
      p.source_picture(&id("section"), Time::seconds(1))?,
      p.frame(&id("edit"), Time::ZERO)?.picture,
    ])
  };
  for (mut after, before) in pics(&saved)?.into_iter().zip(pics(&project)?) {
    let Content::Panorama { readout, .. } = &mut after.content else {
      panic!("missing panorama")
    };
    assert_eq!(readout.take(), Some(timing));
    assert_eq!(after, before);
  }
  assert_eq!(saved.edit(&[edit("pair", None)])?, project);
  assert!(
    serde_json::from_value::<Edit>(json!({"op":"set_panorama_readout","id":"pair"})).is_err()
  );
  for target in ["section", "look", "insert", "edit"] {
    assert!(project.edit(&[edit(target, Some(timing))]).is_err());
  }
  for (first_row_ms, last_row_ms) in [(-1., 2.), (0., 34.), (f64::NAN, 1.), (4., f64::INFINITY)] {
    let invalid = PanoramaReadout {
      first_row_ms,
      last_row_ms,
    };
    assert!(project.edit(&[edit("pair", Some(invalid))]).is_err());
  }
  Ok(())
}

#[test]
fn a_monotone_follow_keeps_speed_across_detections_but_leaves_picking_linear() {
  let mut linear = tracking();
  let frames = std::sync::Arc::make_mut(&mut linear.frames);
  frames[2].yaw = -178.;
  frames[2]
    .people
    .iter_mut()
    .find(|p| p.id == 3)
    .unwrap()
    .aim_yaw = -178.;
  let saved = serde_json::to_value(&linear).unwrap();
  assert!(saved.get("easing").is_none());
  assert_eq!(
    serde_json::from_value::<PanoramaTracking>(saved).unwrap(),
    linear
  );
  let mut pass = linear.clone();
  pass.easing = Easing::Monotone;
  assert_ne!(linear, pass);
  let sample = |ms| pass.sample(Time::millis(ms)).unwrap();
  let a = sample(3999);
  let b = sample(4000);
  let c = sample(4001);
  let velocity = |f: &FollowFrame| (f.yaw - b.yaw + 180.).rem_euclid(360.) - 180.;
  assert!(velocity(&c) > 0. && (velocity(&a) + velocity(&c)).abs() < 1e-5);
  for ms in (0..6000).step_by(13) {
    let f = sample(ms);
    let g = linear.sample(f.at).unwrap();
    let person = f.people.iter().find(|p| p.id == 3).unwrap();
    assert_eq!(person.yaw, g.people.iter().find(|p| p.id == 3).unwrap().yaw);
    assert!((person.aim_yaw - f.yaw).abs() < 1e-8);
    assert!((145.0..=182.).contains(&f.yaw));
    assert_eq!(f.leader, g.leader);
  }
  let last = sample(5999);
  assert!((last.yaw - 182.).abs() < 1e-4);
  assert_eq!(sample(6000).yaw, -178.);
}

#[test]
fn a_person_lock_holds_through_a_loss_even_when_someone_else_leads() -> Result<(), Error> {
  let mut pass = tracking();
  let mut frames = pass.frames.to_vec();
  let mut only = frames[0].clone();
  only.at = Time::seconds(2);
  only.people.retain(|p| p.id == 3);
  frames.insert(1, only);
  let mut gap = frames[2].clone();
  gap.people[1].visible = false;
  gap.people[1].aim_yaw = 87.;
  // A stored release must not send a new lock to the automatic camera.
  gap.at = Time::seconds(5);
  frames.insert(3, gap);
  pass.frames = frames.into();
  let subject = Camera {
    zoom: 1.4,
    ..Default::default()
  }
  .for_panorama(false)
  .with_follow(Some(PanoramaFollow::Person(7)));
  let unknown = subject.with_follow(Some(PanoramaFollow::Person(90)));
  assert!(pass.camera_at(unknown, Time::seconds(2)).is_none());
  let p = setup().edit(&[
    set_tracking(Some(pass)),
    Edit::SetMotion {
      id: id("look"),
      layer: None,
      motion: None,
    },
    Edit::SetCamera {
      id: id("look"),
      camera: subject,
    },
  ])?;
  for (ms, yaw) in [
    (1000, 202.),
    (1500, 206.),
    (500, 202.),
    (1100, 202.),
    (1000, 202.),
  ] {
    let pic = p.frame(&id("edit"), Time::millis(ms))?.picture;
    let lock = p.panorama_view(subject, &pic.content)?;
    assert_eq!(lock, pic.camera);
    assert_eq!(lock.yaw, yaw);
    assert_eq!(lock.zoom, 1.4);
    assert_ne!(Some(7), pic.content.panorama_frame().unwrap().leader);
    assert!(p.panorama_view(unknown, &pic.content).is_err());
  }
  Ok(())
}

fn crossing() -> PanoramaTracking {
  let mut pass = tracking();
  pass.easing = Easing::Monotone;
  pass.subjects = vec![vec![7, 23]];
  let f = std::sync::Arc::make_mut(&mut pass.frames);
  f[1].at = Time::millis(200);
  f[2].at = Time::millis(400);
  f[0].people[1].yaw = 178.;
  f[0].people[1].aim_yaw = 178.;
  f[1].people[1].visible = false;
  f[1].people[1].aim_yaw = 12.;
  f[2].people[0].id = 23;
  f[2].people[0].yaw = -178.;
  f[2].people[0].aim_yaw = -178.;
  pass
}

#[test]
fn a_crossing_moves_the_lock_through_the_seam_without_a_target_under_the_pointer()
-> Result<(), Error> {
  let pass = crossing();
  let project = setup().edit(&[set_tracking(Some(pass.clone()))])?;
  let pick = Camera::default()
    .for_panorama(false)
    .with_follow(Some(PanoramaFollow::Person(23)));
  for ms in [200, 0, 350, 50, 400, 210, 200] {
    let at = Time::millis(ms);
    let picture = project.source_picture(&id("pair"), at)?;
    let f = picture.content.panorama_frame().unwrap();
    assert_eq!(f.leader, Some(3));
    let person = f.people.iter().find(|p| p.id == 7).unwrap();
    assert_eq!(person.visible, !(100..300).contains(&ms));
    let lock = project.panorama_view(pick, &picture.content)?;
    assert_eq!(Some(lock), pass.camera_at(pick, at));
    assert_eq!(
      lock.panorama().unwrap().follow,
      Some(PanoramaFollow::Person(7))
    );
    let yaw = lock.yaw.rem_euclid(360.);
    assert_eq!(yaw.total_cmp(&180.), ms.cmp(&200));
    if ms > 0 && ms < 400 {
      assert!(yaw > 178. && yaw < 182.);
    }
  }
  assert_eq!(pass.frames[1].people[1].aim_yaw, 12.);
  Ok(())
}

#[test]
fn a_gap_a_lost_subject_and_an_unanalyzed_instant_are_distinct() -> Result<(), Error> {
  let mut pass = crossing();
  let mut frames = pass.frames.to_vec();
  for frame in &mut frames {
    frame.at = frame.at.sample_plus(Time::seconds(3))?;
  }
  let mut lost = frames[2].clone();
  lost.at = Time::millis(4200);
  lost.people.retain(|p| p.id == 3);
  frames.push(lost);
  pass.frames = frames.into();
  pass.span = Span {
    start: Time::seconds(3),
    duration: Time::millis(1500),
  };
  let project = setup().edit(&[set_tracking(Some(pass))])?;
  let times = [100, 600, 750, 0].map(Time::millis);
  let check = project.panorama_framing(&id("look"), 23, &times)?;
  assert_eq!(check.source, id("pair"));
  assert_eq!(check.person, 7);
  assert_eq!(check.samples[0].source_at, Time::millis(3200));
  assert_eq!(check.samples[0].framing, SubjectFraming::Gap);
  assert_eq!(check.samples[1].framing, SubjectFraming::Lost);
  assert_eq!(check.samples[2].framing, SubjectFraming::Untracked);
  assert!(!matches!(
    check.samples[3].framing,
    SubjectFraming::Lost | SubjectFraming::Gap | SubjectFraming::Untracked
  ));
  Ok(())
}

fn behind_one_skier(missing: usize) -> PanoramaTracking {
  let mut pass = crossing();
  let template = pass.frames[0].clone();
  let end = missing + 1;
  let mut frames = vec![];
  for i in 0..=end {
    let yaw = 178. + 4. * i as f64 / end as f64;
    let mut f = template.clone();
    f.at = Time::millis(i as u64 * 200);
    let back = f.people.pop().unwrap();
    let front = &mut f.people[0];
    front.width = 5.;
    front.height = 12.;
    front.yaw = yaw - 360.;
    front.pitch = back.pitch;
    if i == 0 || i == end {
      let x = if i == 0 { yaw } else { yaw - 360. };
      f.people.push(TrackedPerson {
        id: if i == 0 { 7 } else { 23 },
        yaw: x,
        aim_yaw: x,
        height: 6.,
        width: 2.,
        ..back
      });
    }
    frames.push(f);
  }
  pass.frames = frames.into();
  pass
}

#[test]
fn a_continuous_foreground_crossing_extends_the_move_without_a_pick() -> Result<(), Error> {
  let lock = Camera::default()
    .for_panorama(false)
    .with_follow(Some(PanoramaFollow::Person(23)));
  for missed in [3, 4] {
    let pass = behind_one_skier(missed);
    let project = setup().edit(&[set_tracking(Some(pass.clone()))])?;
    let end = (missed as u64 + 1) * 200;
    let mut last = 178.;
    for ms in (0..=end).step_by(20) {
      let at = Time::millis(ms);
      let picture = project.source_picture(&id("pair"), at)?;
      let sample = picture.content.panorama_frame().unwrap();
      let lens = project.panorama_view(lock, &picture.content)?;
      let yaw = lens.yaw.rem_euclid(360.);
      assert!(yaw >= last && yaw - last < 0.2);
      last = yaw;
      if (100..end - 100).contains(&ms) {
        let visible: Vec<_> = sample
          .people
          .iter()
          .filter(|p| p.visible)
          .map(|p| p.id)
          .collect();
        assert_eq!(visible, [3]);
        assert!(sample.people.iter().any(|p| p.id == 7 && !p.visible));
        assert_eq!(sample.leader, Some(3));
      }
    }
    assert_eq!(last, 182.);
    for t in [end - 50, 1, end / 2] {
      let at = Time::millis(t);
      let picture = project.source_picture(&id("pair"), at)?;
      assert_eq!(
        Some(project.panorama_view(lock, &picture.content)?),
        pass.camera_at(lock, at)
      );
    }
  }
  Ok(())
}

#[test]
fn a_long_or_ambiguous_crossing_must_hold_the_last_verified_aim() {
  let lock = Camera::default()
    .for_panorama(false)
    .with_follow(Some(PanoramaFollow::Person(7)));
  for case in 0..10 {
    let mut pass = behind_one_skier(if case == 0 { 5 } else { 3 });
    let f = std::sync::Arc::make_mut(&mut pass.frames);
    let p = f[2].people[0];
    match case {
      0 => (),
      1 => f[2].people[0].visible = false,
      2 => f[2].people[0].id = 18,
      3 => f[2].people[0].height = 4.,
      4 => f[2].people[0].yaw += 9.,
      5 => f[2].people[0].pitch -= 15.,
      6 => f[2].people.push(TrackedPerson { id: 12, ..p }),
      7 => f[4].people[1].aim_yaw += 30.,
      8 => f[4].at = Time::millis(1300),
      _ => f[4].people[1].yaw += 30.,
    }
    let at = Time::millis(400);
    assert_eq!(pass.camera_at(lock, at).unwrap().yaw, 178., "case {case}");
    assert!(!pass.sample(at).unwrap().people.iter().any(|p| p.id == 7));
  }
}

#[test]
fn disconnected_or_unreliable_sightings_hold_the_lock() {
  let lock = Camera::default()
    .for_panorama(false)
    .with_follow(Some(PanoramaFollow::Person(7)));
  for which in 0..5 {
    let mut pass = crossing();
    let f = std::sync::Arc::make_mut(&mut pass.frames);
    match which {
      0 => pass.subjects.clear(),
      1 => f[2].at = Time::millis(700),
      2 => f[2].people[0].aim_yaw = 64.,
      3 => f[2].people[0].yaw = 64.,
      _ => f[2].people[0].visible = false,
    }
    let at = Time::millis(200);
    let sample = pass.sample(at).unwrap();
    assert!(!sample.people.iter().any(|p| p.id == 7));
    assert_eq!(pass.camera_at(lock, at).unwrap().yaw, 178.);
  }
}

#[test]
fn two_missing_samples_keep_the_motion_of_the_neighbouring_turns() {
  let mut pass = crossing();
  let mut frames = vec![];
  for (i, ms) in [0, 100, 180, 400, 570, 780, 1050, 1300]
    .into_iter()
    .enumerate()
  {
    let mut f = pass.frames[0].clone();
    f.at = Time::millis(ms);
    if (3..5).contains(&i) {
      f.people.pop();
    } else {
      let p = &mut f.people[1];
      p.id = if i < 3 { 7 } else { 23 };
      p.aim_yaw = 176. + ms as f64 * 0.01;
      p.yaw = p.aim_yaw;
    }
    frames.push(f);
  }
  pass.frames = frames.into();
  let pick = Camera::default()
    .for_panorama(false)
    .with_follow(Some(PanoramaFollow::Person(7)));
  for ms in [780, 179, 181, 400, 570, 700, 779, 781, 180, 310] {
    let c = pass.camera_at(pick, Time::millis(ms)).unwrap();
    assert!(
      (c.yaw - 176. - ms as f64 * 0.01).abs() < 1e-6,
      "{ms} {}",
      c.yaw
    );
  }
  pass.easing = Easing::Linear;
  assert_eq!(pass.camera_at(pick, Time::millis(400)).unwrap().yaw, 180.);
}
