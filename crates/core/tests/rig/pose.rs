use super::*;

fn control(target: Value) -> Value {
  json!({
    "id":"travel","control":{"min":-1,"max":1},
    "keys":[{"at":Time::ZERO,"value":0},{"at":Time::seconds(2),"value":1}],
    "pose_targets":{"head":target}
  })
}

#[test]
fn travel_adds_to_roles_before_attachment_tracking_and_layer_isolation() -> Result<(), Error> {
  let mut travel = control(json!({"x":10,"y":-20,"z":6,"rotation":90}));
  travel["opacity_targets"] = json!({"head":-0.5});
  let shared = stage(
    vec![layer("head", 10., 10., 10.), layer("pin", 10., 0., 1.)],
    json!({
      "morphs":[travel, {"id":"adjust","keys":[{"at":Time::ZERO,"value":-0.5}],
        "pose_targets":{"head":{"x":4}}}],
      "bindings":[{"id":"turn","span":span(0,4000),"motion":{"kind":"asset","id":"duet"},
        "targets":{"body":"head","hand":"pin"}}],
      "constraints":[{"kind":"parent","layer":"pin","target":{"layer":"head"}}]
    }),
  )?;
  let p = shared.edit(&batch(json!([{
    "op":"set_tracking","id":"wide","tracking":{"target":{"layer":"pin"},"screen":[0.5,0.5]}
  }])))?;
  let t = Time::seconds(1);
  let a = p.scene_pose(&id("stage"), t)?;
  let head = part(&a, "head");
  near(head.authored.x, 10.);
  near(head.animated.x, 33.);
  near(head.animated.y, 0.);
  near(head.animated.z, 3.);
  near(head.opacity, 0.75);
  near(head.animated.rotation, 45.);
  let pin = part(&a, "pin").world;
  near(pin.x, 33. + 8. * 0.5_f64.sqrt());
  near(pin.y, 8. * 0.5_f64.sqrt());
  near(pin.z, 3.);
  let f = p.frame(&id("film"), t)?;
  near(f.picture.camera.x, pin.x);
  near(f.picture.camera.y, pin.y);
  let stage = p.get(&id("stage"))?.object.stage().unwrap();
  assert_eq!(stage.rig.morphs[0].part_count(), 1);
  assert!(stage.rig.morphs[0].drives(&id("head")));
  assert!(p.rig_drives(&id("stage"), &id("head")));
  let lanes = p.scene_tracks(&id("film"), &id("stage"))?;
  assert!(
    lanes.layers[0].intervals[0]
      .keys
      .iter()
      .any(|k| { matches!(&k.source,LayerKeySource::Morph {morph} if *morph==id("travel")) })
  );
  Ok(())
}

fn pivot(morph: Value) -> Result<Project, Error> {
  let size = json!({"width":160,"height":90});
  Project::default().edit(&batch(json!([
    {"op":"create","id":"box","name":"Box","object":{"kind":"geometry","shape":"box"}},
    {"op":"create","id":"pivot","name":"Pivot","object":{
      "kind":"scene_3d","size":size,"duration":Time::seconds(3),
      "layers":[
        {"id":"head","source":"box","span":span(0,3000),"transform":{"width":12,"height":10,"depth":20}},
        {"id":"pointer","source":"box","span":span(0,3000),"transform":{"width":2,"height":2,"x":10}}
      ],
      "rig":{"morphs":[morph],"constraints":[{"kind":"parent","layer":"pointer","target":{"layer":"head"}}]}
    }}
  ])))
}

#[test]
fn one_solid_has_separate_angles_on_two_held_placements() -> Result<(), Error> {
  let p = pivot(control(json!({"yaw":90,"pitch":20})))?;
  let ms = Time::millis;
  let size = json!({"width":160,"height":90});
  let pane = |id: &str| {
    json!({"id":id,"source":"pivot","transform":size,
    "span":span(500,2000),"offset":ms(1000),
    "time_map":[{"at":ms(0),"input":ms(0)},{"at":ms(2000),"input":ms(0)}]})
  };
  let p = p.edit(&batch(json!([
    {"op":"create","id":"pair","name":"Pair","object":{
      "kind":"scene_3d","size":size,"duration":ms(2500),"layers":[pane("left"),pane("right")]
    }},
    {"op":"create","id":"take","name":"Take","object":{
      "kind":"shot","size":size,"source":"pair","duration":ms(2500)
    }},
    {"op":"create","id":"cut","name":"Cut","object":{
      "kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},
      "shots":[{"id":"both","shot":"take"}]
    }},
    {"op":"set_layer_control","id":"pair","layer":"left","scene":"pivot","control":"travel",
      "value":{"keys":[{"at":ms(0),"value":-1},{"at":ms(1000),"value":1}]}}
  ])))?;
  for (at, weight) in [(500, -1.), (1000, 0.), (1500, 1.), (500, -1.)] {
    let t = ms(at);
    let sample = p.layer_controls(&id("pair"), &id("left"), t)?.unwrap();
    assert_eq!(sample.scene_at, ms(1000));
    let drive = &sample.controls[0];
    near(drive.authored, 0.5);
    near(drive.weight, weight);
    near(drive.pose_targets[&id("head")].yaw, 90.);
    let f = p.frame(&id("cut"), t)?;
    let Content::Scene { layers, .. } = &f.picture.content else {
      panic!()
    };
    assert_eq!(layers.len(), 2);
    for (side, amount) in layers.iter().zip([weight, 0.5]) {
      let Content::Scene { layers, .. } = &side.content else {
        panic!()
      };
      let placed = |name: &str| {
        layers
          .iter()
          .find(|l| l.layer == id(name))
          .unwrap()
          .transform
      };
      near(placed("head").yaw, 90. * amount);
      near(placed("head").pitch, 20. * amount);
      near(
        placed("pointer").z,
        -10. * (90. * amount).to_radians().sin(),
      );
      assert_eq!(
        layers[0].layer,
        id(if amount > 0. { "pointer" } else { "head" })
      );
    }
  }
  Ok(())
}

#[test]
fn pose_offsets_reject_wrong_axes_missing_parts_and_solver_conflicts() {
  let flat = |target: Value, constraints: Value| {
    stage(
      vec![
        layer("head", 0., 0., 10.),
        layer("goal", 10., 5., 1.),
        layer("tip", 5., 0., 1.),
      ],
      json!({"morphs":[control(target)], "constraints":constraints}),
    )
  };
  for bad in [
    json!({}),
    json!({"x":0}),
    json!({"pitch":1}),
    json!({"yaw":1}),
    json!({"x":1.1e7}),
  ] {
    assert!(flat(bad, json!([])).is_err());
  }
  for bad in [r#"{"x":2,"x":4}"#, r#"{"roll":45}"#, r#"{"width":2}"#] {
    assert!(serde_json::from_str::<PoseTarget>(bad).is_err());
  }
  let mut missing = control(json!({"x":1}));
  missing["pose_targets"] = json!({"other":{"x":1}});
  assert!(pivot(missing).is_err());
  let mut excessive = control(json!({"x":6e6}));
  excessive["strength"] = json!(2);
  excessive["keys"] = json!([{"at":Time::ZERO,"value":0}]);
  assert!(pivot(excessive).is_err());
  let aim = json!([{"kind":"look_at","layer":"head","target":{"layer":"goal"}}]);
  assert!(flat(json!({"rotation":4}), aim.clone()).is_err());
  assert!(flat(json!({"y":4}), aim).is_ok());
}
