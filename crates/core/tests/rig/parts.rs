use super::*;

#[test]
fn a_shared_motion_or_look_target_does_not_merge_performers() -> Result<(), Error> {
  let p = pair();
  let tree = p.scene_parts(&id("stage"))?;
  assert!(tree.grouped());
  assert!(p.scene_parts(&id("wide")).is_err());
  let rows: Vec<_> = tree.rows().collect();
  assert_eq!(
    rows.iter().map(|x| x.layer.as_str()).collect::<Vec<_>>(),
    ["b", "mitt", "a", "glove"]
  );
  assert!(!rows[0].visible);
  assert_eq!(rows[1].via, Some(Attachment::Follow));
  assert_eq!(rows[1].parent, Some(&id("b")));
  assert_eq!(rows[3].via, Some(Attachment::Parent));
  assert_eq!(rows[3].root, &id("a"));
  assert_eq!(tree.bindings()[1].targets[&id("hand")], id("mitt"));
  assert_eq!(tree.get(&id("glove")), Some(rows[3]));
  let pose = at(&p, 2400);
  for row in rows {
    assert_eq!(row.layer, &pose.layers[row.index].layer);
  }

  let edited = p.edit(&batch(
    json!([{"op":"set_rig","id":"stage","rig":{"constraints":[
      {"kind":"follow","layer":"glove","target":{"layer":"a"}},
      {"kind":"look_at","layer":"glove","target":{"layer":"b"}},
      {"kind":"look_at","layer":"mitt","target":{"layer":"b"}}
    ]}}]),
  ))?;
  let other = edited.scene_parts(&id("stage"))?;
  assert_eq!(other.get(&id("b")).unwrap().descendants, 0);
  assert_eq!(other.get(&id("glove")).unwrap().look_at, Some(&id("b")));
  assert_eq!(other.get(&id("glove")).unwrap().root, &id("a"));
  assert_eq!(other.get(&id("mitt")).unwrap().root, &id("mitt"));
  assert_eq!(tree.get(&id("mitt")).unwrap().root, &id("b"));
  Ok(())
}

#[test]
fn a_bone_chain_starts_at_the_pivot_and_can_reach_for_a_separate_prop() -> Result<(), Error> {
  let layers = ["hand", "forearm", "arm", "goal", "root", "hat"]
    .map(|name| layer(name, 0., 0., 2.))
    .into();
  let p = stage(
    layers,
    json!({"constraints":[
      {"kind":"parent","layer":"hand","target":{"layer":"forearm"}},
      {"kind":"parent","layer":"hat","target":{"layer":"root"}},
      {"kind":"two_bone_ik","upper":"arm","lower":"forearm","root":{"layer":"root"},"goal":{"layer":"goal"}}
    ]}),
  )?;
  let rows: Vec<_> = p.scene_parts(&id("stage"))?.rows().collect();
  let order = rows
    .iter()
    .map(|x| (x.layer.as_str(), x.depth, x.descendants))
    .collect::<Vec<_>>();
  assert_eq!(
    order,
    [
      ("root", 0, 4),
      ("hat", 1, 0),
      ("arm", 1, 2),
      ("forearm", 2, 1),
      ("hand", 3, 0),
      ("goal", 0, 0)
    ]
  );
  assert_eq!(rows[2].via, Some(Attachment::IkRoot));
  assert_eq!(rows[3].via, Some(Attachment::IkJoint));
  assert_eq!(rows[3].parent, Some(&id("arm")));
  assert_eq!(rows[3].goal, Some(&id("goal")));
  assert_eq!(rows[4].root, &id("root"));
  let empty = p.edit(&batch(json!([{"op":"set_rig","id":"stage","rig":{}}])))?;
  let flat = empty.scene_parts(&id("stage"))?;
  assert!(!flat.grouped());
  assert!(
    flat
      .rows()
      .all(|v| v.depth == 0 && v.parent.is_none() && v.root == v.layer)
  );
  assert_eq!(flat.get(&id("hat")), flat.rows().next());
  Ok(())
}

#[test]
fn a_branch_uses_the_solved_pose_and_preserves_equal_depth_order() -> Result<(), Error> {
  let p = pair();
  let scene = id("stage");
  let at = Time::millis(2500);
  let picture = p.source_picture(&scene, at)?;
  let Content::Scene { layers: all, .. } = &picture.content else {
    panic!()
  };
  for (root, expected) in [
    ("a", vec!["glove", "a"]),
    ("b", vec!["mitt"]),
    ("glove", vec!["glove"]),
  ] {
    let row = p.branch_picture(&scene, &id(root), at)?;
    let Content::Scene {
      layers,
      size,
      links,
      ..
    } = &row.content
    else {
      panic!()
    };
    assert!(links.is_empty());
    assert_eq!(
      layers.iter().map(|p| p.layer.as_str()).collect::<Vec<_>>(),
      expected
    );
    for plane in layers {
      assert!(all.contains(plane));
      for corner in plane.model_bounds().corners() {
        let world = plane.transform.point3(corner.map(|v| v + 0.5));
        let uv = row.camera.project(world, *size, row.size).unwrap();
        assert!(uv.iter().all(|u| (0.039..=0.961).contains(u)));
      }
    }
  }
  assert!(p.branch_picture(&scene, &id("missing"), at).is_err());
  assert!(
    p.branch_picture(&scene, &id("a"), Time::seconds(6))
      .is_err()
  );
  assert!(p.branch_picture(&id("wide"), &id("a"), at).is_err());
  assert_eq!(picture, p.source_picture(&scene, at)?);
  Ok(())
}

#[test]
fn branch_tracks_follow_both_sides_of_a_dissolve_and_a_filmed_insert() -> Result<(), Error> {
  let p = pair();
  let film = id("film");
  let stage = id("stage");
  let full = p.scene_tracks(&film, &stage)?;
  for (root, slots) in [("b", [1, 3]), ("a", [0, 2])] {
    let tracks = p.tracks_for(&film, &stage, Some(&id(root)))?;
    assert_eq!(tracks.branch, Some(id(root)));
    assert_eq!(tracks.routes, full.routes);
    assert_eq!(tracks.layers, slots.map(|i| full.layers[i].clone()));
    assert_eq!(tracks.layers[0].intervals.len(), 3);
  }
  for invalid in ["not-a-layer", "glove"] {
    assert!(p.tracks_for(&film, &stage, Some(&id(invalid))).is_err());
  }
  Ok(())
}

#[test]
fn a_single_rider_has_an_independent_motion_key_budget() -> Result<(), Error> {
  let mut dense = layer("crowd", 0., 0., 5.);
  let keys = (0..=3000)
    .map(|n| json!({"at":Time::millis(n),"value":n as f64/100.}))
    .collect::<Vec<_>>();
  dense["motion"] = json!({"kind":"inline","animation":{"duration":Time::seconds(6),"channels":[{"property":"x","keys":keys}]}});
  let base = stage(
    vec![layer("a", 0., 0., 5.), dense, layer("glove", 2., 0., 3.)],
    json!({"constraints":[{"kind":"parent","layer":"glove","target":{"layer":"a"}}]}),
  )?;
  let shots = (0..48)
    .map(|n| json!({"id":format!("cut-{n}"),"shot":"wide"}))
    .collect::<Vec<_>>();
  let p = base.edit(&batch(
    json!([{"op":"create","id":"large","name":"Performances","object":{"kind":"sequence",
    "size":{"width":640,"height":360},"frame_duration":{"ticks":1,"scale":24},"shots":shots}}]),
  ))?;
  let large = id("large");
  let scene = id("stage");
  assert!(p.scene_tracks(&large, &scene).is_err());
  let tracks = p.tracks_for(&large, &scene, Some(&id("a")))?;
  assert_eq!(tracks.layers.len(), 2);
  assert_eq!(tracks.layers[1].intervals.len(), 48);
  Ok(())
}

#[test]
fn names_belong_to_instances_and_survive_an_independent_pose_edit() -> Result<(), Error> {
  let p = pair();
  let stage = id("stage");
  let glove = id("glove");
  let named = p.edit(&batch(json!([
    {"op":"set_layer_name","id":"stage","layer":"glove","name":"Left cuff"},
    {"op":"set_layer_name","id":"stage","layer":"mitt","name":"Right cuff"}
  ])))?;
  assert_eq!(named.get(&id("art"))?.name, "Ink");
  assert_eq!(at(&p, 1300), at(&named, 1300));
  let parts = named.scene_parts(&stage)?;
  assert_eq!(parts.get(&glove).unwrap().name, Some("Left cuff"));
  assert_eq!(parts.get(&id("mitt")).unwrap().name, Some("Right cuff"));
  let tracks = named.scene_tracks(&id("film"), &stage)?;
  assert_eq!(tracks.layers[0].name.as_deref(), Some("Left cuff"));
  assert_eq!(tracks.layers[1].name.as_deref(), Some("Right cuff"));
  let index = SourceIndex::new(&named);
  let found = index.find(&SearchTerms::new("right cuff")).next().unwrap();
  assert!(matches!(found.matched, Some(SourceMatch::Layer { layer, .. }) if layer == &id("mitt")));
  assert!(index.find(&SearchTerms::new("left right")).next().is_none());
  let changes = p.component_changes(&named);
  assert_eq!(changes.len(), 2);
  assert!(changes.iter().all(|c| c.at.part == Part::LayerName));
  let changed = p.edit(&batch(json!([
    {"op":"set_opacity","id":"stage","layer":"glove","opacity":0.6}
  ])))?;
  let merged = p.reconcile(&named, &changed, &[])?.preview.unwrap();
  let instance = merged.get(&stage)?.object.layer(&glove).unwrap();
  assert_eq!(instance.name.as_deref(), Some("Left cuff"));
  assert_eq!(instance.opacity, 0.6);
  let cleared = named.edit(&batch(json!([
    {"op":"set_layer_name","id":"stage","layer":"glove","name":null}
  ])))?;
  assert_eq!(cleared.scene_parts(&stage)?.get(&glove).unwrap().name, None);
  assert!(
    cleared
      .edit(&batch(json!([
        {"op":"set_layer_name","id":"stage","layer":"glove","name":"  "}
      ])))
      .is_err()
  );
  Ok(())
}
