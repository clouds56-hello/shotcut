use review_core::*;
use serde_json::{Value, json};

fn id(s: &str) -> Id {
  s.parse().unwrap()
}

fn edits(data: Value) -> Vec<Edit> {
  serde_json::from_value(data).unwrap()
}

fn scene() -> Project {
  let duration = Time::seconds(4);
  let size = json!({"width":800,"height":400});
  let span = json!({"start":Time::ZERO,"duration":duration});
  Project::default().edit(&edits(json!([
    {"op":"create","id":"plate","name":"Silhouette","object":{"kind":"media","path":"ink.png","media":{"kind":"image","size":size}}},
    {"op":"create","id":"room","name":"Workshop","object":{"kind":"scene_2d","size":size,"duration":duration,"layers":[
      {"id":"far","source":"plate","span":span,"transform":{"x":-60,"z":-400,"width":100,"height":200}},
      {"id":"near","source":"plate","span":span,"transform":{"x":100,"z":50,"width":100,"height":200}},
      {"id":"pilot","source":"plate","visible":false,"span":span,"transform":{"width":1,"height":1},
        "motion":{"kind":"inline","animation":{"duration":duration,"channels":[{"property":"z","keys":[
          {"at":Time::ZERO,"value":0},{"at":duration,"value":400}
        ]}]}}}
    ],"rig":{"constraints":[{"kind":"parent","layer":"near","target":{"layer":"pilot"}}]}}},
    {"op":"create","id":"take","name":"First","object":{"kind":"shot","size":size,"source":"room","offset":Time::seconds(1),"duration":Time::seconds(3),
      "camera":{"projection":{"kind":"perspective","distance":1000}},"tracking":{"target":{"layer":"far"}}}},
    {"op":"create","id":"other","name":"Second","object":{"kind":"shot","size":size,"source":"room","duration":duration}}
  ]))).unwrap()
}

fn lens() -> Value {
  json!({"aperture":120,"focus_distance":1000})
}

#[test]
fn pupil_uses_reciprocal_axial_distance_and_fitted_gate_scale() {
  let mut camera = Camera {
    lens: Some(Lens {
      aperture: 80.,
      focus_distance: 500.,
    }),
    projection: Projection::Perspective { distance: 1000. },
    ..Default::default()
  };
  let source = Size {
    width: 800,
    height: 400,
  };
  let gate = Size {
    width: 400,
    height: 400,
  };
  let radius = |c: Camera, z| c.blur_radius(z, source, gate);
  assert_eq!(radius(camera, 500.), 0.);
  assert_eq!(radius(camera, 0.), 20.);
  camera.zoom = 2.;
  assert_eq!(radius(camera, 0.), 40.);
  assert_eq!(radius(camera, 999.), 256.);
  assert_eq!(radius(camera, 1100.), 0.);
  camera.lens = None;
  assert_eq!(radius(camera, 0.), 0.);
}

#[test]
fn focus_and_framing_can_follow_different_parts_with_a_trimmed_scene_clock() {
  let before = scene();
  let p = before
    .edit(&edits(
      json!([{"op":"set_lens","id":"take","lens":lens(),"target":{"layer":"near"}}]),
    ))
    .unwrap();
  for n in [2, 1, 0, 1] {
    let at = Time::seconds(n);
    let p1 = p.picture(&id("take"), at).unwrap();
    let p2 = before.picture(&id("take"), at).unwrap();
    assert_eq!(p1.content, p2.content);
    assert_eq!(p1.camera.x, p2.camera.x);
    assert_eq!(p1.target, Some([-60., 0., -400.]));
    let target = 850. - n as f64 * 100.;
    let cam = p1.camera;
    let take = p.shot(&id("take")).unwrap();
    assert_eq!(p.camera_lens_at(take, at).unwrap(), cam.lens);
    assert_eq!(p.camera_aperture_at(take, at).unwrap(), Some(120.));
    assert_eq!(cam.lens.unwrap().focus_distance, target);
    assert_eq!(
      cam.blur_radius(1000. - target, p1.content.size(), p1.size),
      0.
    );
    assert!(cam.blur_radius(-400., p1.content.size(), p1.size) > 20.);
    assert_eq!(
      p.picture(&id("other"), at).unwrap(),
      before.picture(&id("other"), at).unwrap()
    );
  }
  let cleared = p
    .edit(&edits(json!([{"op":"set_lens","id":"take","lens":null}])))
    .unwrap();
  assert_eq!(cleared, before);
}

fn movement() -> Value {
  json!({"op":"set_motion","id":"take","motion":{"kind":"inline","animation":{"duration":Time::seconds(3),"channels":[
    {"property":"aperture","keys":[{"at":Time::ZERO,"value":40},{"at":Time::seconds(2),"value":0}]},
    {"property":"focus_distance","keys":[{"at":Time::ZERO,"value":1400},{"at":Time::seconds(2),"value":650}]}
  ]}}})
}

#[test]
fn focus_rack_runs_in_shot_time_and_rejects_ambiguous_drivers() {
  let p = scene();
  let rack = p
    .edit(&edits(
      json!([movement(),{"op":"set_lens","id":"take","lens":lens()}]),
    ))
    .unwrap();
  for (i, diameter, distance) in [(0, 40., 1400.), (2, 0., 650.), (1, 20., 1025.)] {
    let actual = rack
      .picture(&id("take"), Time::seconds(i))
      .unwrap()
      .camera
      .lens
      .unwrap();
    let shot = rack.shot(&id("take")).unwrap();
    assert_eq!(
      rack.camera_lens_at(shot, Time::seconds(i)).unwrap(),
      Some(actual)
    );
    assert_eq!(
      rack.camera_aperture_at(shot, Time::seconds(i)).unwrap(),
      Some(diameter)
    );
    assert_eq!(
      actual,
      Lens {
        aperture: diameter,
        focus_distance: distance
      }
    );
  }
  for (cmd, reason) in [
    (json!([movement()]), "need a lens"),
    (
      json!([{"op":"set_lens","id":"other","lens":lens()}]),
      "perspective",
    ),
    (
      json!([{"op":"set_lens","id":"take","lens":{"aperture":-0.1,"focus_distance":500}}]),
      "invalid aperture",
    ),
    (
      json!([{"op":"set_lens","id":"take","lens":lens(),"target":{"layer":"missing"}}]),
      "missing focus target",
    ),
    (
      json!([movement(),{"op":"set_lens","id":"take","lens":lens(),"target":{"layer":"near"}}]),
      "distance curve",
    ),
  ] {
    let err = p.edit(&edits(cmd)).unwrap_err().to_string();
    assert!(err.contains(reason), "{err}");
  }
}

#[test]
fn the_exclusive_aperture_key_remains_readable_after_the_pose_clock_ends() {
  let base = scene();
  let end = Time::seconds(3);
  let shot = base.shot(&id("take")).unwrap();
  assert_eq!(base.camera_lens_at(shot, Time::ZERO).unwrap(), None);
  let p = base.edit(&edits(json!([
    {"op":"set_lens","id":"take","lens":lens(),"target":{"layer":"near"}},
    {"op":"set_motion","id":"take","motion":{"kind":"inline","animation":{"duration":end,"channels":[
      {"property":"aperture","keys":[{"at":Time::ZERO,"value":4},{"at":end,"value":16}]}
    ]}}}
  ]))).unwrap();
  let shot = p.shot(&id("take")).unwrap();
  assert!(p.camera_at(shot, end).is_err());
  assert_eq!(p.camera_aperture_at(shot, end).unwrap(), Some(16.));
  assert_eq!(
    p.camera_lens_at(shot, Time::seconds(1))
      .unwrap()
      .unwrap()
      .aperture,
    8.
  );
}

#[test]
fn point_depth_uses_the_taking_axis_and_the_native_shot_grid() {
  let stage = Size {
    width: 1600,
    height: 800,
  };
  let gate = Size {
    width: 800,
    height: 400,
  };
  let camera = Camera {
    projection: Projection::Perspective { distance: 1200. },
    yaw: 29.,
    pitch: -18.,
    zoom: 1.6,
    lens: Some(Lens {
      aperture: 20.,
      focus_distance: 1000.,
    }),
    ..Default::default()
  };
  let at = |x, z| camera.point_depth(camera.world([x, 70., z]), stage, gate);
  let a = at(0., 400.);
  let b = at(775., 400.);
  assert!((a.world_z - b.world_z).abs() > 50.);
  for reading in [a, b] {
    assert!((reading.eye_distance.unwrap() - 800.).abs() < 1e-7);
    assert!((reading.focus_offset.unwrap() + 200.).abs() < 1e-7);
    assert!((reading.blur_radius_px.unwrap() - 2.4).abs() < 1e-7);
  }
  let sharp = at(70., 200.);
  assert!(sharp.blur_radius_px.unwrap().abs() < 1e-7);
  assert!(at(20., 0.).focus_offset.unwrap() > 0.);
  let behind = at(40., 1220.);
  assert!(behind.behind_eye());
  assert!(behind.blur_radius_px.is_none() && behind.focus_offset.is_none());
  let flat = Camera::default().point_depth([5., 2., 170.], stage, gate);
  assert_eq!(flat.world_z, 170.);
  assert!(!flat.behind_eye());
  assert!(flat.eye_distance.is_none() && flat.blur_radius_px.is_none());
}
