use super::*;

fn expose() -> Value {
  json!({"op":"set_morph_control","id":"stage","morph":"wind","range":{"min":-1,"max":1}})
}

fn set(layer: &str, value: Value) -> Value {
  json!({"op":"set_layer_control","id":"wall","layer":layer,"scene":"stage","control":"wind","value":value})
}

fn wall() -> Result<Project, Error> {
  let ms = Time::millis;
  let mut cloth = layer("cloth", 0., 0., 64.);
  cloth["mesh"] = json!({"columns":2,"rows":2,"offsets":[[0,0],[0,0],[0,0],[0,0]]});
  let target = json!({"layer":"cloth","uv":[1,1],"space":"surface"});
  let rig = json!({
    "morphs":[
      {"id":"wind","name":"Breeze","strength":0.5,
        "keys":[{"at":ms(0),"value":0},{"at":ms(3000),"value":1}],
        "targets":{"cloth":{"columns":2,"rows":2,"offsets":[[0,0],[0,0],[0,0],[0.5,0]]}}},
      {"id":"private","keys":[{"at":ms(0),"value":0}],
        "targets":{"cloth":{"columns":2,"rows":2,"offsets":[[0,0],[0,0],[0,0],[0,0.1]]}}}
    ],
    "constraints":[{"kind":"follow","layer":"pin","target":target}]
  });
  let base = stage(vec![cloth, layer("pin", 0., 0., 2.)], rig)?;
  let size = json!({"width":640,"height":360});
  let pane = |id: &str, source: &str| {
    json!({
      "id":id,"source":source,"span":span(500,1500),"transform":size,
      "offset":if source=="stage" { ms(1500) } else { ms(0) },
      "time_map":[{"at":ms(0),"input":ms(0)},{"at":ms(1500),"input":ms(0)}]
    })
  };
  base.edit(&batch(json!([
    expose(),
    {"op":"set_tracking","id":"close","tracking":{"target":target,"screen":[0.5,0.5]}},
    {"op":"create","id":"wall","name":"Wall","object":{
      "kind":"scene_2d","size":size,"duration":ms(2000),
      "layers":[pane("first","stage"),pane("second","insert"),pane("third","insert"),pane("last","stage")]
    }},
    {"op":"create","id":"group","name":"Group","object":{
      "kind":"shot","size":size,"source":"wall","duration":ms(2000),
      "post":[{"kind":"overlay","layer":pane("copy","insert")}]
    }},
    {"op":"create","id":"cut","name":"Cut","object":{
      "kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":30},
      "shots":[{"id":"grouped","shot":"group"}],
      "post":[{"kind":"overlay","layer":pane("copy","insert")}]
    }}
  ])))
}

fn layers(c: &Content) -> &[Plane] {
  match c {
    Content::Scene { layers, .. } => layers,
    Content::Filmed { picture, .. } => layers(&picture.content),
    _ => panic!("expected scene"),
  }
}

fn check(content: &Content, value: f64) {
  let parts = layers(content);
  let cloth = &parts[0];
  let pin = &parts[1];
  let point = cloth.mesh.as_ref().unwrap().vertex(3).unwrap();
  near(point[0], 1. + value * 0.25);
  near(pin.transform.x, (point[0] - 0.5) * 64.);
  if let Content::Filmed { picture, .. } = content {
    let target = picture.target.unwrap();
    near(target[0], pin.transform.x);
    near(picture.camera.x, pin.transform.x);
  }
}

#[test]
fn independent_curves_drive_the_mesh_followers_and_camera_through_a_frozen_clip()
-> Result<(), Error> {
  let ms = Time::millis;
  let defaults = wall()?;
  let p = defaults.edit(&batch(json!([
    set(
      "second",
      json!({"keys":[{"at":ms(0),"value":-1},{"at":ms(1000),"value":1}]})
    ),
    set("third", json!(0.25)),
    set("last", json!(-0.25))
  ])))?;
  for (time, expected) in [(500, -1.), (1000, 0.), (1500, 1.), (1999, 1.), (500, -1.)] {
    let info = p
      .layer_controls(&id("wall"), &id("second"), ms(time))?
      .unwrap();
    assert_eq!(info.scene, id("stage"));
    assert_eq!(info.local, ms(time - 500));
    assert_eq!(info.scene_at, ms(1500));
    assert_eq!(info.controls.len(), 1);
    let sample = &info.controls[0];
    assert_eq!(sample.name, "Breeze");
    near(sample.authored, 0.5);
    near(sample.value, expected);
    near(sample.weight, expected * 0.5);
    let frame = p.frame(&id("cut"), ms(time))?;
    for (plane, expected) in layers(&frame.picture.content)
      .iter()
      .zip([0.5, expected, 0.25, -0.25])
    {
      check(&plane.content, expected);
    }
    check(&frame.post[0].overlay().unwrap().content, 0.5);
    check(&frame.picture.post[0].overlay().unwrap().content, 0.5);
  }
  let tracks = p.scene_tracks(&id("cut"), &id("wall"))?;
  let lane = &tracks.layers[1].intervals[0];
  let keys = lane
    .keys
    .iter()
    .filter_map(|k| {
      matches!(&k.source, LayerKeySource::Control {control} if *control==id("wind")).then_some(k.at)
    })
    .collect::<Vec<_>>();
  assert_eq!(keys, [ms(500), ms(1500)]);
  assert!(
    p.layer_controls(&id("wall"), &id("second"), ms(2000))
      .is_err()
  );
  let changes = defaults.component_changes(&p);
  assert_eq!(changes.len(), 3);
  assert!(
    changes
      .iter()
      .all(|c| c.at.part == Part::LayerControls && c.at.object == id("wall"))
  );
  let reset = p.edit(&batch(json!([
    set("second", Value::Null),
    set("third", Value::Null),
    set("last", Value::Null)
  ])))?;
  assert_eq!(defaults, reset);
  let round: Project = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
  assert_eq!(p, round);
  Ok(())
}

#[test]
fn controls_on_shot_and_sequence_overlays_with_the_same_id_are_independent() -> Result<(), Error> {
  let p = wall()?;
  let adjust = |id: &str, value: f64| {
    let mut e = set("copy", json!(value));
    e["id"] = json!(id);
    e
  };
  let changed = p.edit(&batch(json!([adjust("group", -1.), adjust("cut", 0.8)])))?;
  let frame = changed.frame(&id("cut"), Time::seconds(1))?;
  check(&frame.post[0].overlay().unwrap().content, 0.8);
  check(&frame.picture.post[0].overlay().unwrap().content, -1.);
  check(&layers(&frame.picture.content)[1].content, 0.5);
  Ok(())
}

#[test]
fn reject_unpublished_stale_and_unbounded_controls_in_the_final_graph() -> Result<(), Error> {
  let p = wall()?;
  let ms = Time::millis;
  for value in [
    json!(1.1),
    json!(-1.1),
    json!({"keys":[]}),
    json!({"keys":[{"at":ms(1501),"value":0}]}),
    json!({"keys":[{"at":ms(0),"value":1},{"at":ms(0),"value":0}]}),
  ] {
    assert!(p.edit(&batch(json!([set("first", value)]))).is_err());
  }
  for (key, wrong) in [
    ("layer", "absent"),
    ("scene", "wall"),
    ("control", "private"),
    ("control", "absent"),
  ] {
    let mut bad = set("first", json!(1));
    bad[key] = json!(wrong);
    assert!(p.edit(&batch(json!([bad]))).is_err(), "{key} {wrong}");
  }
  for field in ["value", "scene", "control"] {
    let mut bad = set("first", json!(1));
    bad.as_object_mut().unwrap().remove(field);
    assert!(serde_json::from_value::<Edit>(bad).is_err());
  }
  let custom = p.edit(&batch(json!([set("second", json!(-0.75))])))?;
  for range in [
    Value::Null,
    json!({"min":0,"max":1}),
    json!({"min":-1,"max":0.5}),
    json!({"min":-2,"max":1}),
    json!({"min":1,"max":1}),
  ] {
    let mut change = expose();
    change["range"] = range;
    assert!(custom.edit(&batch(json!([change]))).is_err());
  }
  let mut unpublish = expose();
  unpublish["range"] = Value::Null;
  let reset = custom.edit(&batch(json!([unpublish, set("second", Value::Null)])))?;
  assert!(
    reset
      .layer_controls(&id("wall"), &id("second"), ms(1000))?
      .unwrap()
      .controls
      .is_empty()
  );
  Ok(())
}

#[test]
fn reserve_the_whole_public_range_and_reject_stale_inputs() -> Result<(), Error> {
  let p = wall()?;
  let mut rig = serde_json::to_value(&p.get(&id("stage"))?.object.stage().unwrap().rig).unwrap();
  let hidden = &mut rig["morphs"][1];
  hidden["targets"]["cloth"]["offsets"][3] = json!([16, 0]);
  let update = json!({"op":"set_rig","id":"stage","rig":rig});
  // The private curve stays at zero. Letting another placement drive it
  // would exceed the grid limit together with the first control.
  let private = p.edit(&batch(json!([update])))?;
  let mut publish = expose();
  publish["morph"] = json!("private");
  let err = private.edit(&batch(json!([publish]))).unwrap_err();
  assert!(err.to_string().contains("mesh limit"));
  let changed = p.edit(&batch(json!([set("second", json!(0.5))])))?;
  let mut clip = serde_json::to_value(&p.get(&id("insert"))?.object).unwrap();
  clip["source"] = json!("other");
  let scene = &p.get(&id("stage"))?.object;
  let take = &p.get(&id("close"))?.object;
  let mut other = serde_json::to_value(take).unwrap();
  other["source"] = json!("alternative");
  let swap = json!([
    {"op":"create","id":"alternative","name":"Alternative","object":scene},
    {"op":"create","id":"other","name":"Other view","object":other},
    {"op":"replace","id":"insert","object":clip}
  ]);
  assert!(p.edit(&batch(swap.clone())).is_ok());
  let reason = changed.edit(&batch(swap)).unwrap_err();
  assert!(reason.to_string().contains("invalid controls"));
  Ok(())
}

#[test]
fn alternate_drawings_can_share_one_public_expression_without_a_grid() -> Result<(), Error> {
  let ms = Time::millis;
  let base = wall()?;
  let mut rig = serde_json::to_value(&base.get(&id("stage"))?.object.stage().unwrap().rig).unwrap();
  rig["morphs"].as_array_mut().unwrap().push(json!({
    "id":"blink","name":"Blink","control":{"min":0,"max":1},
    "keys":[{"at":ms(0),"value":0},{"at":ms(500),"value":1}],
    "opacity_targets":{"cloth":-1,"pin":1}
  }));
  let mut expression = set(
    "last",
    json!({"keys":[{"at":ms(0),"value":0},{"at":ms(1000),"value":1}]}),
  );
  expression["control"] = json!("blink");
  let p = base.edit(&batch(json!([
    {"op":"set_rig","id":"stage","rig":rig},
    {"op":"set_opacity","id":"stage","layer":"pin","opacity":0},
    expression
  ])))?;
  assert!(p.rig_drives(&id("stage"), &id("pin")));
  let read = |n: u64| -> Result<Vec<(Id, f64)>, Error> {
    let frame = p.frame(&id("cut"), ms(n))?;
    let views = layers(&frame.picture.content);
    assert_eq!(layers(&views[0].content).len(), 1);
    assert_eq!(layers(&views[0].content)[0].layer, id("pin"));
    Ok(
      layers(&views[3].content)
        .iter()
        .map(|l| (l.layer.clone(), l.opacity))
        .collect(),
    )
  };
  assert_eq!(read(500)?, [(id("cloth"), 1.)]);
  assert_eq!(read(1000)?, [(id("cloth"), 0.5), (id("pin"), 0.5)]);
  assert_eq!(read(1500)?, [(id("pin"), 1.)]);
  let tracks = p.scene_tracks(&id("film"), &id("stage"))?;
  assert!(tracks.layers[1].intervals.iter().any(|i| {
    i.keys
      .iter()
      .any(|k| matches!(&k.source,LayerKeySource::Morph {morph} if *morph==id("blink")))
  }));
  let q: Project = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
  assert_eq!(p, q);
  for invalid in [
    json!({"pin":1.2}),
    json!({"pin":0}),
    json!({"absent":1}),
    json!({}),
  ] {
    let mut broken = rig.clone();
    broken["morphs"][2]["opacity_targets"] = invalid;
    assert!(
      p.edit(&batch(json!([{"op":"set_rig","id":"stage","rig":broken}])))
        .is_err()
    );
  }
  Ok(())
}

#[test]
fn opacity_deltas_add_before_clamping_and_count_a_shared_target_once() -> Result<(), Error> {
  let p = wall()?;
  let mut rig = serde_json::to_value(&p.get(&id("stage"))?.object.stage().unwrap().rig).unwrap();
  rig["morphs"][0]["opacity_targets"] = json!({"cloth":1});
  rig["morphs"][1]["opacity_targets"] = json!({"cloth":-0.5});
  rig["morphs"][1]["keys"][0]["value"] = json!(0.75);
  let apply = |r: &Value| p.edit(&batch(json!([{"op":"set_rig","id":"stage","rig":r}])));
  let a = apply(&rig)?;
  let stage = a.get(&id("stage"))?.object.stage().unwrap();
  assert_eq!(stage.rig.morphs[0].part_count(), 1);
  rig["morphs"].as_array_mut().unwrap().reverse();
  let b = apply(&rig)?;
  for (n, alpha) in [(0, 0.625), (1500, 0.875), (3000, 1.)] {
    near(at(&a, n).layers[0].opacity, alpha);
    near(at(&b, n).layers[0].opacity, alpha);
  }
  Ok(())
}

#[test]
fn find_one_frame_inside_a_held_picture_and_two_overlay_clocks() -> Result<(), Error> {
  let p = wall()?;
  let mut rig = serde_json::to_value(&p.get(&id("stage"))?.object.stage().unwrap().rig).unwrap();
  rig["morphs"].as_array_mut().unwrap().push(json!({
    "id":"blink","control":{"min":0,"max":1},
    "keys":[{"at":Time::ZERO,"value":0}],
    "opacity_targets":{"pin":1}
  }));
  let blink = |owner: &str, layer: &str, peak: u64| {
    let mut e = set(
      layer,
      json!({"keys":[
        {"at":Time::millis(peak-31),"value":0},
        {"at":Time::millis(peak),"value":1},
        {"at":Time::millis(peak+31),"value":0}
      ]}),
    );
    e["control"] = json!("blink");
    e["id"] = json!(owner);
    e
  };
  let q = p.edit(&batch(json!([
    {"op":"set_rig","id":"stage","rig":rig},
    {"op":"set_opacity","id":"stage","layer":"pin","opacity":0},
    blink("wall","second",100),blink("wall","last",300),
    blink("group","copy",700),blink("cut","copy",1100)
  ])))?;
  let mut count = 0;
  for item in q.input_occurrences(&id("art"))? {
    let route = &item.route;
    if route.sequence != id("cut") || route.layers.last() != Some(&id("pin")) {
      continue;
    }
    count += 1;
    let owner = route.layer_owners[0].to_string();
    let layer = route.layers[0].to_string();
    let peak = match (owner.as_str(), layer.as_str()) {
      ("wall", "first" | "third") => {
        assert_eq!(item.opacity, Some(UseOpacity::Zero));
        continue;
      }
      ("wall", "second") => 600,
      ("wall", "last") => 800,
      ("group", "copy") => 1200,
      ("cut", "copy") => 1600,
      _ => panic!("unexpected path"),
    };
    let at = Time::millis(peak);
    assert_eq!(item.opacity, Some(UseOpacity::Sample { at }));
    assert_eq!(q.route_opacity(route, at)?, Some(1.));
    assert_eq!(q.route_opacity(route, Time::millis(peak + 40))?, Some(0.));
    assert_eq!(q.route_opacity(route, Time::millis(2000))?, None);
    assert_eq!(route.input_time(at)?, Some(Time::millis(1500)));
    assert_eq!(
      serde_json::to_value(item).unwrap()["opacity"],
      json!({"kind":"sample","at":at})
    );
  }
  assert_eq!(count, 6);
  Ok(())
}

#[test]
fn check_role_changes_against_resolved_picture_coverage() -> Result<(), Error> {
  let ms = Time::millis;
  let mut page = layer("page", 0., 0., 48.);
  page["opacity"] = json!(0.46);
  let mut drawing = layer("cover", 0., 0., 48.);
  drawing["motion"] = json!({"kind":"inline","animation":{"duration":ms(6000),"channels":[
    {"property":"opacity","keys":[{"at":ms(0),"value":0.2},{"at":ms(5000),"value":0.8}]}
  ]}});
  let cue = |name: &str, start, mode: &str, value: f64| {
    json!({
      "id":name,"span":span(start,1100),"mode":mode,"targets":{"mark":"page"},
      "motion":{"kind":"inline","animation":{"duration":ms(1100),"channels":[
          {"property":"opacity","target":"mark","keys":[{"at":ms(0),"value":value}]}
      ]}}
    })
  };
  let p = stage(
    vec![page, drawing],
    json!({"bindings":[cue("light",600,"absolute",0.7),cue("fade",2100,"relative",0.6)]}),
  )?;
  let items = p.input_occurrences(&id("art"))?;
  assert_eq!(items.len(), 6);
  for item in items {
    let r = &item.route;
    assert!(matches!(item.opacity, Some(UseOpacity::Sample { .. })));
    for i in 0..10 {
      let at = r.span.start.plus(r.span.duration.portion(i, 10)?)?;
      let origin = r.input_time(at)?.unwrap();
      let full = p.scene_pose(&id("stage"), origin)?;
      near(
        p.route_opacity(r, at)?.unwrap(),
        full.get(&r.layers[0]).unwrap().opacity,
      );
    }
  }
  Ok(())
}

#[test]
fn disabled_constant_and_unexamined_stills_have_different_states() -> Result<(), Error> {
  let mut pulse = layer("pulse", 0., 0., 16.);
  pulse["span"] = span(0, 120000);
  pulse["motion"] = json!({"kind":"inline","animation":{"duration":Time::seconds(120),"channels":[
    {"property":"opacity","keys":[{"at":Time::ZERO,"value":0},{"at":Time::millis(33),"value":1},{"at":Time::millis(34),"value":0}]}
  ]}});
  let mut zero = pulse.clone();
  zero["id"] = json!("zero");
  zero["motion"] = Value::Null;
  zero["opacity"] = json!(0);
  let mut off = zero.clone();
  off["id"] = json!("off");
  off["visible"] = json!(false);
  let size = json!({"width":640,"height":360});
  let s = Time::seconds(120);
  let p=Project::default().edit(&batch(json!([
   {"op":"create","id":"art","name":"Ink","object":{"kind":"media","path":"ink.png","media":{"kind":"image","size":size}}},
   {"op":"create","id":"mark","name":"Mark","object":{"kind":"scene_2d","duration":s,"size":size,"layers":[pulse,off,zero]}},
   {"op":"create","id":"long","name":"Long","object":{"kind":"shot","size":size,"source":"mark","duration":s}},
   {"op":"create","id":"song","name":"Song","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":30},"shots":[{"id":"hold","shot":"long"}]}}
  ])))?;
  let input = p.input_occurrences(&id("art"))?;
  assert_eq!(input.len(), 3);
  assert_eq!(input[0].opacity, Some(UseOpacity::Unresolved));
  assert!(
    p.route_opacity(&input[0].route, Time::new(1, 30)?)?
      .unwrap()
      > 0.
  );
  assert_eq!(input[1].opacity, None);
  assert!(!input[1].route.enabled);
  assert_eq!(input[2].opacity, Some(UseOpacity::Zero));
  Ok(())
}

#[test]
fn follow_a_controlled_input_without_borrowing_its_siblings_or_cached_pose() -> Result<(), Error> {
  let ms = Time::millis;
  let base = wall()?;
  let p = base.edit(&batch(json!([
    set("first", json!(-0.22)),
    set(
      "second",
      json!({"keys":[{"at":ms(0),"value":-1},{"at":ms(1000),"value":1}]})
    ),
    set("third", json!(0.7))
  ])))?;
  let owner = id("wall");
  for (key, opening, expected) in [
    ("first", 750, -0.22),
    ("second", 500, -1.),
    ("third", 750, 0.7),
    ("second", 1500, 1.),
  ] {
    let link = PerformanceLink::new(&p, &owner, &id(key), ms(opening))?;
    let input = link.input_time(&p).unwrap();
    let x = link.sample(&p, input).unwrap();
    assert_eq!(x.local(), ms(opening - 500));
    assert!(x.matches(&id("stage"), ms(1500)));
    assert_eq!(x.pose()?.at, ms(1500));
    check(&x.picture(false)?.content, expected);
    let entered = x.picture(true)?;
    check(&entered.content, expected);
    if key != "first" {
      near(entered.camera.x, entered.target.unwrap()[0]);
    }
    assert!(link.sample(&base, input).is_none());
    assert!(link.sample(&p, input.plus(ms(1))?).is_none());
    check(&p.source_picture(&link.source, input)?.content, 0.5);
  }
  assert!(PerformanceLink::new(&p, &owner, &id("second"), ms(2000)).is_err());
  assert!(PerformanceLink::new(&p, &owner, &id("last"), ms(1500)).is_err());
  Ok(())
}

#[test]
fn source_scrubs_cross_trimmed_performance_keys_and_return_to_shared_motion() -> Result<(), Error> {
  let ms = Time::millis;
  let base = wall()?;
  let mut object = serde_json::to_value(&base.get(&id("wall"))?.object).unwrap();
  object["layers"][0]["offset"] = json!(ms(250));
  object["layers"][0]["time_map"] =
    json!([{"at":ms(0),"input":ms(0)},{"at":ms(1500),"input":ms(750)}]);
  let p = base.edit(&batch(json!([
    {"op":"replace","id":"wall","object":object},
    set("first",json!({"keys":[{"at":ms(0),"value":-1},{"at":ms(1000),"value":1}]}))
  ])))?;
  let link = PerformanceLink::new(&p, &id("wall"), &id("first"), ms(1000))?;
  assert_eq!(link.input_time(&p), Some(ms(500)));
  for (input, local, value) in [(250, 0, -1.), (500, 500, 0.), (750, 1000, 1.)] {
    let sample = link.sample(&p, ms(input)).unwrap();
    assert_eq!(sample.local(), ms(local));
    check(&sample.picture(false)?.content, value);
    let branch = sample.branch_picture(&id("cloth"))?;
    let cloth = &layers(&branch.content)[0];
    near(
      cloth.mesh.as_ref().unwrap().vertex(3).unwrap()[0],
      1. + value * 0.25,
    );
  }
  for input in [249, 1000, 1100] {
    assert!(link.sample(&p, ms(input)).is_none());
  }
  Ok(())
}

#[test]
fn identify_a_faded_placement_without_reviving_its_hidden_parts() -> Result<(), Error> {
  let ms = Time::millis;
  let p = wall()?.edit(&batch(json!([
    set("first",json!(-1)), set("second",json!(0.5)),
    {"op":"set_opacity","id":"wall","layer":"first","opacity":0},
    {"op":"set_visibility","id":"wall","layer":"second","visible":false},
    {"op":"set_opacity","id":"wall","layer":"last","opacity":0.2},
    {"op":"set_opacity","id":"stage","layer":"pin","opacity":0},
    {"op":"set_opacity","id":"stage","layer":"cloth","opacity":0.55}
  ])))?;
  let owner = id("wall");
  let at = ms(750);
  let film = p.source_picture(&owner, at)?;
  let shown = layers(&film.content);
  assert_eq!(shown.len(), 2);
  assert_eq!(shown[1].layer, id("last"));
  near(shown[1].opacity, 0.2);
  for (slot, wind) in [("first", -1.), ("second", 0.5), ("last", 0.5)] {
    let thumb = p.branch_picture(&owner, &id(slot), at)?;
    let input = if slot == "second" {
      &thumb.content
    } else {
      let planes = layers(&thumb.content);
      assert_eq!(planes.len(), 1, "{slot}");
      near(planes[0].opacity, 1.);
      &planes[0].content
    };
    let drawn = layers(input);
    assert_eq!(drawn.len(), 1);
    let cloth = &drawn[0];
    assert_eq!(cloth.layer, id("cloth"));
    near(cloth.opacity, 0.55);
    near(
      cloth.mesh.as_ref().unwrap().vertex(3).unwrap()[0],
      1. + wind * 0.25,
    );
  }
  let outside = p.branch_picture(&owner, &id("first"), ms(250))?;
  assert!(layers(&outside.content).is_empty());
  assert_eq!(p.source_picture(&owner, at)?, film);
  Ok(())
}

#[test]
fn inspect_a_frozen_actor_on_the_clip_camera_and_stage_clocks() -> Result<(), Error> {
  let ms = Time::millis;
  let p = wall()?.edit(&batch(json!([
    set(
      "second",
      json!({"keys":[{"at":ms(0),"value":-1},{"at":ms(1000),"value":1}]})
    ),
    set("third", json!(0.34))
  ])))?;
  let link = PerformanceLink::new(&p, &id("wall"), &id("second"), ms(1250))?;
  let control = link.sample(&p, ms(0)).unwrap().pose()?;
  assert!(link.enter(&p, &id("wide"), ms(0)).is_none());
  assert!(link.enter(&p, &id("wall"), ms(0)).is_none());
  for (target, time) in [("insert", 0), ("close", 500), ("stage", 1500)] {
    let nested = link.enter(&p, &id(target), ms(0)).unwrap();
    assert_eq!(nested.target(), &id(target));
    assert_eq!(nested.source, id("insert"));
    assert_eq!(nested.input_time(&p), Some(ms(time)));
    assert!(nested.sample(&p, ms(time + 1)).is_none());
    let sample = nested.sample(&p, ms(time)).unwrap();
    assert_eq!(sample.local(), ms(750));
    let v = sample.picture(false)?;
    check(&v.content, 0.5);
    assert_eq!(sample.pose()?.at, control.at);
    assert_eq!(v.shot, id(target));
    assert_eq!(v.at, ms(time));
    let child = nested.enter(&p, &id("stage"), ms(time)).unwrap();
    assert_eq!(child.input_time(&p), Some(ms(1500)));
    assert_eq!(child.local, ms(750));
  }
  for (layer, expected) in [("second", -1.), ("third", 0.34)] {
    let thumb = p.branch_picture(&id("wall"), &id(layer), ms(500))?;
    assert!(
      matches!(&thumb.content,Content::Scene{scene,at,..} if *scene==id("stage") && *at==ms(1500))
    );
    assert_eq!(thumb.size.width, thumb.size.height);
    check(&thumb.content, expected);
  }
  Ok(())
}

#[test]
fn entering_a_camera_after_scrubbing_a_retimed_clip_uses_the_new_local_time() -> Result<(), Error> {
  let ms = Time::millis;
  let base = wall()?;
  let mut owner = serde_json::to_value(&base.get(&id("wall"))?.object).unwrap();
  let mut camera = serde_json::to_value(&base.get(&id("close"))?.object).unwrap();
  owner["layers"][1]["offset"] = json!(ms(250));
  owner["layers"][1]["time_map"] =
    json!([{"at":ms(0),"input":ms(0)},{"at":ms(1500),"input":ms(750)}]);
  camera["time_map"] = json!([{"at":ms(0),"input":ms(0)},{"at":ms(4000),"input":ms(2000)}]);
  let p = base.edit(&batch(json!([
    {"op":"replace","id":"close","object":camera},
    {"op":"replace","id":"wall","object":owner},
    set("second",json!({"keys":[{"at":ms(0),"value":-1},{"at":ms(1000),"value":1}]}))
  ])))?;
  let link = PerformanceLink::new(&p, &id("wall"), &id("second"), ms(625))?;
  let camera = link.enter(&p, &id("close"), ms(500)).unwrap();
  let stage = camera.enter(&p, &id("stage"), ms(1250)).unwrap();
  assert_eq!(camera.input_time(&p), Some(ms(1000)));
  assert_eq!(stage.input_time(&p), Some(ms(1625)));
  assert_eq!(stage.local, ms(1000));
  for (input, local, value) in [(1375, 0, -1.), (1500, 500, 0.), (1625, 1000, 1.)] {
    let sample = stage.sample(&p, ms(input)).unwrap();
    assert_eq!(sample.local(), ms(local));
    check(&sample.picture(false)?.content, value);
  }
  for n in [1374, 1750, 2000] {
    assert!(stage.sample(&p, ms(n)).is_none())
  }
  Ok(())
}
