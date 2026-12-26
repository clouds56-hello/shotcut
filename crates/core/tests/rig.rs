use review_core::*;
use serde_json::{Value, json};

#[path = "rig/controls.rs"]
mod controls;
#[path = "rig/morphs.rs"]
mod morphs;
#[path = "rig/parts.rs"]
mod parts;
#[path = "rig/paths.rs"]
mod paths;
#[path = "rig/pose.rs"]
mod pose;

fn id(name: &str) -> Id {
  name.parse().unwrap()
}

fn batch(edits: Value) -> Vec<Edit> {
  serde_json::from_value(edits).unwrap()
}

fn near(a: f64, b: f64) {
  assert!((a - b).abs() < 1e-7, "{a} != {b}");
}

fn xy(a: [f64; 3], x: f64, y: f64) {
  near(a[0], x);
  near(a[1], y);
}

fn span(start: u64, duration: u64) -> Value {
  json!({"start":Time::millis(start),"duration":Time::millis(duration)})
}

fn layer(name: &str, x: f64, y: f64, width: f64) -> Value {
  json!({"id":name,"source":"art","span":span(0,6000),"transform":{"x":x,"y":y,"width":width,"height":8}})
}

fn stage(layers: Vec<Value>, rig: Value) -> Result<Project, Error> {
  let size = json!({"width":640,"height":360});
  Project::default().edit(&batch(json!([
    {"op":"create","id":"art","name":"Ink","object":{"kind":"media","path":"ink.png","media":{"kind":"image","size":size}}},
    {"op":"create","id":"duet","name":"Duet","object":dance(80)},
    {"op":"create","id":"stage","name":"Stage","object":{"kind":"scene_2d","size":size,"duration":Time::seconds(6),"layers":layers,"rig":rig}},
    {"op":"create","id":"wide","name":"Locked","object":{"kind":"shot","source":"stage","size":size,"duration":Time::seconds(3)}},
    {"op":"create","id":"close","name":"Detail","object":{"kind":"shot","source":"stage","size":{"width":300,"height":400},
      "offset":Time::seconds(1),"duration":Time::seconds(4),"camera":{"roll":35,"zoom":2,"projection":{"kind":"perspective","distance":400}}}},
    {"op":"create","id":"insert","name":"Insert","object":{"kind":"clip","source":"close","span":span(500,1500)}},
    {"op":"create","id":"replay","name":"Replay","object":{"kind":"shot","source":"insert","size":size,"duration":Time::millis(1500)}},
    {"op":"create","id":"film","name":"Performance","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},
      "shots":[{"id":"first","shot":"wide"},{"id":"second","shot":"close","transition":{"from":"first","duration":Time::seconds(1)}},
        {"id":"third","shot":"replay"}]}}
  ])))
}

fn dance(travel: i32) -> Value {
  json!({"kind":"animation","duration":Time::seconds(4),"channels":[
    {"target":"body","property":"x","keys":[{"at":Time::ZERO,"value":0},{"at":Time::seconds(4),"value":travel}]},
    {"target":"body","property":"width","keys":[{"at":Time::ZERO,"value":1},{"at":Time::seconds(4),"value":2}]},
    {"target":"hand","property":"x","keys":[{"at":Time::ZERO,"value":-4},{"at":Time::seconds(4),"value":4}]}
  ]})
}

fn pair() -> Project {
  let mut a = layer("a", -90., 0., 40.);
  a["transform"]["z"] = json!(80);
  let mut hidden = layer("b", 20., -15., 20.);
  hidden["visible"] = json!(false);
  stage(vec![layer("glove",2.,0.,3.),layer("mitt",0.,0.,5.),a,hidden],json!({
    "bindings":[
      {"id":"lead","motion":{"kind":"asset","id":"duet"},"targets":{"body":"a","hand":"glove"},"span":span(0,4000)},
      {"id":"echo","motion":{"kind":"asset","id":"duet"},"targets":{"body":"b","hand":"mitt"},"span":span(2000,4000),"offset":Time::millis(500)}
    ],
    "constraints":[
      {"kind":"parent","layer":"glove","target":{"layer":"a","uv":[1,0.5]}},
      {"kind":"follow","layer":"mitt","target":{"layer":"b","uv":[1,0.5]}}
    ]
  })).unwrap()
}

fn part<'a>(pose: &'a ScenePose, name: &str) -> &'a LayerPose {
  pose.get(&id(name)).unwrap()
}

fn at(p: &Project, ms: u64) -> ScenePose {
  p.scene_pose(&id("stage"), Time::millis(ms)).unwrap()
}

#[test]
fn roles_reuse_one_asset_with_local_proportions_offsets_and_independent_timings() {
  let p = pair();
  let middle = at(&p, 2500);
  let a = part(&middle, "a");
  let b = part(&middle, "b");
  assert_eq!(a.cues.len(), 1);
  assert_eq!(a.cues[0].at, Time::millis(2500));
  assert_eq!(b.cues[0].at, Time::seconds(1));
  assert_eq!(a.animated.x, -40.);
  assert_eq!(a.world.width, 65.);
  assert_eq!(b.animated.x, 40.);
  assert_eq!(b.world.width, 25.);
  assert_eq!(part(&middle, "mitt").world.x, 50.5);
  let glove = part(&middle, "glove");
  assert_eq!(
    (glove.authored.x, glove.animated.x, glove.world.x),
    (2., 3., -4.5)
  );
  assert_eq!(glove.world.z, 80.);
  assert!(part(&at(&p, 1999), "b").cues.is_empty());
  assert_eq!(part(&at(&p, 4000), "a").world.x, -90.);
  assert_eq!(part(&at(&p, 5800), "b").world.x, 100.);
  assert!(p.scene_pose(&id("stage"), Time::seconds(6)).is_err());
  let picture = p.picture(&id("wide"), Time::millis(2500)).unwrap();
  let Content::Scene { layers, links, .. } = picture.content else {
    panic!()
  };
  assert_eq!(links, middle.links);
  assert_eq!(
    layers.iter().map(|l| l.layer.as_str()).collect::<Vec<_>>(),
    ["mitt", "glove", "a"]
  );
  assert_eq!(layers[0].transform, part(&middle, "mitt").world);
  assert_eq!(layers[1].transform, glove.world);
  let changed = p
    .edit(&batch(
      json!([{"op":"replace","id":"duet","object":dance(40)}]),
    ))
    .unwrap();
  let after = at(&changed, 2500);
  assert_eq!(part(&after, "a").world.x, -65.);
  assert_eq!(part(&after, "b").world.x, 30.);
  assert_eq!(at(&p, 2500), middle);
  let data = serde_json::to_value(&changed).unwrap();
  assert!(data.get("rigs").is_none());
  let loaded: Project = serde_json::from_value(data).unwrap();
  assert_eq!(loaded, changed);
  assert_eq!(at(&loaded, 2500), after);
}

#[test]
fn a_filmed_excerpt_intersects_cues_in_scene_time_once_per_binding() {
  let p = pair();
  let index = SourceIndex::new(&p);
  let matches = |s| {
    index
      .find(&SearchTerms::new(s))
      .map(|hit| hit.id.clone())
      .collect::<Vec<_>>()
  };
  assert_eq!(matches("echo body glove"), [id("stage")]);
  assert_eq!(matches("duet width hand"), [id("duet")]);
  let uses = p.occurrences(&id("duet")).unwrap();
  assert_eq!(p.source_uses(None).unwrap().count(&id("duet")), uses.len());
  assert_eq!(uses.len(), 6);
  let r: Vec<_> = uses.iter().filter(|o| o.placement == id("third")).collect();
  assert_eq!(r.len(), 2);
  assert_eq!(r[0].binding, Some(id("lead")));
  assert_eq!(r[0].span, serde_json::from_value(span(6000, 1500)).unwrap());
  assert_eq!(r[0].offset, Time::millis(1500));
  assert_eq!(r[1].binding, Some(id("echo")));
  assert_eq!(r[1].span, serde_json::from_value(span(6500, 1000)).unwrap());
  assert_eq!(r[1].offset, Time::millis(500));
  assert_eq!(
    r[1].sequence_time(Time::seconds(1)).unwrap(),
    Some(Time::seconds(7))
  );
  assert!(r[1].sequence_time(Time::millis(1500)).unwrap().is_none());
  assert!(p.dependents(&id("duet")).unwrap().contains(&id("film")));
}

#[test]
fn an_inline_absolute_edition_can_replace_a_role_between_two_adjacent_cues() {
  let mut fork = dance(120);
  fork.as_object_mut().unwrap().remove("kind");
  let p = pair().edit(&batch(json!([{"op":"set_rig","id":"stage","rig":{"bindings":[
    {"id":"before","motion":{"kind":"asset","id":"duet"},"span":span(0,2000),"targets":{"body":"a","hand":"glove"}},
    {"id":"after","motion":{"kind":"inline","animation":fork},"span":span(2000,4000),"targets":{"body":"a","hand":"glove"},"mode":"absolute"}
  ]}}]))).unwrap();
  assert_eq!(part(&at(&p, 1000), "a").animated.x, -70.);
  assert_eq!(part(&at(&p, 2000), "a").animated.x, 0.);
  assert_eq!(part(&at(&p, 3000), "a").animated.x, 30.);
  assert_eq!(part(&at(&p, 3000), "a").animated.width, 1.25);
  assert!(
    p.occurrences(&id("duet"))
      .unwrap()
      .iter()
      .all(|o| o.binding == Some(id("before")))
  );
}

#[test]
fn tracking_is_shot_local_and_keeps_a_rotated_offset_point_at_its_gate_coordinate() {
  let p = pair();
  let follow = p.edit(&batch(json!([
    {"op":"set_tracking","id":"close","tracking":{"target":{"layer":"glove","uv":[1,0.25]},"screen":[0.73,0.21]}},
    {"op":"set_motion","id":"close","motion":{"kind":"inline","animation":{"duration":Time::seconds(4),"channels":[
      {"property":"roll","keys":[{"at":Time::ZERO,"value":0},{"at":Time::seconds(4),"value":-95}]},
      {"property":"zoom","keys":[{"at":Time::ZERO,"value":2},{"at":Time::seconds(4),"value":4}]}
    ]}}}
  ]))).unwrap();
  let old = p.picture(&id("wide"), Time::seconds(1)).unwrap();
  assert_eq!(follow.picture(&id("wide"), Time::seconds(1)).unwrap(), old);
  assert_eq!(at(&p, 1500), at(&follow, 1500));
  for ms in [0, 2300, 1750, 3999, 500, 2300] {
    let pic = follow.picture(&id("close"), Time::millis(ms)).unwrap();
    let pos = part(&at(&p, 1000 + ms), "glove").world.point([1., 0.25]);
    assert_eq!(pic.target, Some(pos));
    let screen = pic
      .camera
      .project(pos, pic.content.size(), pic.size)
      .unwrap();
    near(screen[0], 0.73);
    near(screen[1], 0.21);
    assert_eq!(
      pic.camera,
      follow
        .camera_at(follow.shot(&id("close")).unwrap(), Time::millis(ms))
        .unwrap()
    );
  }
  let during = follow.frame(&id("film"), Time::millis(2500)).unwrap();
  assert!(during.transition.unwrap().picture.target.is_none());
  assert_eq!(
    during.picture,
    follow.picture(&id("close"), Time::millis(500)).unwrap()
  );
  let offset = follow
    .edit(&batch(
      json!([{"op":"set_camera","id":"close","camera":{"x":10,"y":-3}}]),
    ))
    .unwrap();
  let direct = follow
    .edit(&batch(
      json!([{"op":"set_camera","id":"close","camera":{}}]),
    ))
    .unwrap();
  let shift = |p: &Project| p.picture(&id("close"), Time::seconds(1)).unwrap().camera;
  near(shift(&offset).x - shift(&direct).x, 10.);
  near(shift(&offset).y - shift(&direct).y, -3.);
  let blocked = follow.edit(&batch(json!([{"op":"set_camera","id":"close","camera":{"projection":{"kind":"perspective","distance":80}}}]))).unwrap();
  assert!(
    blocked
      .picture(&id("close"), Time::ZERO)
      .unwrap_err()
      .to_string()
      .contains("behind")
  );
}

#[test]
fn a_local_pivot_follows_parent_rotation_while_a_label_stays_level_and_a_pointer_aims() {
  let mut base = layer("base", 7., -2., 20.);
  base["transform"]["rotation"] = json!(90);
  base["transform"]["z"] = json!(4);
  base["span"] = span(1000, 1000);
  base["motion"] = json!({"kind":"inline","animation":{"duration":Time::seconds(1),"channels":[
    {"property":"x","keys":[{"at":Time::ZERO,"value":7},{"at":Time::seconds(1),"value":11}]}
  ]}});
  let layers = vec![
    layer("pointer", 0., 0., 18.),
    layer("label", 3., -1., 12.),
    layer("part", 3., -1., 12.),
    base,
    layer("tip", 27., 8., 4.),
  ];
  let p = stage(
    layers,
    json!({"constraints":[
      {"kind":"look_at","layer":"pointer","target":{"layer":"tip"},"offset":15},
      {"kind":"parent","layer":"pointer","target":{"layer":"base","uv":[1,0.5]},"pivot":[0,0.5]},
      {"kind":"follow","layer":"label","target":{"layer":"base","uv":[1,0.5]},"pivot":[0,0.5]},
      {"kind":"parent","layer":"part","target":{"layer":"base","uv":[1,0.5]},"pivot":[0,0.5]}
    ]}),
  )
  .unwrap();
  for (t, x) in [(0, 7.), (1500, 9.), (2000, 11.), (5999, 11.)] {
    let pose = at(&p, t);
    let limb = part(&pose, "part").world;
    let label = part(&pose, "label").world;
    let arrow = part(&pose, "pointer").world;
    xy(limb.point([0., 0.5]), x + 1., 11.);
    xy(label.point([0., 0.5]), x + 3., 7.);
    xy(arrow.point([0., 0.5]), x, 8.);
    near(limb.rotation, 90.);
    near(arrow.rotation, 15.);
    assert_eq!(label.rotation, 0.);
    assert_eq!(arrow.z, 4.);
    let Content::Scene { layers, .. } = p.source_at(&id("stage"), Time::millis(t)).unwrap() else {
      panic!()
    };
    assert_eq!(
      layers.iter().any(|l| l.layer == id("base")),
      (1000..2000).contains(&t)
    );
  }
}

fn reach(a: f64, b: f64, x: f64, bend: &str) -> ScenePose {
  let layers = vec![
    layer("hand", 0., 0., 2.),
    layer("forearm", 0., 0., b),
    layer("arm", 0., 0., a),
    layer("goal", x, 0., 2.),
    layer("root", 0., 0., 2.),
  ];
  let p=stage(layers,json!({"constraints":[
    {"kind":"parent","layer":"hand","target":{"layer":"forearm","uv":[1,0.5]}},
    {"kind":"two_bone_ik","upper":"arm","lower":"forearm","root":{"layer":"root"},"goal":{"layer":"goal"},"bend":bend}
  ]})).unwrap();
  at(&p, 300)
}

#[test]
fn arm_keeps_segment_lengths_and_reaches_or_clamps_without_changing_the_bend() {
  for (a, b, goal, actual) in [
    (5., 5., 8., 8.),
    (6., 4., 12., 10.),
    (6., 4., 1., 2.),
    (4., 6., 1., 2.),
    (5., 5., 0., 0.),
    (4., 6., 0., 2.),
    (5., 5., -8., -8.),
  ] {
    for (dir, sign) in [("clockwise", 1.), ("counterclockwise", -1.)] {
      let pose = reach(a, b, goal, dir);
      let upper = part(&pose, "arm").world;
      let lower = part(&pose, "forearm").world;
      let tip = part(&pose, "hand").world;
      xy(upper.point([0., 0.5]), 0., 0.);
      let joint = upper.point([1., 0.5]);
      xy(lower.point([0., 0.5]), joint[0], joint[1]);
      xy(lower.point([1., 0.5]), actual, 0.);
      near(joint[0].hypot(joint[1]), a);
      near((joint[0] - actual).hypot(joint[1]), b);
      near(tip.x, actual);
      near(tip.y, 0.);
      if goal.abs() == 8. {
        near(joint[1], 3. * sign * goal.signum());
      }
      if goal == 0. && a == b {
        near(joint[1], sign * a);
      }
      assert_eq!(
        pose
          .links
          .iter()
          .filter(|l| l.kind == LinkKind::Bone)
          .count(),
        2
      );
      assert_eq!(
        pose.links.iter().any(|l| l.kind == LinkKind::Unreachable),
        goal != actual
      );
    }
  }
}

#[test]
fn invalid_links_and_channels_do_not_publish_partial_changes() {
  let p = pair();
  let start = at(&p, 1250);
  let binding = json!({"id":"lead","motion":{"kind":"asset","id":"duet"},"targets":{"body":"a","hand":"glove"},"span":span(0,4000)});
  let mut echo = binding.clone();
  echo["id"] = json!("echo");
  let mut missing = echo.clone();
  missing["targets"].as_object_mut().unwrap().remove("hand");
  for (rig, reason) in [
    (
      json!({"constraints":[
        {"kind":"parent","layer":"glove","target":{"layer":"b"}},
        {"kind":"follow","layer":"a","target":{"layer":"glove"}},
        {"kind":"look_at","layer":"b","target":{"layer":"a"}}
      ]}),
      "rig cycle",
    ),
    (
      json!({"constraints":[
        {"kind":"two_bone_ik","upper":"glove","lower":"mitt","root":{"layer":"a"},"goal":{"layer":"b"}},
        {"kind":"parent","layer":"b","target":{"layer":"mitt"}}
      ]}),
      "rig cycle",
    ),
    (json!({"bindings":[binding,echo]}), "overlapping drivers"),
    (json!({"bindings":[missing]}), "role 'hand'"),
    (
      json!({"constraints":[{"kind":"look_at","layer":"a","target":{"layer":"absent"}}]}),
      "missing rig layer 'absent'",
    ),
    (
      json!({"constraints":[{"kind":"look_at","layer":"a","target":{"layer":"b","uv":[1.01,0.3]}}]}),
      "normalized",
    ),
    (
      json!({"bindings":[binding],"constraints":[
        {"kind":"two_bone_ik","upper":"glove","lower":"mitt","root":{"layer":"a"},"goal":{"layer":"b"}}
      ]}),
      "both control X",
    ),
    (
      json!({"constraints":[
        {"kind":"parent","layer":"b","target":{"layer":"a"}},
        {"kind":"follow","layer":"b","target":{"layer":"glove"}}
      ]}),
      "conflicting constraints",
    ),
  ] {
    let err = p
      .edit(&batch(json!([
        {"op":"rename","id":"stage","name":"Invalid edit"},
        {"op":"set_rig","id":"stage","rig":rig}
      ])))
      .unwrap_err()
      .to_string();
    assert!(err.contains(reason), "{err}");
    assert_eq!(p.get(&id("stage")).unwrap().name, "Stage");
    assert_eq!(at(&p, 1250), start);
  }
  let motion = json!({"kind":"inline","animation":{"duration":Time::seconds(1),"channels":[
    {"property":"width","keys":[{"at":Time::ZERO,"value":11}]}
  ]}});
  for (cmd, reason) in [
    (
      json!({"op":"set_motion","id":"stage","layer":"a","motion":motion}),
      "overlapping drivers",
    ),
    (
      json!({"op":"set_motion","id":"stage","layer":"a","motion":{"kind":"asset","id":"duet"}}),
      "bind named",
    ),
    (
      json!({"op":"set_motion","id":"wide","motion":motion}),
      "incompatible",
    ),
    (
      json!({"op":"set_tracking","id":"close","tracking":{"target":{"layer":"missing"}}}),
      "missing tracking target",
    ),
    (
      json!({"op":"set_tracking","id":"replay","tracking":{"target":{"layer":"a"}}}),
      "2D scene",
    ),
  ] {
    let err = p.edit(&batch(json!([cmd]))).unwrap_err().to_string();
    assert!(err.contains(reason), "{err}");
  }
  let duplicate = serde_json::to_string(&binding)
    .unwrap()
    .replace("\"body\":\"a\"", "\"body\":\"b\",\"body\":\"a\"");
  assert!(
    serde_json::from_str::<Binding>(&duplicate)
      .unwrap_err()
      .to_string()
      .contains("duplicate")
  );
}

#[test]
fn deep_reversed_hierarchies_use_an_iterative_schedule_after_reloading() {
  let n = 2048;
  let layers = (0..n)
    .rev()
    .map(|i| layer(&format!("bone{i}"), 1., 0., 2.))
    .collect();
  let constraints: Vec<_> = (1..n)
    .map(|i| {
      json!({
        "kind":"parent","layer":format!("bone{i}"),"target":{"layer":format!("bone{}",i-1)}
      })
    })
    .collect();
  let p = stage(layers, json!({"constraints":constraints})).unwrap();
  let actual = at(&p, 811);
  assert_eq!(actual.layers[0].world.x, n as f64);
  assert_eq!(actual.links.len(), n - 1);
  let encoded = serde_json::to_vec(&p).unwrap();
  let reloaded = serde_json::from_slice(&encoded).unwrap();
  assert_eq!(at(&reloaded, 811), actual);
  let parts = reloaded.scene_parts(&id("stage")).unwrap();
  let mut rows = parts.rows();
  assert_eq!(rows.next().unwrap().descendants, n - 1);
  assert_eq!(rows.last().unwrap().depth, n - 1);
}

#[test]
fn follow_hidden_roles_across_overlapping_cameras_and_a_nested_clip() -> Result<(), Error> {
  let p = pair();
  let stage = id("stage");
  let tracks = p.scene_tracks(&id("film"), &stage)?;
  assert_eq!(tracks.routes.len(), 3);
  assert_eq!(tracks.layers.len(), 4);
  let scene = p.get(&stage)?.object.stage().unwrap();
  let lead = &tracks.layers[2];
  assert_eq!(lead.layer, id("a"));
  let second = &lead.intervals[1];
  assert_eq!(second.bindings[0].animation, Some(id("duet")));
  assert_eq!(second.bindings[0].span.start, Time::seconds(2));
  assert_eq!(second.bindings[0].span.end()?, Time::seconds(5));
  assert_eq!(second.keys.len(), 2);
  assert!(
    second
      .keys
      .iter()
      .all(|k| k.terminal && k.at == Time::seconds(5))
  );
  let hidden = &tracks.layers[3];
  assert_eq!(hidden.layer, id("b"));
  assert!(!hidden.visible);
  assert_eq!(hidden.intervals.len(), 3);
  assert!(hidden.intervals.iter().all(|block| !block.enabled));
  assert_eq!(
    hidden.intervals[2].bindings[0].span.start,
    Time::millis(6500)
  );
  for (i, expected) in [(0, 2500), (1, 1500), (2, 2000)] {
    let at = Time::millis(if i == 2 { 6500 } else { 2500 });
    let sample = tracks
      .sample(&hidden.intervals[i], &scene.layers[3], at)?
      .unwrap();
    assert_eq!(sample.scene_at, Time::millis(expected));
    assert_eq!(sample.layer_at, sample.scene_at);
  }
  assert!(p.scene_tracks(&id("duet"), &stage).is_err());
  assert!(p.scene_tracks(&id("film"), &id("wide")).is_err());
  Ok(())
}

#[test]
fn a_long_performance_only_visits_keys_in_the_selected_take() -> Result<(), Error> {
  let keys = (0..=6000)
    .map(|n| json!({"at":Time::millis(n),"value":n as f64 /100.}))
    .collect::<Vec<_>>();
  let mut label = layer("pin", 0., 0., 40.);
  label["motion"] = json!({"kind":"inline","animation":{"duration":Time::seconds(6),
    "channels":[{"property":"x","keys":keys}]}});
  let p = stage(vec![label], json!({}))?;
  let shots = (0..64)
    .map(|n| json!({"id":format!("piece-{n}"),"shot":"moment"}))
    .collect::<Vec<_>>();
  let size = json!({"width":640,"height":360});
  let p=p.edit(&batch(json!([
    {"op":"create","id":"moment","name":"Turn","object":{"kind":"shot","size":size,"source":"stage","duration":Time::millis(200),"offset":Time::millis(4700)}},
    {"op":"create","id":"long","name":"Many takes","object":{"kind":"sequence","size":size,"frame_duration":Time::millis(40),"shots":shots}}
  ])))?;
  let tracks = p.scene_tracks(&id("long"), &id("stage"))?;
  assert_eq!(tracks.layers[0].intervals.len(), 64);
  for interval in &tracks.layers[0].intervals {
    assert_eq!(interval.keys.len(), 201);
    assert_eq!(interval.keys[0].at, interval.span.start);
    assert_eq!(interval.keys[200].at, interval.span.end()?);
    assert!(interval.keys[200].terminal);
  }
  Ok(())
}

#[test]
fn unrelated_sequences_do_not_spend_the_budget_of_a_short_scene_inspection() -> Result<(), Error> {
  let p = pair();
  let film = id("film");
  let stage = id("stage");
  let original = p.scene_tracks(&film, &stage)?;
  // Every generation contains two instances of the preceding shot.
  // The shared graph is small, the number of paths to the stage is large.
  let size = json!({"width":640,"height":360});
  let mut edits = vec![];
  let mut shot = "wide".to_owned();
  for i in 0..15 {
    let cut = format!("input-{i}");
    let scene = format!("pair-{i}");
    let next = format!("duo-{i}");
    let item = |id: &str| {
      json!({"id":id,"span":span(0,3000),"source":cut,
        "transform":{"width":260,"height":146}})
    };
    edits.extend(batch(json!([
      {"op":"create","id":cut,"name":"Repeat","object":{"kind":"clip","source":shot,"span":span(0,3000)}},
      {"op":"create","id":scene,"name":"Pair","object":{"kind":"scene_2d","size":size,"duration":Time::seconds(3),"layers":[item("left"),item("right")]}},
      {"op":"create","id":next,"name":"Alternate","object":{"kind":"shot","size":size,"source":scene,"duration":Time::seconds(3)}}
    ])));
    shot = next;
  }
  edits.extend(batch(json!([
    {"op":"create","id":"crowded","name":"Many appearances","object":{"kind":"sequence","size":size,"frame_duration":Time::millis(40),
    "shots":[{"id":"all","shot":shot}]}}
  ])));
  let others = p.edit(&edits)?;
  assert_eq!(others.scene_tracks(&film, &stage)?, original);
  assert!(others.scene_tracks(&id("crowded"), &stage).is_err());
  Ok(())
}

#[test]
fn a_material_point_drives_the_rig_and_camera_through_an_animated_fold() -> Result<(), Error> {
  let mut cloth = layer("cloth", 10., 12., 80.);
  cloth["transform"]["height"] = json!(40);
  cloth["transform"]["rotation"] = json!(20);
  cloth["visible"] = json!(false);
  cloth["mesh"] = json!({"columns":2,"rows":2,"offsets":[[0,0],[0,0],[0,0],[0.5,-0.5]]});
  let target = json!({"layer":"cloth","uv":[0.75,0.75],"space":"surface"});
  let rigid = json!({"layer":"cloth","uv":[0.75,0.75]});
  let rig = json!({
    "bindings":[{"id":"fold","span":span(0,6000),"targets":{"sleeve":"cloth"},
      "motion":{"kind":"inline","animation":{"duration":Time::seconds(6),"channels":[
        {"target":"sleeve","property":"deformation","keys":[{"at":Time::ZERO,"value":0},{"at":Time::seconds(6),"value":1}]}
      ]}}}],
    "constraints":[
      {"kind":"parent","layer":"tag","target":target},
      {"kind":"follow","layer":"mark","target":target},
      {"kind":"follow","layer":"static","target":rigid},
      {"kind":"look_at","layer":"pointer","target":target},
      {"kind":"two_bone_ik","upper":"arm","lower":"wrist","root":{"layer":"cloth","space":"surface","uv":[0.625,0.625]},"goal":target}
    ]
  });
  let project = stage(
    vec![
      layer("tag", 0., 0., 1.),
      layer("mark", 0., 0., 1.),
      layer("static", 0., 0., 1.),
      layer("pointer", 0., 0., 9.),
      layer("arm", 0., 0., 17.),
      layer("wrist", 0., 0., 17.),
      cloth,
    ],
    rig,
  )?;
  let p = project.edit(&batch(json!([
    {"op":"set_tracking","id":"close","tracking":{"target":target,"screen":[0.4,0.7]}},
    {"op":"set_lens","id":"close","lens":{"focus_distance":400,"aperture":23},"target":target}
  ])))?;
  let parts = p.scene_parts(&id("stage"))?;
  assert_eq!(parts.get(&id("wrist")).unwrap().root, &id("cloth"));
  assert_eq!(
    parts.get(&id("mark")).unwrap().via,
    Some(Attachment::Follow)
  );
  assert_eq!(parts.get(&id("pointer")).unwrap().root, &id("pointer"));
  let surface: Anchor = serde_json::from_value(target).unwrap();
  let legacy: Anchor = serde_json::from_value(rigid.clone()).unwrap();
  assert_eq!(
    serde_json::to_value(&legacy).unwrap(),
    json!({"layer":"cloth","uv":[0.75,0.75]})
  );
  for ms in [0, 750, 2000, 3999, 0] {
    let t = Time::millis(ms + 1000);
    let pose = p.scene_pose(&id("stage"), t)?;
    let body = part(&pose, "cloth");
    let amount = (ms + 1000) as f64 / 6000.;
    let [x, y, z] = body
      .world
      .point([0.75 + 0.25 * amount, 0.75 - 0.25 * amount]);
    let root = body
      .world
      .point([0.625 + 0.125 * amount, 0.625 - 0.125 * amount]);
    near(body.mesh.as_ref().unwrap().amount, amount);
    assert!(!body.visible);
    xy(p.anchor_point(&id("stage"), t, &surface)?, x, y);
    for who in ["tag", "mark"] {
      xy(part(&pose, who).world.position(), x, y);
    }
    near(part(&pose, "tag").world.rotation, 20.);
    near(part(&pose, "mark").world.rotation, 0.);
    near(
      part(&pose, "pointer").world.rotation,
      y.atan2(x).to_degrees(),
    );
    let [rx, ry, _] = pose.point(&legacy)?;
    xy(part(&pose, "static").world.position(), rx, ry);
    xy(part(&pose, "arm").world.point([0., 0.5]), root[0], root[1]);
    xy(part(&pose, "wrist").world.point([1., 0.5]), x, y);
    let pic = p.picture(&id("close"), Time::millis(ms))?;
    xy(pic.target.unwrap(), x, y);
    let projected = pic
      .camera
      .project([x, y, z], pic.content.size(), pic.size)
      .unwrap();
    near(projected[0], 0.4);
    near(projected[1], 0.7);
    near(pic.camera.lens.unwrap().focus_distance, 400. - z);
  }
  Ok(())
}

#[test]
fn surface_targets_require_a_real_mesh_in_every_consumer() {
  let p = pair();
  let target = json!({"layer":"a","space":"surface"});
  for edit in [
    json!({"op":"set_rig","id":"stage","rig":{"constraints":[{"kind":"follow","layer":"b","target":target}]}}),
    json!({"op":"set_lens","id":"close","lens":{"focus_distance":400,"aperture":50},"target":target}),
    json!({"op":"set_tracking","id":"close","tracking":{"target":target}}),
  ] {
    let err = p.edit(&batch(json!([edit]))).unwrap_err().to_string();
    assert!(err.contains("mesh"), "{err}");
  }
  let point: Anchor = serde_json::from_value(target).unwrap();
  assert!(p.anchor_point(&id("stage"), Time::ZERO, &point).is_err());
  assert!(at(&p, 400).point(&point).is_err());
}

#[test]
fn changing_an_attachment_space_is_reviewable_and_can_be_reconciled_with_a_grid_edit()
-> Result<(), Error> {
  let mut art = layer("cloth", 12., 20., 100.);
  let grid = json!({"rows":2,"columns":2,"amount":0.75,"offsets":[[0,0],[0,0],[0,0],[0.1,0.2]]});
  art["mesh"] = grid;
  let base = stage(vec![art.clone(), layer("tag", 0., 0., 12.)], json!({}))?;
  let attach = |space: &str| {
    let target = json!({"space":space,"layer":"cloth","uv":[0.8,0.8]});
    batch(json!([
      {"op":"set_tracking","id":"close","tracking":{"target":target}},
      {"op":"set_lens","id":"close","lens":{"aperture":15,"focus_distance":400},"target":target},
      {"op":"set_rig","id":"stage","rig":{"constraints":[{"kind":"follow","layer":"tag","target":target}]}}
    ]))
  };
  let start = base.edit(&attach("rigid"))?;
  let motion = start.edit(&attach("surface"))?;
  let changes = start.component_changes(&motion);
  assert_eq!(changes.len(), 3);
  for change in &changes {
    assert!(
      change
        .working
        .as_ref()
        .is_some_and(|target| target.contains("Surface")),
      "{change:?}"
    );
    assert!(!change.base.as_ref().unwrap().contains("Surface"));
  }
  let mut update = start.get(&id("stage"))?.object.clone();
  let Object::Scene2D(s) = &mut update else {
    unreachable!()
  };
  s.layers[0].mesh.as_mut().unwrap().amount = 1.;
  let published = start.edit(&[Edit::Replace {
    id: id("stage"),
    object: update.clone(),
  }])?;
  let merged = start.reconcile(&motion, &published, &[])?;
  let combined = merged.preview.unwrap();
  let t = Time::millis(1800);
  let point = combined
    .picture(&id("close"), Time::millis(800))?
    .target
    .unwrap();
  let pose = combined.scene_pose(&id("stage"), t)?;
  assert_eq!(point, part(&pose, "tag").world.position());
  assert_ne!(
    point,
    motion
      .picture(&id("close"), Time::millis(800))?
      .target
      .unwrap()
  );
  let Object::Scene2D(s) = &mut update else {
    unreachable!()
  };
  s.layers[0].mesh = None;
  let bare = start.edit(&[Edit::Replace {
    id: id("stage"),
    object: update,
  }])?;
  let conflict = start.reconcile(&motion, &bare, &[])?;
  assert!(conflict.preview.is_none());
  assert!(conflict.problem.unwrap().contains("mesh"));
  for bad in [
    json!({"layer":"cloth","space":"surface","uv":[-0.1,0.4]}),
    json!({"layer":"cloth","space":"surface","depth":0.6}),
    json!({"layer":"tag","space":"surface"}),
    json!({"layer":"missing","space":"surface"}),
  ] {
    assert!(
      combined
        .anchor_point(&id("stage"), t, &serde_json::from_value(bad).unwrap())
        .is_err()
    );
  }
  Ok(())
}
