use super::*;

fn cloth(name: &str) -> Value {
  let mut c = layer(name, 0., 0., 64.);
  c["mesh"] = json!({"columns":2,"rows":2,"amount":0.5,"offsets":[[0,0],[0,0],[0,0],[0.25,0]]});
  c
}

fn target(dx: f64, dy: f64) -> Value {
  json!({"columns":2,"rows":2,"offsets":[[0,0],[0,0],[0,0],[dx,dy]]})
}

fn performance() -> Value {
  json!({
    "morphs":[
      {"id":"wind","name":"Breeze","strength":0.5,"keys":[{"at":Time::ZERO,"value":-1},{"at":Time::seconds(2),"value":1}],
        "targets":{"fabric":target(0.5,0.),"ribbon":target(0.,-6.)}},
      {"id":"wave","keys":[{"at":Time::ZERO,"value":1,"easing":"hold"},{"at":Time::seconds(1),"value":-1}],
        "targets":{"fabric":target(0.,0.25)}}],
    "constraints":[{"kind":"follow","layer":"badge","target":{
      "layer":"fabric","uv":[1,1],"space":"surface"}}]
  })
}

fn show(rig: Value) -> Result<Project, Error> {
  let mut ribbon = cloth("ribbon");
  ribbon["span"] = span(1500, 3000);
  stage(
    vec![cloth("fabric"), ribbon, layer("badge", 0., 0., 4.)],
    rig,
  )
}

#[test]
fn signed_controls_add_to_the_rest_grid_before_surface_attachments() -> Result<(), Error> {
  let p = show(performance())?;
  assert!(p.rig_drives(&id("stage"), &id("fabric")));
  let sample = at(&p, 0);
  assert_eq!(sample.morphs[0].weight, -0.5);
  let posed =
    |pose: &ScenePose, layer: &str| part(pose, layer).mesh.as_ref().unwrap().vertex(3).unwrap();
  assert_eq!(posed(&sample, "fabric"), [0.875, 1.25]);
  xy(part(&sample, "badge").world.point([0.5; 2]), 24., 6.);
  assert_eq!(posed(&at(&p, 1000), "fabric"), [1.125, 0.75]);
  let later = at(&p, 2000);
  assert_eq!(posed(&later, "fabric"), [1.375, 0.75]);
  assert_eq!(posed(&later, "ribbon"), [1.125, -2.]);
  xy(part(&later, "badge").world.point([0.5; 2]), 56., 2.);
  // Seeking backward must not accumulate changes on shared rest vertices.
  assert_eq!(sample, at(&p, 0));
  let changed = p.edit(&batch(
    json!([{"op":"set_morph_strength","id":"stage","morph":"wind","strength":0}]),
  ))?;
  assert_eq!(posed(&at(&changed, 0), "fabric"), [1.125, 1.25]);
  assert_eq!(posed(&at(&changed, 2000), "ribbon"), [1.125, 1.]);
  assert_eq!(sample, at(&p, 0));
  let scene = &p.get(&id("stage"))?.object;
  let round: Object = serde_json::from_slice(&serde_json::to_vec(scene).unwrap()).unwrap();
  assert_eq!(*scene, round);
  Ok(())
}

#[test]
fn controls_keep_scene_time_through_trims_and_role_animation() -> Result<(), Error> {
  let mut rig = performance();
  rig["bindings"] = json!([{"id":"lead","span":span(0,6000),"targets":{"cloth":"fabric"},"motion":{
  "kind":"inline","animation":{"duration":Time::seconds(6),"channels":[
    {"target":"cloth","property":"deformation","keys":[{"at":Time::ZERO,"value":1}]}
  ]}}}]);
  let p = show(rig)?;
  let pose = at(&p, 0);
  assert_eq!(
    part(&pose, "fabric").mesh.as_ref().unwrap().vertex(3),
    Some([1., 1.25])
  );
  let lanes = p.scene_tracks(&id("film"), &id("stage"))?;
  let ribbon = lanes
    .layers
    .iter()
    .find(|l| l.layer == id("ribbon"))
    .unwrap();
  let times = ribbon
    .intervals
    .iter()
    .flat_map(|i| &i.keys)
    .filter(|k| matches!(&k.source,LayerKeySource::Morph{morph} if morph==&id("wind")))
    .map(|k| k.at)
    .collect::<Vec<_>>();
  assert_eq!(
    times,
    [Time::seconds(2), Time::seconds(3), Time::millis(6500)]
  );
  Ok(())
}

#[test]
fn reject_bad_targets_and_excessive_combined_deflections() {
  let mut broken = performance();
  broken["morphs"][0]["targets"]["fabric"]["columns"] = json!(3);
  assert!(show(broken).is_err());
  let mut broken = performance();
  broken["morphs"][1]["id"] = json!("wind");
  assert!(show(broken).is_err());
  let mut broken = performance();
  broken["morphs"][1]["targets"]["badge"] = target(0., 0.);
  assert!(show(broken).is_err());
  let mut broken = performance();
  broken["morphs"][0]["targets"]["ribbon"] = target(0., -12.);
  broken["morphs"][1]["targets"]["ribbon"] = target(0., -11.);
  assert!(show(broken).is_err());
  for (key, value) in [
    ("strength", json!(-0.1)),
    ("targets", json!({})),
    ("keys", json!([])),
    ("keys", json!([{"at":Time::ZERO,"value":-2}])),
    ("keys", json!([{"at":Time::seconds(7),"value":1}])),
  ] {
    let mut broken = performance();
    broken["morphs"][0][key] = value;
    assert!(show(broken).is_err(), "{key}");
  }
  let p = show(performance()).unwrap();
  for (morph, strength) in [("missing", 0.), ("wave", 2.01)] {
    assert!(
      p.edit(&batch(
        json!([{"op":"set_morph_strength","id":"stage","morph":morph,"strength":strength}])
      ))
      .is_err()
    );
  }
}
