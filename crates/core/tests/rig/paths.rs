use super::*;

fn request(scope: Value, layer: Option<&str>) -> PathRequest {
  serde_json::from_value(json!({"scope":scope,"target":layer.map(|layer|json!({"layer":layer}))}))
    .unwrap()
}
fn use_shot(place: &str) -> Value {
  json!({"kind":"placement","sequence":"film","placement":place})
}
fn source(id: &str) -> Value {
  json!({"kind":"source","id":id})
}

#[test]
fn a_motion_path_belongs_to_one_camera_even_where_both_contribute() -> Result<(), Error> {
  let p=pair().edit(&batch(json!([
    {"op":"set_tracking","id":"close","tracking":{"target":{"layer":"glove","uv":[1,0.25]},"screen":[0.73,0.21]}},
    {"op":"set_motion","id":"close","motion":{"kind":"inline","animation":{"duration":Time::seconds(4),"channels":[
      {"property":"roll","keys":[{"at":Time::ZERO,"value":0},{"at":Time::seconds(4),"value":-95}]},
      {"property":"zoom","keys":[{"at":Time::ZERO,"value":2},{"at":Time::seconds(4),"value":4}]}
    ]}}}
  ])))?;
  let mut req = request(use_shot("second"), None);
  let exact = Time::millis(2377);
  req.at = Some(exact);
  req.samples = Some(9);
  let path = p.motion_path(&req)?;
  assert!(path.sparse);
  assert_eq!(path.source, id("stage"));
  assert_eq!(path.shot, Some(id("close")));
  assert_eq!(path.target.as_ref().unwrap().uv, [1., 0.25]);
  assert_eq!(path.samples.len(), 10);
  assert_eq!(path.samples.first().unwrap().at, Time::seconds(2));
  assert_eq!(path.samples.last().unwrap().at, Time::new(143, 24)?);
  assert!(path.samples.iter().any(|s| s.at == exact));
  for s in &path.samples {
    let local = s.at.minus(Time::seconds(2))?;
    assert_eq!(s.shot_at, Some(local));
    assert_eq!(s.timing.input, local.plus(Time::seconds(1))?);
    let pic = p.picture(&id("close"), local)?;
    req.at = Some(s.at);
    assert_eq!(&p.picture_motion(&req, &pic)?, s);
    if s.at != path.span.start {
      assert!(
        p.picture_motion(&req, &p.picture(&id("close"), Time::ZERO)?)
          .is_err()
      );
    }
    let point = s.point.as_ref().unwrap();
    assert!(point.active);
    assert_eq!(Some(point.world), pic.target);
    assert_eq!(s.camera, Some(pic.camera));
    assert_eq!(s.eye, Some(pic.camera.world([0., 0., 400.])));
    let gate = point.gate.unwrap();
    near(gate[0], 0.73);
    near(gate[1], 0.21);
  }
  req.at = Some(exact);
  req.scope = serde_json::from_value(use_shot("first")).unwrap();
  req.target = path.target;
  let previous = p.motion_path(&req)?;
  let outgoing = previous.samples.iter().find(|s| s.at == exact).unwrap();
  assert!(outgoing.eye.is_none());
  assert_eq!(outgoing.timing.input, exact);
  assert_ne!(
    outgoing.point.as_ref().unwrap().world,
    path
      .samples
      .iter()
      .find(|s| s.at == exact)
      .unwrap()
      .point
      .as_ref()
      .unwrap()
      .world
  );
  let first = p.frame(&id("film"), exact)?.transition.unwrap().picture;
  assert_eq!(outgoing.camera, Some(first.camera));
  req.at = Some(previous.span.end()?);
  assert!(p.motion_path(&req).is_err());
  Ok(())
}

#[test]
fn a_camera_only_reading_keeps_tracking_without_substituting_its_subject() -> Result<(), Error> {
  let project=pair().edit(&batch(json!([
    {"op":"set_tracking","id":"close","tracking":{"target":{"layer":"glove","uv":[1,0.25]},"screen":[0.73,0.21]}}
  ])))?;
  let mut req = request(use_shot("second"), None);
  req.samples = Some(6);
  let normal = project.motion_path(&req)?;
  assert_eq!(normal.target.as_ref().unwrap().layer, id("glove"));
  req.camera_only = true;
  let camera = project.motion_path(&req)?;
  assert!(camera.target.is_none());
  assert_eq!(camera.samples.len(), normal.samples.len());
  for (a, b) in camera.samples.iter().zip(&normal.samples) {
    assert!(a.point.is_none() && b.point.is_some());
    assert!(a.tracked.is_some());
    assert_eq!(a.tracked, b.tracked);
    assert_eq!(a.eye, b.eye);
    assert_eq!(a.camera, b.camera);
    req.at = Some(a.at);
    let frame = project.picture(&id("close"), a.shot_at.unwrap())?;
    assert_eq!(project.picture_motion(&req, &frame)?, *a);
  }
  req.target = normal.target;
  assert!(project.motion_path(&req).is_err());
  req.target = None;
  req.at = None;
  req.scope = serde_json::from_value(source("stage")).unwrap();
  assert!(project.motion_path(&req).is_err());
  Ok(())
}

#[test]
fn a_trimmed_lens_uses_its_own_space_after_outer_retiming() -> Result<(), Error> {
  let mut inner = use_shot("third");
  inner["inside"] = json!({"shot":"close","via":[]});
  let p = pair();
  let path = p.motion_path(&request(inner.clone(), Some("glove")))?;
  let clip = p.motion_path(&request(source("insert"), Some("glove")))?;
  let take = p.motion_path(&request(source("close"), Some("glove")))?;
  assert_eq!(path.span.start, Time::seconds(6));
  assert_eq!(path.span.duration, Time::millis(1500));
  assert_eq!(path.shot, Some(id("close")));
  assert_eq!(path.samples.len(), 36);
  assert_eq!(path.samples[0].shot_at, Some(Time::millis(500)));
  assert_eq!(path.samples[0].timing.input, Time::millis(1500));
  assert_eq!(clip.samples[0].point, path.samples[0].point);
  assert_eq!(take.samples[15].point, path.samples[0].point);
  let outer = p.motion_path(&request(use_shot("third"), None))?;
  assert_eq!(outer.shot, Some(id("replay")));
  assert_eq!(outer.samples[0].shot_at, Some(Time::ZERO));
  assert!(outer.samples[0].point.is_none());
  assert!(
    p.motion_path(&request(use_shot("third"), Some("glove")))
      .is_err()
  );
  let held = p.edit(&batch(json!([
    {"op":"set_time_map","id":"replay","time_map":[
      {"at":Time::ZERO,"input":Time::ZERO},
      {"at":Time::millis(500),"input":Time::millis(500)},
      {"at":Time::seconds(1),"input":Time::millis(500)},
      {"at":Time::millis(1500),"input":Time::millis(1500)}
    ]}
  ])))?;
  let held = held.motion_path(&request(inner.clone(), Some("glove")))?;
  for sample in &held.samples[12..24] {
    assert_eq!(sample.shot_at, Some(Time::seconds(1)));
    assert_eq!(sample.timing.input, Time::seconds(2));
    assert_eq!(sample.timing.speed, 0.);
    assert!(sample.timing.holding && sample.point.as_ref().unwrap().timing.unwrap().holding);
    assert_eq!(
      sample.point.as_ref().unwrap().world,
      held.samples[12].point.as_ref().unwrap().world
    );
  }
  near(held.samples[28].timing.speed, 2.);
  inner["inside"]["via"] = json!(["absent"]);
  assert!(p.motion_path(&request(inner, Some("glove"))).is_err());
  Ok(())
}

#[test]
fn keep_controller_coordinates_but_skip_unpainted_art_and_honour_cancellation() -> Result<(), Error>
{
  let p = pair();
  let mut req = request(source("stage"), Some("b"));
  let path = p.motion_path(&req)?;
  assert!(path.shot.is_none());
  for s in &path.samples {
    assert!(s.camera.is_none());
    assert!(s.eye.is_none());
    let point = s.point.as_ref().unwrap();
    assert!(!point.active);
    assert!(point.gate.is_none());
    assert_eq!(
      point.world,
      p.anchor_point(&id("stage"), s.at, req.target.as_ref().unwrap())?
    );
  }
  let n = std::cell::Cell::new(0);
  let cancelled = p.motion_path_while(&req, || {
    n.set(n.get() + 1);
    n.get() < 4
  })?;
  assert!(cancelled.is_none());
  assert_eq!(n.get(), 4);
  for k in [0, 1, 513, u16::MAX] {
    req.samples = Some(k);
    assert!(p.motion_path(&req).is_err());
  }
  req.samples = None;
  req.target.as_mut().unwrap().space = AnchorSpace::Surface;
  assert!(p.motion_path(&req).is_err());
  req.target = None;
  assert!(p.motion_path(&req).is_err());
  assert!(p.motion_path(&request(source("art"), Some("a"))).is_err());
  Ok(())
}

#[test]
fn sparse_samples_never_bridge_a_hidden_instant_or_a_controller_jump() -> Result<(), Error> {
  let motion = |property: &str, keys: Value| {
    json!({"kind":"inline","animation":{
      "duration":Time::seconds(6),"channels":[{"property":property,"keys":keys}]
    }})
  };
  let mut req = request(use_shot("second"), None);
  req.samples = Some(5);
  // The five samples occur in scene seconds 1, 1.96, 2.96, 3.96, 4.96.
  // The hidden interval and the jumps all fall between samples.
  let p = pair().edit(&batch(json!([
    {"op":"set_tracking","id":"close","tracking":{"target":{"layer":"glove"}}},
    {"op":"set_motion","id":"stage","layer":"glove","motion":motion("opacity",json!([
      {"at":Time::ZERO,"value":1},{"at":Time::millis(1120),"value":0},
      {"at":Time::millis(1160),"value":1}
    ]))},
    {"op":"set_motion","id":"stage","layer":"a","motion":motion("y",json!([
      {"at":Time::ZERO,"value":29,"easing":"hold"},{"at":Time::millis(2340),"value":-12}
    ]))},
    {"op":"set_motion","id":"close","motion":motion("roll",json!([
      {"at":Time::ZERO,"value":10,"easing":"hold"},{"at":Time::millis(2590),"value":0}
    ]))}
  ])))?;
  let path = p.motion_path(&req)?;
  assert!(path.sparse);
  assert!(
    path
      .samples
      .iter()
      .all(|s| s.point.as_ref().unwrap().active)
  );
  let joins: Vec<_> = path.connect.iter().map(|s| (s.point, s.camera)).collect();
  assert_eq!(
    joins,
    [
      (false, false),
      (false, true),  // Artwork goes transparent. The camera tracks anyway.
      (false, false), // Parent teleports with its child.
      (true, false),  // Lens changes without a jump in the rig.
      (false, false), // Lead binding releases.
    ]
  );
  req.at = Some(Time::millis(2120));
  let dense = p.motion_path(&req)?;
  assert!(!dense.samples[1].point.as_ref().unwrap().active);
  assert!(!dense.connect[1].point && !dense.connect[2].point);
  assert!(dense.connect[1].camera && dense.connect[2].camera);
  req.target = Some(serde_json::from_value(json!({"layer":"mitt"})).unwrap());
  let unrelated = p.motion_path(&req)?;
  assert!(unrelated.connect[1..=2].iter().all(|s| s.point));
  assert!(!unrelated.connect[3].point); // Echo binding starts.
  assert!(unrelated.connect[4..].iter().all(|s| s.point));
  Ok(())
}

#[test]
fn a_complex_set_keeps_an_exact_time_and_both_ends_within_the_pose_budget() -> Result<(), Error> {
  let layers = (0..3500)
    .map(|n| layer(&format!("dot-{n}"), n as f64, 0., 1.))
    .collect();
  let p = stage(layers, json!({}))?;
  let mut req = request(source("stage"), Some("dot-3499"));
  req.samples = Some(512);
  req.at = Some(Time::millis(3761));
  let path = p.motion_path(&req)?;
  assert!(path.sparse);
  assert!(path.samples.len() < 180);
  assert_eq!(path.samples.first().unwrap().at, Time::ZERO);
  assert_eq!(path.samples.last().unwrap().at, Time::new(179, 30)?);
  assert!(path.samples.iter().any(|s| Some(s.at) == req.at));
  Ok(())
}

#[test]
fn distinguish_a_focus_step_from_a_camera_jump_or_a_hidden_point() -> Result<(), Error> {
  let mut req = request(use_shot("second"), Some("mitt"));
  req.samples = Some(5);
  let lens = json!({"focus_distance":400,"aperture":18});
  let keyed = pair().edit(&batch(json!([
    {"op":"set_lens","id":"close","lens":lens},
    {"op":"set_motion","id":"close","motion":{"kind":"inline","animation":{
      "duration":Time::seconds(4),"channels":[
        {"property":"focus_distance","keys":[{"at":Time::ZERO,"value":340,"easing":"hold"},
          {"at":Time::millis(570),"value":490}]},
        {"property":"aperture","keys":[{"at":Time::ZERO,"value":10,"easing":"hold"},
          {"at":Time::millis(1280),"value":23}]}
      ]}}}
  ])))?;
  let path = keyed.motion_path(&req)?;
  assert!(path.sparse);
  assert!(path.connect[1].camera && path.connect[1].point);
  assert!(!path.connect[0].focus && !path.connect[1].focus);
  assert!(path.connect[2..].iter().all(|link| link.focus));
  let bound = pair().edit(&batch(json!([
    {"op":"set_lens","id":"close","lens":lens,"target":{"layer":"glove"}},
    {"op":"set_motion","id":"stage","layer":"glove","motion":{"kind":"inline","animation":{
      "duration":Time::seconds(6),"channels":[
        {"property":"opacity","keys":[{"at":Time::ZERO,"value":0}]}
      ]}}},
    {"op":"set_motion","id":"stage","layer":"a","motion":{"kind":"inline","animation":{
      "duration":Time::seconds(6),"channels":[
        {"property":"z","keys":[{"at":Time::ZERO,"value":60,"easing":"hold"},
          {"at":Time::millis(1460),"value":-40}]}
      ]}}}
  ])))?;
  let path = bound.motion_path(&req)?;
  assert!(path.connect[1].camera && path.connect[1].point);
  assert!(!path.connect[1].focus);
  assert!(path.connect[2].focus && !path.connect[2].point);
  assert!(!path.connect[4].focus && path.connect[4].point);
  let distance = |i: usize| path.samples[i].camera.unwrap().lens.unwrap().focus_distance;
  near(distance(1) - distance(0), 100.);
  req.target = Some(serde_json::from_value(json!({"layer":"glove"})).unwrap());
  let hidden = bound.motion_path(&req)?;
  assert!(hidden.connect.iter().all(|link| !link.point));
  assert!(hidden.connect[2].focus && !hidden.connect[1].focus);
  let bare = pair().motion_path(&req)?;
  assert!(bare.connect.iter().all(|link| !link.focus));
  Ok(())
}
