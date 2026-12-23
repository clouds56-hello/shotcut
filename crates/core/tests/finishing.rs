use review_core::*;
use serde_json::{Value, json};

fn id(name: &str) -> Id {
  name.parse().unwrap()
}
fn batch(data: Value) -> Vec<Edit> {
  serde_json::from_value(data).unwrap()
}

fn overlay(name: &str, source: &str, start: u64, duration: u64) -> Value {
  json!({"kind":"overlay","layer":{
    "id":name,"source":source,
    "span":{"start":Time::millis(start),"duration":Time::millis(duration)},
    "transform":{"width":180,"height":44,"y":50},
    "motion":{"kind":"asset","id":"slide"}
  }})
}

fn edit() -> Project {
  let size = json!({"width":640,"height":360});
  Project::default().edit(&batch(json!([
    {"op":"create","id":"words","name":"Route","object":{
      "kind":"title","text":"North ridge\n\u{96ea}\u{9053}","size":{"width":360,"height":88},"font_size":36,"align":"left"
    }},
    {"op":"create","id":"slide","name":"Slide","object":{"kind":"animation","duration":Time::seconds(1),
      "channels":[{"property":"x","keys":[{"at":Time::ZERO,"value":-20},{"at":Time::seconds(1),"value":20}]}]}},
    {"op":"create","id":"art","name":"Mountain","object":{
      "kind":"media","path":"mountain.png","media":{"kind":"image","size":size}
    }},
    {"op":"create","id":"room","name":"Room","object":{
      "kind":"scene_2d","size":size,"duration":Time::seconds(4),"layers":[
        {"id":"sign","source":"words","span":{"start":Time::ZERO,"duration":Time::seconds(4)},"transform":{"width":180,"height":44}}
      ]
    }},
    {"op":"create","id":"first","name":"Wide","object":{
      "kind":"shot","source":"room","size":size,"duration":Time::seconds(3),"offset":Time::seconds(1),"camera":{"x":20,"zoom":2},
      "post":[{"kind":"blur","sigma":5},overlay("name","words",1000,1500),{"kind":"exposure","stops":0.25}]
    }},
    {"op":"create","id":"insert","name":"Insert","object":{
      "kind":"clip","source":"first","span":{"start":Time::millis(1250),"duration":Time::millis(1500)}
    }},
    {"op":"create","id":"last","name":"Detail","object":{
      "kind":"shot","source":"art","size":size,"duration":Time::seconds(3),"post":[overlay("pip","insert",500,1500)]
    }},
    {"op":"create","id":"film","name":"Cut","object":{
      "kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},
      "shots":[{"id":"one","shot":"first"},{"id":"two","shot":"last","transition":{"from":"one","duration":Time::seconds(1)}}],
      "post":[overlay("line","words",1750,1500)]
    }}
  ]))).unwrap()
}

fn effect(post: &[ResolvedEffect], idx: usize) -> &Plane {
  post[idx].overlay().unwrap()
}

#[test]
fn blend_is_local_to_a_layer_or_overlay() {
  let p = edit();
  let q = p
    .edit(&batch(json!([
      {"op":"set_blend","id":"room","layer":"sign","blend":"normal","blend_space":"srgb"},
      {"op":"set_blend","id":"room","layer":"sign","blend":"screen"},
      {"op":"set_blend","id":"first","layer":"name","blend":"screen"},
      {"op":"set_blend","id":"film","layer":"line","blend":"screen"}
    ])))
    .unwrap();
  let f = q.frame(&id("film"), Time::millis(1900)).unwrap();
  let Content::Scene { layers, .. } = f.picture.content else {
    unreachable!()
  };
  assert_eq!(layers[0].blend, BlendMode::Screen);
  assert_eq!(layers[0].blend_space, BlendSpace::Srgb);
  assert_eq!(effect(&f.post, 0).blend_space, BlendSpace::Linear);
  assert_eq!(effect(&f.picture.post, 1).blend, BlendMode::Screen);
  assert_eq!(effect(&f.post, 0).blend, BlendMode::Screen);
  let original = p.frame(&id("film"), Time::millis(1900)).unwrap();
  assert_eq!(effect(&original.post, 0).blend, BlendMode::Normal);
  assert!(
    p.edit(&batch(
      json!([{"op":"set_blend","id":"film","layer":"sign","blend":"screen"}])
    ))
    .is_err()
  );
}

#[test]
fn a_title_has_independent_scene_shot_and_sequence_clocks() {
  let p = edit();
  let film = id("film");
  let frame = |ms| p.frame(&film, Time::millis(ms)).unwrap();
  assert_eq!(frame(999).picture.post.len(), 2);
  let middle = frame(1500);
  assert_eq!(middle.picture.camera.zoom, 2.);
  let label = effect(&middle.picture.post, 1);
  assert_eq!(label.transform.x, 0.);
  assert_eq!(label.transform.y, 50.);
  assert_eq!(
    middle.sources().iter().map(|s| s.at).collect::<Vec<_>>(),
    [Time::millis(2500), Time::millis(500)]
  );
  let start = frame(2000);
  assert_eq!(start.transition.as_ref().unwrap().progress, 0.);
  assert_eq!(start.sources().len(), 3);
  assert_eq!(effect(&start.post, 0).transform.x, -10.);
  assert_eq!(frame(2499).sources().len(), 4);
  let pip = frame(2500);
  assert_eq!(pip.sources().len(), 5);
  let Content::Filmed { picture, .. } = &effect(&pip.picture.post, 0).content else {
    panic!()
  };
  assert_eq!(picture.at, Time::millis(1250));
  assert_eq!(effect(&picture.post, 1).transform.x, -10.);
  assert!(frame(3250).post.is_empty());
  assert!(frame(4000).picture.post.is_empty());
  assert_eq!(
    serde_json::from_value::<Project>(serde_json::to_value(&p).unwrap()).unwrap(),
    p
  );
}

#[test]
fn trace_clipped_overlays_and_change_only_the_text() {
  let base = edit();
  let words = id("words");
  let list = base.occurrences(&words).unwrap();
  assert_eq!(list.len(), 5);
  assert_eq!(list[0].layer_owners, [id("room")]);
  assert_eq!(list[1].layer_owners, [id("first")]);
  assert_eq!(list[2].layer_owners, [id("film")]);
  let sign = list
    .iter()
    .find(|s| s.layers == [id("pip"), id("sign")])
    .unwrap();
  assert_eq!(sign.layer_owners, [id("last"), id("room")]);
  assert_eq!(list[0].offset, Time::seconds(1));
  assert_eq!(list[1].post, Some(id("first")));
  assert_eq!(list[2].post, Some(id("film")));
  assert_eq!(list[2].placement, id("line"));
  assert_eq!(list[2].shot, None);
  let nested = list
    .iter()
    .find(|s| s.layers == [id("pip"), id("name")])
    .unwrap();
  assert_eq!(
    nested.span,
    Span {
      start: Time::millis(2500),
      duration: Time::millis(1250)
    }
  );
  assert_eq!(nested.layer_owners, [id("last"), id("first")]);
  assert_eq!(nested.offset, Time::millis(250));
  assert_eq!(
    nested.sequence_time(Time::millis(350)).unwrap(),
    Some(Time::millis(2600))
  );
  assert_eq!(base.occurrences(&id("slide")).unwrap().len(), 4);
  let new = base
    .edit(&batch(
      json!([{"op":"set_text","id":"words","text":"Last cable car"}]),
    ))
    .unwrap();
  assert_eq!(new.diff(&base).len(), 1);
  assert_eq!(new.occurrences(&words).unwrap(), list);
  assert!(new.dependents(&words).unwrap().contains(&id("film")));
  let hidden = new
    .edit(&batch(json!([
      {"op":"set_visibility","id":"film","layer":"line","visible":false},
      {"op":"set_transform","id":"first","layer":"name","transform":{"x":2,"width":36,"height":12}}
    ])))
    .unwrap();
  assert!(!hidden.occurrences(&words).unwrap()[2].enabled);
  let counts = hidden.source_uses(None).unwrap();
  assert_eq!(counts.count(&words), list.len());
  assert_eq!(counts.count(&id("slide")), 4);
  assert!(
    hidden
      .frame(&id("film"), Time::seconds(2))
      .unwrap()
      .post
      .is_empty()
  );
  assert_eq!(
    effect(
      &hidden.picture(&id("first"), Time::seconds(1)).unwrap().post,
      1
    )
    .transform
    .height,
    12.
  );
}

#[test]
fn searchable_titles_are_not_file_locators() {
  let base = edit();
  let p = base
    .edit(&batch(
      json!([{"op":"create","id":"caption","name":"Lower third","object":{
        "kind":"clip","source":"words","span":{"start":Time::ZERO,"duration":Time::seconds(8)}
      }}]),
    ))
    .unwrap();
  let index = SourceIndex::new(&p);
  let terms = SearchTerms::new("RIDGE \u{96ea}\u{9053}");
  let found = index.find(&terms).collect::<Vec<_>>();
  assert_eq!(found.len(), 2);
  assert_eq!(found[0].kind, SourceKind::Title);
  assert_eq!(found[1].source, Some(&id("words")));
  assert!(
    found
      .iter()
      .all(|row| row.folder.is_none() && row.path.is_none())
  );
  assert!(p.source_sound(&id("caption")).unwrap().is_none());
  assert_eq!(
    p.source_at(&id("caption"), Time::seconds(3))
      .unwrap()
      .size(),
    Size {
      width: 360,
      height: 88
    }
  );
}

#[test]
fn reject_cycles_ambiguous_placements_and_invalid_text_without_partial_changes() {
  let p = edit();
  let apply = |post: Value| p.edit(&batch(json!([{"op":"set_post","id":"film","post":post}])));
  let mut depth = overlay("depth", "words", 0, 2500);
  depth["layer"]["transform"]["z"] = json!(1);
  for bad in [
    json!([{"kind":"blur","sigma":-1}]),
    json!([depth]),
    json!([overlay("one", "words", 0, 500)]),
    json!([
      overlay("same", "words", 0, 500),
      overlay("same", "words", 0, 500)
    ]),
    json!([overlay("past", "art", 4500, 501)]),
    json!([overlay("scene", "room", 0, 500)]),
  ] {
    assert!(apply(bad).is_err());
  }
  let cycle = p.edit(&batch(
    json!([{"op":"set_post","id":"first","post":[overlay("loop","insert",0,500)]}]),
  ));
  assert!(matches!(cycle, Err(Error::Cycle(_))));
  for text in [" ", "a\0b", "\n"] {
    assert!(
      p.edit(&batch(json!([{"op":"set_text","id":"words","text":text}])))
        .is_err()
    );
  }
  let mut value = serde_json::to_value(&p.get(&id("words")).unwrap().object).unwrap();
  for (key, bad) in [
    ("color", json!([1, 0, 0, 2])),
    ("font_size", json!(0)),
    ("size", json!({"width":7000,"height":7000})),
  ] {
    let old = std::mem::replace(&mut value[key], bad);
    assert!(
      p.edit(&batch(
        json!([{"op":"replace","id":"words","object":value}])
      ))
      .is_err()
    );
    value[key] = old;
  }
  assert_eq!(p, edit());
}

#[path = "finishing/color.rs"]
mod color;

#[test]
fn a_layer_keeps_its_identity_when_its_opacity_and_grid_change() {
  let base = edit();
  let grid = json!({"rows":2,"columns":2,"amount":0.4,"offsets":[[0,0],[0,0],[0,0],[0.25,-0.25]]});
  let control = |owner: &str, layer: &str, opacity: f64, mesh: Value| {
    batch(json!([
      {"op":"set_opacity","id":owner,"layer":layer,"opacity":opacity},
      {"op":"set_mesh","id":owner,"layer":layer,"mesh":mesh}
    ]))
  };
  for (owner, name) in [("room", "sign"), ("first", "name"), ("film", "line")] {
    let change = control(owner, name, 0.25, grid.clone());
    let changed = base.edit(&change).unwrap();
    let layer = changed
      .get(&id(owner))
      .unwrap()
      .object
      .layer(&id(name))
      .unwrap();
    assert_eq!(layer.opacity, 0.25);
    assert_eq!(layer.mesh.as_ref().unwrap().amount, 0.4);
    let restored = changed
      .edit(&control(owner, name, 1., Value::Null))
      .unwrap();
    assert_eq!(restored, base);
    let bad = control(owner, name, 1.01, grid.clone());
    assert!(changed.edit(&bad).is_err());
    assert!(
      base
        .edit(&control(owner, "absent", 0.1, grid.clone()))
        .is_err()
    );
    assert!(
      base
        .edit(&control(
          owner,
          name,
          0.1,
          json!({"columns":2,"rows":2,"offsets":[]})
        ))
        .is_err()
    );
    assert!(
      serde_json::from_value::<Edit>(json!({"op":"set_mesh","id":owner,"layer":name})).is_err()
    );
  }
  let all = base
    .edit(
      &[
        control("room", "sign", 0.25, grid.clone()),
        control("first", "name", 0.5, grid.clone()),
        control("film", "line", 0.75, grid),
      ]
      .concat(),
    )
    .unwrap();
  let f = all.frame(&id("film"), Time::millis(1820)).unwrap();
  let Content::Scene { layers, .. } = &f.picture.content else {
    panic!()
  };
  assert_eq!(layers[0].opacity, 0.25);
  assert_eq!(effect(&f.picture.post, 1).opacity, 0.5);
  assert_eq!(effect(&f.post, 0).opacity, 0.75);
  for item in [&layers[0], effect(&f.picture.post, 1), effect(&f.post, 0)] {
    assert_eq!(item.mesh.as_ref().unwrap().amount, 0.4);
  }
}

#[test]
fn a_named_overlay_is_independent_of_its_shared_title() -> Result<(), Error> {
  let original = edit();
  let named = original.edit(&batch(json!([
    {"op":"set_layer_name","id":"first","layer":"name","name":"Opening badge"},
    {"op":"set_layer_name","id":"film","layer":"line","name":"Across the cut"}
  ])))?;
  let changes = original.component_changes(&named);
  assert_eq!(changes.len(), 2);
  for (owner, layer, title) in [
    ("first", "name", "Opening badge"),
    ("film", "line", "Across the cut"),
  ] {
    let input = named.get(&id(owner))?.object.layer(&id(layer)).unwrap();
    assert_eq!(input.name.as_deref(), Some(title));
    assert!(
      changes
        .iter()
        .any(|c| c.working.as_deref().unwrap_or_default().contains(title))
    );
  }
  assert_eq!(named.get(&id("words"))?.name, "Route");
  let index = SourceIndex::new(&named);
  assert_eq!(
    index
      .find(&SearchTerms::new("opening badge"))
      .next()
      .unwrap()
      .id,
    &id("first")
  );
  Ok(())
}
