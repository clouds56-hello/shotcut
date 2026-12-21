use review_core::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn id(s: &str) -> Id {
  s.parse().unwrap()
}
fn edit(p: &Project, edits: Value) -> Project {
  p.edit(&serde_json::from_value::<Vec<Edit>>(edits).unwrap())
    .unwrap()
}

fn setup() -> Project {
  let d = Time::seconds(5);
  let size = json!({"width":1280,"height":720});
  let full = json!({"start":Time::ZERO,"duration":d});
  edit(
    &Project::default(),
    json!([
      {"op":"create","id":"shell","name":"Cabin","object":{"kind":"geometry","shape":"box"}},
      {"op":"create","id":"sign","name":"Sign","object":{"kind":"title","text":"Summit","size":size,"font_size":48}},
      {"op":"create","id":"stage","name":"Station","object":{"kind":"scene_3d","size":size,"duration":d,"layers":[
        {"id":"lift","source":"shell","span":full,"transform":{"width":20,"height":10,"depth":8}},
        {"id":"board","source":"sign","span":full,"transform":{"width":100,"height":40}}
      ]}},
      {"op":"create","id":"take","name":"Ride","object":{"kind":"shot","size":size,"source":"stage","duration":d,
        "camera":{"projection":{"kind":"perspective","distance":800}}}},
      {"op":"create","id":"film","name":"First ride","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},"shots":[
        {"id":"a","shot":"take"},{"id":"b","shot":"take"},{"id":"c","shot":"take"}
      ]}}
    ]),
  )
}

fn order(p: &Project, items: &str) -> Project {
  let mut seq = p.sequence(&id("film")).unwrap().clone();
  seq.shots = items
    .chars()
    .map(|c| Placement {
      id: id(&c.to_string()),
      shot: id("take"),
      transition: None,
    })
    .collect();
  p.edit(&[Edit::Replace {
    id: id("film"),
    object: Object::Sequence(seq),
  }])
  .unwrap()
}
fn ids(p: &Project) -> String {
  p.sequence(&id("film"))
    .unwrap()
    .shots
    .iter()
    .map(|p| p.id.as_str())
    .collect()
}

#[test]
fn a_light_focus_and_motion_keep_independent_paint_and_framing() {
  let p = setup();
  let local = json!([
    {"op":"set_material","id":"stage","layer":"lift","material":{"albedo":[0.7,0.1,0.1]}},
    {"op":"set_camera","id":"take","camera":{"zoom":1.8,"projection":{"kind":"perspective","distance":800}}},
    {"op":"rename","id":"sign","name":"Top station"}
  ]);
  let published = json!([
    {"op":"set_motion","id":"stage","layer":"lift","motion":{"kind":"inline","animation":{"duration":Time::seconds(5),
      "channels":[{"property":"x","keys":[{"at":Time::ZERO,"value":10},{"at":Time::seconds(5),"value":40}]}]}}},
    {"op":"set_lighting","id":"stage","lighting":{"ambient":[0.2,0.4,0.5],"lights":[]}},
    {"op":"set_lens","id":"take","lens":{"aperture":18,"focus_distance":800},"target":{"layer":"lift"}},
    {"op":"set_text","id":"sign","text":"Top station"}
  ]);
  let a = edit(&p, local);
  let b = edit(&p, published.clone());
  let expected = edit(&a, published);
  for (work, head) in [(&a, &b), (&b, &a)] {
    let plan = p.reconcile(work, head, &[]).unwrap();
    assert_eq!(plan.preview.as_ref(), Some(&expected));
    assert_eq!(plan.unresolved, 0);
    assert_eq!(
      plan
        .changes
        .iter()
        .map(|c| c.at.part)
        .collect::<BTreeSet<_>>(),
      BTreeSet::from([
        Part::Name,
        Part::TitleText,
        Part::Camera,
        Part::Lens,
        Part::Environment,
        Part::Light,
        Part::Motion,
        Part::Material
      ])
    );
    for c in &plan.changes {
      assert_eq!(
        c.at.item.is_some(),
        matches!(c.at.part, Part::Light | Part::Motion | Part::Material)
      );
    }
    assert_eq!(
      plan
        .changes
        .iter()
        .map(|c| &c.at)
        .collect::<BTreeSet<_>>()
        .len(),
      plan.changes.len()
    );
    let preview = plan.preview.unwrap();
    let frame = preview.frame(&id("film"), Time::seconds(7)).unwrap();
    assert_eq!(frame.picture.camera.zoom, 1.8);
    assert_eq!(preview.occurrences(&id("stage")).unwrap().len(), 3);
  }
  assert_eq!(a.component_changes(&b).len(), 8);
  assert!(a.component_changes(&a).is_empty());
}

#[test]
fn every_conflicting_component_needs_exactly_one_explicit_side() {
  let p = setup();
  let shot = |z: f64| {
    edit(
      &p,
      json!([
        {"op":"set_camera","id":"take","camera":{"zoom":z}},
        {"op":"set_text","id":"sign","text":format!("Floor {z}")}
      ]),
    )
  };
  let (a, b) = (shot(2.), shot(3.));
  let merge = |choices: &[Resolution]| p.reconcile(&a, &b, choices);
  let plan = merge(&[]).unwrap();
  assert_eq!(plan.unresolved, 2);
  assert!(plan.preview.is_none());
  let choices = plan
    .changes
    .iter()
    .map(|c| Resolution {
      at: c.at.clone(),
      take: if c.at.part == Part::Camera {
        Side::Working
      } else {
        Side::Published
      },
    })
    .collect::<Vec<_>>();
  assert_eq!(merge(&choices[..1]).unwrap().unresolved, 1);
  assert!(merge(&[choices[0].clone(), choices[0].clone()]).is_err());
  assert!(p.reconcile(&a, &a, &choices).is_err());
  assert_eq!(
    merge(&choices).unwrap().preview.unwrap(),
    edit(&a, json!([{"op":"set_text","id":"sign","text":"Floor 3"}]))
  );
  let same = p.reconcile(&a, &a, &[]).unwrap();
  assert_eq!(same.preview.unwrap(), a);
  assert!(same.changes.iter().all(|c| c.source == ChangeSource::Both));
}

#[test]
fn order_keeps_independent_insertions_and_never_discards_a_losing_take() {
  let p = setup();
  for (left, right, expected) in [
    ("axbc", "abyc", "axbyc"),
    ("ac", "abcy", "acy"),
    ("bac", "abcy", "bacy"),
    ("axbc", "axbc", "axbc"),
    ("axbc", "aybc", "axybc"),
    ("cab", "bca", "cab"),
    ("bac", "axbc", "baxc"),
  ] {
    let a = order(&p, left);
    let b = order(&p, right);
    let plan = p.reconcile(&a, &b, &[]).unwrap();
    let conflict = matches!(
      (left, right),
      ("axbc", "aybc") | ("cab", "bca") | ("bac", "axbc")
    );
    if conflict {
      assert_eq!(plan.unresolved, 1, "{left} + {right}");
      let change = plan
        .changes
        .iter()
        .find(|v| v.source == ChangeSource::Conflict)
        .unwrap();
      assert_eq!(change.at.part, Part::ShotOrder);
      let choose = |take| {
        p.reconcile(
          &a,
          &b,
          &[Resolution {
            at: change.at.clone(),
            take,
          }],
        )
        .unwrap()
        .preview
        .unwrap()
      };
      assert_eq!(ids(&choose(Side::Working)), expected);
      assert_eq!(
        ids(&choose(Side::Published)),
        if right == "aybc" { "ayxbc" } else { right }
      );
    } else {
      assert_eq!(ids(&plan.preview.unwrap()), expected);
      assert_eq!(
        ids(&p.reconcile(&b, &a, &[]).unwrap().preview.unwrap()),
        expected
      );
    }
  }
}

#[test]
fn removing_a_moved_placement_or_modified_layer_requires_consent() {
  let p = setup();
  let a = order(&p, "ac");
  let b = order(&p, "bac");
  let plan = p.reconcile(&a, &b, &[]).unwrap();
  assert_eq!(plan.unresolved, 1);
  let at = plan.changes[0].at.clone();
  assert_eq!(at.part, Part::Placement);
  assert_eq!(at.item, Some(id("b")));
  for (take, expected) in [(Side::Working, &a), (Side::Published, &b)] {
    assert_eq!(
      &p.reconcile(
        &a,
        &b,
        &[Resolution {
          at: at.clone(),
          take
        }]
      )
      .unwrap()
      .preview
      .unwrap(),
      expected
    );
  }
  let Object::Scene3D(mut scene) = p.get(&id("stage")).unwrap().object.clone() else {
    unreachable!()
  };
  scene.stage.layers.remove(1);
  let a = p
    .edit(&[Edit::Replace {
      id: id("stage"),
      object: Object::Scene3D(scene),
    }])
    .unwrap();
  let b = edit(
    &p,
    json!([{"op":"set_visibility","id":"stage","layer":"board","visible":false}]),
  );
  let plan = p.reconcile(&a, &b, &[]).unwrap();
  assert_eq!(plan.unresolved, 1);
  assert_eq!(plan.changes[0].at.part, Part::Layer);
  let c = edit(
    &p,
    json!([{"op":"set_tracking","id":"take","tracking":{"target":{"layer":"board"}}}]),
  );
  let blocked = p.reconcile(&a, &c, &[]).unwrap();
  assert_eq!(blocked.unresolved, 0);
  assert!(blocked.preview.is_none() && blocked.problem.unwrap().contains("board"));
}

#[test]
fn named_components_scope_targets_to_the_used_range_and_occurrence() {
  let p = setup();
  let Object::Scene3D(mut scene) = p.get(&id("stage")).unwrap().object.clone() else {
    unreachable!()
  };
  scene.stage.layers[0].span = Span {
    start: Time::seconds(2),
    duration: Time::seconds(1),
  };
  let q = p
    .edit(&[Edit::Replace {
      id: id("stage"),
      object: Object::Scene3D(scene),
    }])
    .unwrap();
  let where_ = p.component_changes(&q)[0].at.clone();
  assert_eq!(where_.part, Part::LayerInput);
  let related = q.component_uses(&where_).unwrap();
  assert_eq!(related.len(), 3);
  assert_eq!(related[2].layers, vec![id("lift")]);
  assert_eq!(related[2].span.start, Time::seconds(12));
  assert_eq!(related[2].span.duration, Time::seconds(1));
  let film = order(&q, "abxc");
  let placement = q.component_changes(&film)[0].at.clone();
  assert!(q.component_uses(&placement).unwrap().is_empty());
  let added = film.component_uses(&placement).unwrap();
  assert_eq!(added.len(), 1);
  assert_eq!(added[0].placement, id("x"));
}

#[test]
fn summaries_show_only_the_changed_property_on_every_side() {
  let p = setup();
  let tilt = |roll: f64| {
    edit(
      &p,
      json!([{"op":"set_camera","id":"take","camera":{
        "projection":{"kind":"perspective","distance":800},"roll":roll
      }}]),
    )
  };
  let plan = p.reconcile(&tilt(7.), &tilt(-7.), &[]).unwrap();
  let c = &plan.changes[0];
  assert_eq!(c.base.as_deref(), Some("Roll 0°"));
  assert_eq!(c.working.as_deref(), Some("Roll +7°"));
  assert_eq!(c.published.as_deref(), Some("Roll -7°"));
  let mut sign = p.get(&id("sign")).unwrap().object.clone();
  let Object::Title(t) = &mut sign else {
    unreachable!()
  };
  t.color[0] = 0.25;
  let colored = p
    .edit(&[Edit::Replace {
      id: id("sign"),
      object: sign,
    }])
    .unwrap();
  let labels = p.component_changes(&colored);
  assert_eq!(labels[0].base.as_deref(), Some("RGBA 1 / 1 / 1 / 1"));
  assert_eq!(labels[0].working.as_deref(), Some("RGBA 0.25 / 1 / 1 / 1"));
  let moved = edit(
    &p,
    json!([{"op":"set_transform","id":"stage","layer":"lift","transform":{
      "x":42,"width":20,"height":10,"depth":8
    }}]),
  );
  assert_eq!(
    p.component_changes(&moved)[0].working.as_deref(),
    Some("X 42")
  );
}

#[test]
fn show_the_moved_key_late_word_and_reordered_tail_even_when_counts_match() {
  let p = setup();
  let animated = |x: f64| {
    edit(
      &p,
      json!([{"op":"set_motion","id":"take","motion":{
        "kind":"inline","animation":{"duration":Time::seconds(5),"channels":[
          {"property":"x","keys":[
            {"at":Time::ZERO,"value":0},{"at":Time::seconds(2),"value":x},{"at":Time::seconds(5),"value":0}
          ]}
        ]}
      }}]),
    )
  };
  let c = animated(16.).component_changes(&animated(32.));
  assert!(c[0].base.as_ref().unwrap().contains("Key 2 · 2.000 s · 16"));
  assert!(
    c[0]
      .working
      .as_ref()
      .unwrap()
      .contains("Key 2 · 2.000 s · 32")
  );
  let caption = |name: &str| {
    edit(
      &p,
      json!([{"op":"set_text","id":"sign","text":format!("{}{name}","Long introduction → ".repeat(24))}]),
    )
  };
  let c = caption("Summit").component_changes(&caption("Valley"));
  assert!(c[0].base.as_ref().unwrap().ends_with("Summit"));
  assert!(c[0].working.as_ref().unwrap().ends_with("Valley"));
  let a = order(&p, "abcdefghijklmnopq");
  let b = order(&p, "abcdefghijklmnoqp");
  let c = a.component_changes(&b);
  assert_eq!(c[0].at.part, Part::ShotOrder);
  assert!(c[0].base.as_ref().unwrap().contains("p → q"));
  assert!(c[0].working.as_ref().unwrap().contains("q → p"));
}

#[test]
fn order_and_transition_links_only_cover_the_changed_part_of_the_cut() {
  let p = setup();
  let film = id("film");
  let mut long = p.sequence(&film).unwrap().clone();
  let repeat = long.shots[0].clone();
  long.shots = (0..512)
    .map(|i| Placement {
      id: id(&format!("part-{i}")),
      ..repeat.clone()
    })
    .collect();
  let replace = |s: Sequence| {
    p.edit(&[Edit::Replace {
      id: film.clone(),
      object: Object::Sequence(s),
    }])
    .unwrap()
  };
  let before = replace(long.clone());
  long.shots.swap(509, 510);
  let after = replace(long);
  let differences = before.component_changes(&after);
  assert_eq!(differences.len(), 1);
  let swap = &differences[0];
  assert_eq!(swap.at.part, Part::ShotOrder);
  // The address itself still names the entire order. The particular
  // comparison has enough information to jump directly to the swap.
  assert_eq!(before.component_uses(&swap.at).unwrap().len(), 512);
  let uses = |p: &Project| {
    p.change_uses(swap)
      .unwrap()
      .into_iter()
      .map(|o| (o.placement, o.span.start))
      .collect::<Vec<_>>()
  };
  assert_eq!(
    uses(&before),
    [
      (id("part-509"), Time::seconds(2545)),
      (id("part-510"), Time::seconds(2550))
    ]
  );
  assert_eq!(
    uses(&after),
    [
      (id("part-510"), Time::seconds(2545)),
      (id("part-509"), Time::seconds(2550))
    ]
  );
  let removal = p.component_changes(&order(&p, "ac"));
  let simple = &removal[0];
  let mut scene = p.sequence(&film).unwrap().clone();
  scene.shots[1].transition = Some(Transition {
    from: id("a"),
    duration: Time::seconds(1),
    blend: Blend::Dissolve,
    easing: Easing::Linear,
  });
  let dissolve = replace(scene);
  for change in [
    &p.component_changes(&dissolve)[0],
    &dissolve.component_changes(&p)[0],
  ] {
    assert_eq!(change.at.part, Part::Transition);
    assert_eq!(
      p.change_uses(change).unwrap()[0].span,
      Span {
        start: Time::seconds(5),
        duration: Time::new(1, 24).unwrap()
      }
    );
    assert_eq!(
      dissolve.change_uses(change).unwrap()[0].span,
      Span {
        start: Time::seconds(4),
        duration: Time::seconds(1)
      }
    );
  }
  assert_eq!(simple.base.as_deref(), Some("Ride · take"));
}

#[test]
fn three_way_order_resolutions_keep_the_same_set_of_review_locations() {
  let p = setup();
  let w = order(&p, "bac");
  let h = order(&p, "acb");
  let plan = p.reconcile(&w, &h, &[]).unwrap();
  assert_eq!(plan.unresolved, 1);
  let change = &plan.changes[0];
  for take in [Side::Published, Side::Working] {
    let result = p
      .reconcile(
        &w,
        &h,
        &[Resolution {
          at: change.at.clone(),
          take,
        }],
      )
      .unwrap();
    for snapshot in [&p, &w, &h, &result.preview.unwrap()] {
      assert_eq!(snapshot.change_uses(&result.changes[0]).unwrap().len(), 3);
    }
  }
}
